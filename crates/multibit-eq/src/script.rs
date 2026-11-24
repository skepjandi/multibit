//! The configuration language: `Command: Parameters` lines, control flow and expressions.
//!
//! [`compile_file`] / [`compile_text`] run a configuration for one device, sample rate and stage
//! and return the flat list of [`Step`]s that actually apply, plus diagnostics. Unknown commands
//! and lines that are not `Name: ...` are ignored silently, like the original format.
//!
//! Scoping: variables are global; the `Channel`, `Stage` and `Device` selections made inside an
//! included file end with that file.

use crate::expr::{ExprError, NoRegistry, Registry, Scope, Value};
use crate::filter::{Filter, Kind, Width};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const MAX_INCLUDE_DEPTH: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Stage {
    PreMix,
    PostMix,
    Capture,
}

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Stage::PreMix => "pre-mix",
            Stage::PostMix => "post-mix",
            Stage::Capture => "capture",
        }
    }

    fn parse(word: &str) -> Option<Self> {
        match word.to_ascii_lowercase().as_str() {
            "pre-mix" | "premix" => Some(Stage::PreMix),
            "post-mix" | "postmix" => Some(Stage::PostMix),
            "capture" => Some(Stage::Capture),
            _ => None,
        }
    }
}

/// What `Device:` patterns and the `deviceName` / `connectionName` / `deviceGuid` constants see.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceInfo {
    pub name: String,
    pub connection: String,
    pub guid: String,
}

#[derive(Debug, Clone)]
pub struct Context {
    pub device: DeviceInfo,
    pub sample_rate: u32,
    pub channels: usize,
    pub stage: Stage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub file: String,
    pub line: usize,
    pub severity: Severity,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "unit", content = "value", rename_all = "snake_case")]
pub enum Delay {
    Ms(f64),
    Samples(f64),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CopySource {
    Channel(usize),
    Constant(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct CopyAssignment {
    pub target: usize,
    pub terms: Vec<(f64, CopySource)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VstSpec {
    pub library: String,
    pub thread: bool,
    pub chunk: Option<Vec<u8>>,
    pub params: Vec<(String, f64)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoudnessSpec {
    /// Phon level at which the material is assumed to be mastered; no correction there.
    pub reference_phon: f64,
    /// 0..=1 strength of the correction.
    pub strength: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Preamp(f64),
    Filter(Filter),
    Delay(Delay),
    Copy(Vec<CopyAssignment>),
    GraphicEq(Vec<(f64, f64)>),
    Convolution(PathBuf),
    Vst(VstSpec),
    Loudness(LoudnessSpec),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// Zero-based channels this step applies to (empty for `Copy`, which names its own).
    pub channels: Vec<usize>,
    pub command: Command,
    pub file: String,
    pub line: usize,
}

#[derive(Debug, Default)]
pub struct Program {
    pub steps: Vec<Step>,
    pub diagnostics: Vec<Diagnostic>,
    /// Every configuration file read and every impulse response referenced, for change watching.
    pub files: BTreeSet<PathBuf>,
}

impl Program {
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
    }
}

/// Channel names for a channel count. 6 channels accept both the side (`SL`/`SR`) and rear
/// (`RL`/`RR`) spellings for positions 5 and 6.
pub fn channel_names(channels: usize) -> Vec<(&'static str, usize)> {
    let layout: &[(&str, usize)] = match channels {
        1 => &[("C", 1)],
        2 => &[("L", 1), ("R", 2)],
        4 => &[("L", 1), ("R", 2), ("RL", 3), ("RR", 4)],
        6 => &[
            ("L", 1),
            ("R", 2),
            ("C", 3),
            ("LFE", 4),
            ("RL", 5),
            ("RR", 6),
            ("SL", 5),
            ("SR", 6),
        ],
        8 => &[
            ("L", 1),
            ("R", 2),
            ("C", 3),
            ("LFE", 4),
            ("RL", 5),
            ("RR", 6),
            ("SL", 7),
            ("SR", 8),
        ],
        _ => &[],
    };
    layout.to_vec()
}

fn resolve_channel(token: &str, channels: usize) -> Result<usize, String> {
    if let Ok(n) = token.parse::<usize>() {
        return if (1..=channels).contains(&n) {
            Ok(n - 1)
        } else {
            Err(format!("channel {n} does not exist ({channels} channels)"))
        };
    }
    channel_names(channels)
        .into_iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(token))
        .map(|(_, n)| n - 1)
        .ok_or_else(|| format!("unknown channel '{token}' for {channels} channels"))
}

pub fn compile_file(path: &Path, ctx: &Context, registry: &dyn Registry) -> Program {
    match fs::read_to_string(path) {
        Ok(text) => {
            let base = path.parent().unwrap_or_else(|| Path::new("."));
            let mut program = compile_text(&text, base, &path.display().to_string(), ctx, registry);
            program.files.insert(path.to_path_buf());
            program
        }
        Err(e) => {
            let mut program = Program::default();
            program.files.insert(path.to_path_buf());
            program.diagnostics.push(Diagnostic {
                file: path.display().to_string(),
                line: 0,
                severity: Severity::Error,
                message: format!("cannot read configuration: {e}"),
            });
            program
        }
    }
}

pub fn compile_text(
    text: &str,
    base_dir: &Path,
    name: &str,
    ctx: &Context,
    registry: &dyn Registry,
) -> Program {
    let mut scope = Scope::new(registry);
    scope.set_constant("inputChannelCount", Value::Int(ctx.channels as i64));
    scope.set_constant("outputChannelCount", Value::Int(ctx.channels as i64));
    scope.set_constant("sampleRate", Value::Int(i64::from(ctx.sample_rate)));
    scope.set_constant("deviceName", Value::Str(ctx.device.name.clone()));
    scope.set_constant("connectionName", Value::Str(ctx.device.connection.clone()));
    scope.set_constant("deviceGuid", Value::Str(ctx.device.guid.clone()));
    scope.set_constant("stage", Value::Str(ctx.stage.name().to_string()));
    let mut interpreter = Interpreter {
        ctx,
        scope,
        program: Program::default(),
        stack: Vec::new(),
    };
    let state = FileState::new(ctx);
    interpreter.run(text, base_dir, name, state);
    interpreter.program
}

#[derive(Clone)]
struct FileState {
    channels: Vec<usize>,
    stages: BTreeSet<Stage>,
    device_matches: bool,
}

impl FileState {
    fn new(ctx: &Context) -> Self {
        Self {
            channels: (0..ctx.channels).collect(),
            stages: [Stage::PostMix, Stage::Capture].into_iter().collect(),
            device_matches: true,
        }
    }
}

struct IfFrame {
    parent_active: bool,
    taken: bool,
    active: bool,
    seen_else: bool,
}

struct Interpreter<'a> {
    ctx: &'a Context,
    scope: Scope<'a>,
    program: Program,
    stack: Vec<PathBuf>,
}

impl Interpreter<'_> {
    fn diag(&mut self, file: &str, line: usize, severity: Severity, message: impl Into<String>) {
        self.program.diagnostics.push(Diagnostic {
            file: file.to_string(),
            line,
            severity,
            message: message.into(),
        });
    }

    fn run(&mut self, text: &str, base: &Path, file: &str, mut state: FileState) {
        let mut ifs: Vec<IfFrame> = Vec::new();
        for (index, raw) in text.lines().enumerate() {
            let line_no = index + 1;
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((name, params)) = split_command(line) else {
                continue;
            };
            let active = state.device_matches && ifs.iter().all(|f| f.active);
            match name.as_str() {
                "device" => {
                    state.device_matches = self.device_matches(params);
                    continue;
                }
                "if" => {
                    let parent_active = active;
                    let value = if parent_active {
                        self.evaluate_condition(params, file, line_no)
                    } else {
                        false
                    };
                    ifs.push(IfFrame {
                        parent_active,
                        taken: value,
                        active: value,
                        seen_else: false,
                    });
                    continue;
                }
                "elseif" | "else" => {
                    let evaluate = match ifs.last() {
                        Some(f) => f.parent_active && !f.taken && !f.seen_else,
                        None => {
                            self.diag(file, line_no, Severity::Error, format!("{name} without If"));
                            continue;
                        }
                    };
                    let value = if name == "else" {
                        evaluate
                    } else {
                        evaluate && self.evaluate_condition(params, file, line_no)
                    };
                    if let Some(frame) = ifs.last_mut() {
                        if name == "else" {
                            frame.seen_else = true;
                        }
                        frame.active = value;
                        frame.taken |= value;
                    }
                    continue;
                }
                "endif" => {
                    if ifs.pop().is_none() {
                        self.diag(file, line_no, Severity::Error, "EndIf without If");
                    }
                    continue;
                }
                _ => {}
            }
            if !active {
                continue;
            }
            let params = match self.expand_inline(params, file, line_no) {
                Some(p) => p,
                None => continue,
            };
            self.command(&name, &params, base, file, line_no, &mut state);
        }
        if !ifs.is_empty() {
            self.diag(
                file,
                text.lines().count(),
                Severity::Error,
                "If without EndIf",
            );
        }
    }

    fn evaluate_condition(&mut self, expression: &str, file: &str, line: usize) -> bool {
        match self.scope.eval(expression).and_then(|v| v.truthy()) {
            Ok(v) => v,
            Err(e) => {
                self.diag(file, line, Severity::Error, e.to_string());
                false
            }
        }
    }

    /// Replace each `` `expression` `` with its value.
    fn expand_inline(&mut self, params: &str, file: &str, line: usize) -> Option<String> {
        if !params.contains('`') {
            return Some(params.to_string());
        }
        let mut out = String::new();
        let mut rest = params;
        while let Some(start) = rest.find('`') {
            out.push_str(&rest[..start]);
            let after = &rest[start + 1..];
            let Some(end) = after.find('`') else {
                self.diag(
                    file,
                    line,
                    Severity::Error,
                    "unterminated inline expression",
                );
                return None;
            };
            match self.scope.eval(&after[..end]) {
                Ok(v) => out.push_str(&v.to_string()),
                Err(e) => {
                    self.diag(file, line, Severity::Error, e.to_string());
                    return None;
                }
            }
            rest = &after[end + 1..];
        }
        out.push_str(rest);
        Some(out)
    }

    fn device_matches(&self, params: &str) -> bool {
        let haystack = format!(
            "{} {} {}",
            self.ctx.device.name, self.ctx.device.connection, self.ctx.device.guid
        )
        .to_lowercase();
        params.split(';').any(|pattern| {
            let words: Vec<String> = pattern.split_whitespace().map(str::to_lowercase).collect();
            !words.is_empty()
                && (words.len() == 1 && words[0] == "all"
                    || words.iter().all(|w| haystack.contains(w.as_str())))
        })
    }

    fn command(
        &mut self,
        name: &str,
        params: &str,
        base: &Path,
        file: &str,
        line: usize,
        state: &mut FileState,
    ) {
        let outcome: Result<(), String> = match name {
            "eval" => self
                .scope
                .eval(params)
                .map(|_| ())
                .map_err(|e: ExprError| e.to_string()),
            "include" => {
                self.include(params, base, file, line, state);
                Ok(())
            }
            "channel" => parse_channels(params, self.ctx.channels)
                .map(|c| state.channels = c)
                .inspect_err(|_| state.channels.clear()),
            "stage" => {
                let mut stages = BTreeSet::new();
                let mut result = Ok(());
                for word in params.split_whitespace() {
                    match Stage::parse(word) {
                        Some(s) => {
                            stages.insert(s);
                        }
                        None => result = Err(format!("unknown stage '{word}'")),
                    }
                }
                if result.is_ok() {
                    state.stages = stages;
                }
                result
            }
            _ => match self.build(name, params, base, state) {
                Ok(Some(command)) => {
                    if state.stages.contains(&self.ctx.stage) {
                        if let Command::Convolution(path) = &command {
                            self.program.files.insert(path.clone());
                        }
                        let channels = match command {
                            Command::Copy(_) => Vec::new(),
                            _ => state.channels.clone(),
                        };
                        self.program.steps.push(Step {
                            channels,
                            command,
                            file: file.to_string(),
                            line,
                        });
                    }
                    Ok(())
                }
                Ok(None) => Ok(()),
                Err(e) => Err(e),
            },
        };
        if let Err(message) = outcome {
            self.diag(file, line, Severity::Error, message);
        }
    }

    fn include(&mut self, params: &str, base: &Path, file: &str, line: usize, state: &FileState) {
        let target = params.trim().trim_matches('"');
        let path = resolve(base, target);
        if self.stack.len() >= MAX_INCLUDE_DEPTH || self.stack.contains(&path) {
            self.diag(
                file,
                line,
                Severity::Error,
                format!("Include loop at {target}"),
            );
            return;
        }
        self.program.files.insert(path.clone());
        match fs::read_to_string(&path) {
            Ok(text) => {
                self.stack.push(path.clone());
                let dir = path.parent().unwrap_or(base).to_path_buf();
                self.run(&text, &dir, &path.display().to_string(), state.clone());
                self.stack.pop();
            }
            Err(e) => self.diag(
                file,
                line,
                Severity::Error,
                format!("cannot include {}: {e}", path.display()),
            ),
        }
    }

    fn build(
        &self,
        name: &str,
        params: &str,
        base: &Path,
        state: &FileState,
    ) -> Result<Option<Command>, String> {
        let channels = self.ctx.channels;
        Ok(Some(match name {
            "preamp" => Command::Preamp(parse_db(params)?),
            "filter" => match parse_filter(params)? {
                Some(f) => Command::Filter(f),
                None => return Ok(None),
            },
            "delay" => Command::Delay(parse_delay(params)?),
            "copy" => Command::Copy(parse_copy(params, channels)?),
            "graphiceq" => Command::GraphicEq(parse_graphic_eq(params)?),
            "convolution" => {
                let target = params.trim().trim_matches('"');
                if target.is_empty() {
                    return Err("Convolution needs a file name".into());
                }
                Command::Convolution(resolve(base, target))
            }
            "vstplugin" => Command::Vst(parse_vst(params)?),
            "loudnesscorrection" => Command::Loudness(parse_loudness(params)?),
            _ => return Ok(None),
        }))
        .map(|c| c.filter(|_| !state.channels.is_empty() || name == "copy"))
    }
}

fn resolve(base: &Path, target: &str) -> PathBuf {
    let path = Path::new(target);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    }
}

/// `Name: params` → lowercase command name and the parameter text. `None` when the line is not a
/// command: the name is the first word before the colon, and `Filter` may carry a number.
pub(crate) fn split_command(line: &str) -> Option<(String, &str)> {
    let colon = line.find(':')?;
    let head = line[..colon].trim();
    let mut words = head.split_whitespace();
    let first = words.next()?;
    let name = first.to_ascii_lowercase();
    let rest: Vec<&str> = words.collect();
    let valid = match rest.as_slice() {
        [] => first.chars().all(|c| c.is_ascii_alphanumeric()),
        [n] => name == "filter" && n.chars().all(|c| c.is_ascii_digit()),
        _ => false,
    };
    // `Filter1: ...` (number glued to the name) is accepted too.
    if !valid {
        return None;
    }
    let name = match name.strip_prefix("filter") {
        Some(digits) if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) => {
            "filter".to_string()
        }
        _ => name,
    };
    Some((name, line[colon + 1..].trim()))
}

fn number(token: &str) -> Result<f64, String> {
    token
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("'{token}' is not a number"))
}

pub(crate) fn parse_db(params: &str) -> Result<f64, String> {
    let mut words = params.split_whitespace();
    let value = number(words.next().ok_or("missing value")?)?;
    match words.next() {
        None => Ok(value),
        Some(unit) if unit.eq_ignore_ascii_case("db") && words.next().is_none() => Ok(value),
        Some(other) => Err(format!("unexpected '{other}'")),
    }
}

pub(crate) fn parse_delay(params: &str) -> Result<Delay, String> {
    let mut words = params.split_whitespace();
    let value = number(words.next().ok_or("missing delay")?)?;
    if value < 0.0 {
        return Err("delay must not be negative".into());
    }
    match words.next().map(str::to_ascii_lowercase).as_deref() {
        Some("ms") => Ok(Delay::Ms(value)),
        Some("samples" | "sample") => Ok(Delay::Samples(value)),
        _ => Err("delay needs a unit: ms or samples".into()),
    }
}

fn parse_channels(params: &str, channels: usize) -> Result<Vec<usize>, String> {
    let words: Vec<&str> = params.split_whitespace().collect();
    if words.is_empty() {
        return Err("Channel needs at least one channel".into());
    }
    if words.iter().any(|w| w.eq_ignore_ascii_case("all")) {
        return Ok((0..channels).collect());
    }
    let mut out = Vec::new();
    for word in words {
        let index = resolve_channel(word, channels)?;
        if !out.contains(&index) {
            out.push(index);
        }
    }
    Ok(out)
}

fn parse_copy(params: &str, channels: usize) -> Result<Vec<CopyAssignment>, String> {
    let mut out = Vec::new();
    for assignment in params.split_whitespace() {
        let (target, sources) = assignment
            .split_once('=')
            .ok_or_else(|| format!("'{assignment}' is not target=sources"))?;
        let target = resolve_channel(target, channels)?;
        let mut terms = Vec::new();
        for term in sources.split('+').filter(|t| !t.is_empty()) {
            terms.push(parse_copy_term(term, channels)?);
        }
        if terms.is_empty() {
            return Err(format!("'{assignment}' has no source"));
        }
        out.push(CopyAssignment { target, terms });
    }
    if out.is_empty() {
        return Err("Copy needs at least one assignment".into());
    }
    Ok(out)
}

fn parse_copy_term(term: &str, channels: usize) -> Result<(f64, CopySource), String> {
    let (factor, source) = match term.split_once('*') {
        Some((factor, source)) => (parse_factor(factor)?, source),
        None => (1.0, term),
    };
    // A constant needs a decimal point so it cannot be mistaken for a channel number.
    if source.contains('.') {
        if let Ok(value) = source.parse::<f64>() {
            return Ok((factor, CopySource::Constant(value)));
        }
    }
    Ok((
        factor,
        CopySource::Channel(resolve_channel(source, channels)?),
    ))
}

fn parse_factor(text: &str) -> Result<f64, String> {
    match text.len().checked_sub(2).map(|i| text.split_at(i)) {
        Some((value, unit)) if unit.eq_ignore_ascii_case("db") => {
            Ok(10f64.powf(number(value)? / 20.0))
        }
        _ => number(text),
    }
}

pub(crate) fn parse_graphic_eq(params: &str) -> Result<Vec<(f64, f64)>, String> {
    let mut points = Vec::new();
    for entry in params.split(';').map(str::trim).filter(|e| !e.is_empty()) {
        let mut words = entry.split_whitespace();
        let (Some(freq), Some(gain), None) = (words.next(), words.next(), words.next()) else {
            return Err(format!("'{entry}' is not 'frequency gain'"));
        };
        let freq = number(freq)?;
        if freq <= 0.0 {
            return Err("graphic EQ frequencies must be positive".into());
        }
        points.push((freq, number(gain)?));
    }
    if points.is_empty() {
        return Err("GraphicEQ needs at least one band".into());
    }
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(points)
}

pub(crate) fn parse_loudness(params: &str) -> Result<LoudnessSpec, String> {
    let words: Vec<&str> = params.split_whitespace().collect();
    let mut spec = LoudnessSpec {
        reference_phon: 83.0,
        strength: 1.0,
    };
    let mut i = 0;
    while i < words.len() {
        let key = words[i].to_ascii_lowercase();
        let value = words
            .get(i + 1)
            .ok_or_else(|| format!("{} needs a value", words[i]))?;
        match key.as_str() {
            "reference" => spec.reference_phon = number(value)?,
            "attenuation" | "strength" => {
                let percent = value.trim_end_matches('%');
                let v = number(percent)?;
                spec.strength = if value.ends_with('%') { v / 100.0 } else { v };
                if !(0.0..=1.0).contains(&spec.strength) {
                    return Err("strength must be between 0 and 100%".into());
                }
            }
            other => return Err(format!("unknown LoudnessCorrection option '{other}'")),
        }
        i += 2;
    }
    Ok(spec)
}

/// Splits `Library "C:\x y.dll" ChunkData "..." Name 0.5` honouring double quotes.
fn quoted_words(params: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut has_token = false;
    for c in params.chars() {
        match c {
            '"' => {
                in_quotes = !in_quotes;
                has_token = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if has_token {
                    words.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            c => {
                current.push(c);
                has_token = true;
            }
        }
    }
    if in_quotes {
        return Err("unterminated quote".into());
    }
    if has_token {
        words.push(current);
    }
    Ok(words)
}

pub(crate) fn parse_vst(params: &str) -> Result<VstSpec, String> {
    let words = quoted_words(params)?;
    let mut spec = VstSpec {
        library: String::new(),
        thread: false,
        chunk: None,
        params: Vec::new(),
    };
    let mut i = 0;
    while i < words.len() {
        let value = words
            .get(i + 1)
            .ok_or_else(|| format!("'{}' needs a value", words[i]))?;
        match words[i].to_ascii_lowercase().as_str() {
            "library" => spec.library = value.clone(),
            "thread" => spec.thread = value.eq_ignore_ascii_case("true") || value == "1",
            "chunkdata" => {
                spec.chunk = Some(
                    base64::engine::general_purpose::STANDARD
                        .decode(value.trim())
                        .map_err(|e| format!("ChunkData is not valid base64: {e}"))?,
                );
            }
            _ => spec.params.push((words[i].clone(), number(value)?)),
        }
        i += 2;
    }
    if spec.library.is_empty() {
        return Err("VSTPlugin needs Library \"path\"".into());
    }
    Ok(spec)
}

/// A `Filter:` line as written: the type token and each parameter that was present.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct FilterLine {
    pub enabled: bool,
    /// Upper-case type token: `PK`, `LS`, `LSC`, `IIR`, ...
    pub ftype: String,
    /// The `x dB` figure after `LS`/`HS`/`LSC`/`HSC`.
    pub slope: Option<f64>,
    pub fc: Option<f64>,
    pub gain: Option<f64>,
    pub q: Option<f64>,
    pub bw_oct: Option<f64>,
    pub t60_ms: Option<f64>,
    pub order: Option<usize>,
    pub coefficients: Vec<f64>,
}

impl FilterLine {
    /// Parses `ON PK Fc 50 Hz Gain -3 dB Q 10` and every other form in the reference.
    pub fn parse(params: &str) -> Result<Self, String> {
        let words: Vec<&str> = params.split_whitespace().collect();
        let state = words.first().ok_or("empty Filter line")?;
        let enabled = if state.eq_ignore_ascii_case("on") {
            true
        } else if state.eq_ignore_ascii_case("off") {
            false
        } else {
            return Err("Filter must start with ON or OFF".into());
        };
        let ftype = words
            .get(1)
            .ok_or("Filter needs a type")?
            .to_ascii_uppercase();
        let mut line = FilterLine {
            enabled,
            ftype,
            ..FilterLine::default()
        };
        let mut i = 2;
        // `LS 6dB`, `LSC 10.8 dB`: a leading dB figure between the type and the parameters.
        if matches!(line.ftype.as_str(), "LS" | "HS" | "LSC" | "HSC") {
            if let Some(word) = words.get(i) {
                let lower = word.to_ascii_lowercase();
                if let Some(value) = lower.strip_suffix("db").filter(|v| !v.is_empty()) {
                    line.slope = Some(number(value)?);
                    i += 1;
                } else if word.parse::<f64>().is_ok()
                    && words
                        .get(i + 1)
                        .is_some_and(|u| u.eq_ignore_ascii_case("db"))
                {
                    line.slope = Some(number(word)?);
                    i += 2;
                }
            }
        }
        while i < words.len() {
            let key = words[i].to_ascii_lowercase();
            let value = |offset: usize| -> Result<&str, String> {
                words
                    .get(i + offset)
                    .copied()
                    .ok_or_else(|| format!("'{}' needs a value", words[i]))
            };
            let skip_unit = |at: usize, unit: &str| -> usize {
                usize::from(words.get(at).is_some_and(|w| w.eq_ignore_ascii_case(unit)))
            };
            match key.as_str() {
                "fc" => {
                    line.fc = Some(number(value(1)?)?);
                    i += 2 + skip_unit(i + 2, "hz");
                }
                "gain" => {
                    line.gain = Some(number(value(1)?)?);
                    i += 2 + skip_unit(i + 2, "db");
                }
                "q" => {
                    line.q = Some(number(value(1)?)?);
                    i += 2;
                }
                "bw" => {
                    if !value(1)?.eq_ignore_ascii_case("oct") {
                        return Err("bandwidth must be written 'BW Oct <value>'".into());
                    }
                    line.bw_oct = Some(number(value(2)?)?);
                    i += 3;
                }
                "t60" => {
                    // `T60 target 100 ms` is informational: Fc, Gain and Q fully set the bell.
                    line.t60_ms = Some(number(value(2)?)?);
                    i += 3 + skip_unit(i + 3, "ms");
                }
                "order" => {
                    line.order = Some(
                        value(1)?
                            .parse::<usize>()
                            .map_err(|_| "IIR order must be a whole number".to_string())?,
                    );
                    i += 2;
                }
                "coefficients" => {
                    for w in &words[i + 1..] {
                        line.coefficients.push(number(w)?);
                    }
                    i = words.len();
                }
                other => return Err(format!("unexpected '{other}' in Filter")),
            }
        }
        Ok(line)
    }

    /// The line text after `Filter:`.
    pub fn render(&self) -> String {
        let mut out = format!("{} {}", if self.enabled { "ON" } else { "OFF" }, self.ftype);
        if let Some(x) = self.slope {
            out.push_str(&format!(" {x} dB"));
        }
        if let Some(v) = self.fc {
            out.push_str(&format!(" Fc {v} Hz"));
        }
        if let Some(v) = self.gain {
            out.push_str(&format!(" Gain {v} dB"));
        }
        if let Some(v) = self.q {
            out.push_str(&format!(" Q {v}"));
        }
        if let Some(v) = self.bw_oct {
            out.push_str(&format!(" BW Oct {v}"));
        }
        if let Some(v) = self.t60_ms {
            out.push_str(&format!(" T60 target {v} ms"));
        }
        if let Some(order) = self.order {
            out.push_str(&format!(" Order {order}"));
        }
        if !self.coefficients.is_empty() {
            out.push_str(" Coefficients");
            for c in &self.coefficients {
                out.push_str(&format!(" {c}"));
            }
        }
        out
    }

    /// `None` for `OFF` lines.
    pub fn to_filter(&self) -> Result<Option<Filter>, String> {
        if !self.enabled {
            return Ok(None);
        }
        let type_word = self.ftype.as_str();
        if type_word == "IIR" {
            let order = self.order.ok_or("IIR needs Order")?;
            if self.coefficients.len() != 2 * (order + 1) {
                return Err(format!(
                    "IIR order {order} needs {} coefficients, got {}",
                    2 * (order + 1),
                    self.coefficients.len()
                ));
            }
            let mut b = self.coefficients.clone();
            let a = b.split_off(order + 1);
            return Ok(Some(Filter::Iir { b, a }));
        }
        let width = match (self.q, self.bw_oct, self.slope) {
            (Some(q), _, _) => Width::Q(q),
            (None, Some(bw), _) => Width::Octaves(bw),
            (None, None, Some(x)) if matches!(type_word, "LSC" | "HSC") => Width::SlopeDbPerOct(x),
            _ => Width::Default,
        };
        let kind = match (type_word, self.slope) {
            ("PK" | "MODAL" | "PEQ", _) => Kind::Peak,
            ("LP" | "LPQ", _) => Kind::LowPass,
            ("HP" | "HPQ", _) => Kind::HighPass,
            ("BP", _) => Kind::BandPass,
            ("NO", _) => Kind::Notch,
            ("AP", _) => Kind::AllPass,
            ("LS", Some(6.0)) => Kind::LowShelf6,
            ("HS", Some(6.0)) => Kind::HighShelf6,
            ("LS", Some(12.0)) => Kind::LowShelf12,
            ("HS", Some(12.0)) => Kind::HighShelf12,
            ("LS", Some(other)) | ("HS", Some(other)) => {
                return Err(format!("{type_word} supports 6dB or 12dB, not {other}dB"))
            }
            ("LS" | "LSC", _) => Kind::LowShelf,
            ("HS" | "HSC", _) => Kind::HighShelf,
            (other, _) => return Err(format!("unknown filter type '{other}'")),
        };
        let fc = self.fc.ok_or("Filter needs Fc")?;
        let needs_gain = matches!(
            kind,
            Kind::Peak
                | Kind::LowShelf
                | Kind::HighShelf
                | Kind::LowShelf6
                | Kind::HighShelf6
                | Kind::LowShelf12
                | Kind::HighShelf12
        );
        if needs_gain && self.gain.is_none() {
            return Err(format!("{type_word} needs Gain"));
        }
        if matches!(kind, Kind::Peak | Kind::AllPass) && width == Width::Default {
            return Err(format!("{type_word} needs Q or BW Oct"));
        }
        Ok(Some(Filter::Biquad {
            kind,
            fc,
            gain_db: self.gain.unwrap_or(0.0),
            width,
        }))
    }
}

fn parse_filter(params: &str) -> Result<Option<Filter>, String> {
    FilterLine::parse(params)?.to_filter()
}

/// Compile with no registry (non-Windows) for callers that only need the steps.
pub fn compile_text_plain(text: &str, base_dir: &Path, name: &str, ctx: &Context) -> Program {
    compile_text(text, base_dir, name, ctx, &NoRegistry)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(stage: Stage) -> Context {
        Context {
            device: DeviceInfo {
                name: "High Definition Audio Device".into(),
                connection: "Speakers".into(),
                guid: "{abc-123}".into(),
            },
            sample_rate: 48_000,
            channels: 2,
            stage,
        }
    }

    fn compile(text: &str) -> Program {
        compile_text_plain(text, Path::new("."), "test", &ctx(Stage::PostMix))
    }

    fn errors(p: &Program) -> Vec<String> {
        p.diagnostics
            .iter()
            .map(|d| format!("{}:{}", d.line, d.message))
            .collect()
    }

    #[test]
    fn reference_example_compiles() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("example.txt"),
            "Filter: ON PK Fc 1000 Hz Gain 1 dB Q 1\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("demo.txt"), "Filter: ON HP Fc 20 Hz\n").unwrap();
        let text = "Device: High Definition Audio Device Speakers; Benchmark\n\
            Preamp: -6 db\nInclude: example.txt\n\
            Filter  1: ON  PK       Fc     50 Hz   Gain  -3.0 dB  Q 10.00\n\
            Filter  2: ON  PEQ      Fc     100 Hz  Gain   1.0 dB  BW Oct 0.167\n\
            Channel: L\nPreamp: -5 dB\nInclude: demo.txt\nFilter  1: ON  LS       Fc     300 Hz  Gain   5.0 dB\n\
            Channel: 2 C\nFilter  1: ON  HP       Fc     30 Hz\n";
        let p = compile_text_plain(text, dir.path(), "t", &ctx(Stage::PostMix));
        assert_eq!(
            errors(&p),
            vec!["10:unknown channel 'C' for 2 channels".to_string()]
        );
        // Preamp(-6), Include (1 filter), 2 filters, Preamp(-5) on L, demo.txt HP on L, LS on L
        assert_eq!(p.steps.len(), 7);
        assert_eq!(p.steps[0].channels, vec![0, 1]);
        assert_eq!(p.steps[4].channels, vec![0]);
        assert_eq!(p.files.len(), 2);
    }

    #[test]
    fn device_filter_and_default_ignoring() {
        let p = compile("Device: Microphone\nPreamp: -1 dB\nDevice: speakers\nPreamp: -2 dB\nDevice: all\nPreamp: -3 dB\n");
        let gains: Vec<_> = p.steps.iter().map(|s| s.command.clone()).collect();
        assert_eq!(gains, vec![Command::Preamp(-2.0), Command::Preamp(-3.0)]);
        let p = compile("Device: Speakers xyz\nPreamp: -1 dB\n");
        assert!(p.steps.is_empty());
    }

    #[test]
    fn control_flow_and_expressions() {
        let text = "If: sampleRate == 44100\nPreamp: -1 dB\nElseIf: sampleRate == 48000\n\
            Eval: gain = 2 * 3\nPreamp: `-gain` dB\n    If: inputChannelCount == 1\nPreamp: -9 dB\nElse:\nPreamp: -8 dB\nEndIf:\n\
            Else:\nPreamp: -7 dB\nEndIf:\nFilter: ON PK Fc `sampleRate / 48` Hz Gain 1 dB Q 1\n";
        let p = compile(text);
        assert!(p.diagnostics.is_empty(), "{:?}", errors(&p));
        let commands: Vec<_> = p.steps.iter().map(|s| s.command.clone()).collect();
        assert_eq!(commands[0], Command::Preamp(-6.0));
        assert_eq!(commands[1], Command::Preamp(-8.0));
        assert!(
            matches!(&commands[2], Command::Filter(Filter::Biquad { fc, .. }) if *fc == 1000.0)
        );
        assert_eq!(commands.len(), 3);
    }

    #[test]
    fn stage_constant_and_selection() {
        let text = "Stage: pre-mix\nPreamp: -1 dB\nStage: post-mix\nPreamp: -2 dB\nIf: stage == \"post-mix\"\nPreamp: -3 dB\nEndIf:\n";
        let post = compile_text_plain(text, Path::new("."), "t", &ctx(Stage::PostMix));
        assert_eq!(post.steps.len(), 2);
        let pre = compile_text_plain(text, Path::new("."), "t", &ctx(Stage::PreMix));
        assert_eq!(pre.steps.len(), 1);
        let capture =
            compile_text_plain("Preamp: -1 dB\n", Path::new("."), "t", &ctx(Stage::Capture));
        assert_eq!(
            capture.steps.len(),
            1,
            "default stages are post-mix and capture"
        );
    }

    #[test]
    fn copy_delay_graphic_eq_convolution() {
        let p = compile(
            "Copy: L=L+0.5*R R=-6dB*L+0.25\nDelay: 50.5 ms\nDelay: 480 samples\n\
             GraphicEQ: 100 1; 25 6; 1000 -2.5\nConvolution: ir/room.wav\n",
        );
        assert!(p.diagnostics.is_empty(), "{:?}", errors(&p));
        let Command::Copy(assignments) = &p.steps[0].command else {
            panic!()
        };
        assert_eq!(
            assignments[0].terms,
            vec![(1.0, CopySource::Channel(0)), (0.5, CopySource::Channel(1))]
        );
        assert!((assignments[1].terms[0].0 - 0.501_187).abs() < 1e-5);
        assert_eq!(assignments[1].terms[1], (1.0, CopySource::Constant(0.25)));
        assert_eq!(p.steps[1].command, Command::Delay(Delay::Ms(50.5)));
        assert_eq!(p.steps[2].command, Command::Delay(Delay::Samples(480.0)));
        assert_eq!(
            p.steps[3].command,
            Command::GraphicEq(vec![(25.0, 6.0), (100.0, 1.0), (1000.0, -2.5)])
        );
        assert_eq!(
            p.steps[4].command,
            Command::Convolution(Path::new("./ir/room.wav").to_path_buf())
        );
    }

    #[test]
    fn copy_constant_needs_a_decimal_point() {
        let p = compile("Copy: L=2\n");
        let Command::Copy(a) = &p.steps[0].command else {
            panic!()
        };
        assert_eq!(a[0].terms, vec![(1.0, CopySource::Channel(1))]);
    }

    #[test]
    fn filter_forms() {
        let parse = |s: &str| parse_filter(s).unwrap().unwrap();
        let k = |f: Filter| match f {
            Filter::Biquad {
                kind,
                width,
                gain_db,
                ..
            } => (kind, width, gain_db),
            Filter::Iir { .. } => panic!(),
        };
        assert_eq!(
            k(parse("ON LSC 10.8 dB Fc 300 Hz Gain 5.0 dB")),
            (Kind::LowShelf, Width::SlopeDbPerOct(10.8), 5.0)
        );
        assert_eq!(
            k(parse("ON HSC Fc 100 Hz Gain -6.0 dB Q 0.4272")),
            (Kind::HighShelf, Width::Q(0.4272), -6.0)
        );
        assert_eq!(
            k(parse("ON LS 6dB Fc 50.0 Hz Gain 7.2 dB")).0,
            Kind::LowShelf6
        );
        assert_eq!(
            k(parse("ON HS 12dB Fc 500 Hz Gain 5.0 dB")).0,
            Kind::HighShelf12
        );
        assert_eq!(
            k(parse(
                "ON Modal Fc 100 Hz Gain 3.0 dB Q 5.41 T60 target 100 ms"
            ))
            .0,
            Kind::Peak
        );
        assert_eq!(k(parse("ON LPQ Fc 10000 Hz Q 0.400")).1, Width::Q(0.4));
        assert_eq!(k(parse("on no fc 800 hz")).0, Kind::Notch);
        assert!(parse_filter("OFF PK Fc 1 Hz").unwrap().is_none());
        let iir = parse(
            "ON IIR Order 2 Coefficients 0.0380602 0.0761205 0.0380602 1.2706 -1.84776 0.729402",
        );
        assert!(matches!(iir, Filter::Iir { ref b, ref a } if b.len() == 3 && a.len() == 3));
        assert!(parse_filter("ON PK Fc 50 Hz Gain 3 dB").is_err());
        assert!(parse_filter("ON PK Fc 50 Hz Q 1").is_err());
        assert!(parse_filter("ON LS 7dB Fc 50 Hz Gain 3 dB").is_err());
        assert!(parse_filter("ON IIR Order 2 Coefficients 1 2 3").is_err());
        assert!(parse_filter("ON XX Fc 50 Hz").is_err());
    }

    #[test]
    fn include_loops_are_reported_and_scoped() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "Channel: R\nInclude: a.txt\n").unwrap();
        let p = compile_text_plain(
            "Include: a.txt\nPreamp: -1 dB\n",
            dir.path(),
            "t",
            &ctx(Stage::PostMix),
        );
        assert!(p.diagnostics.iter().any(|d| d.message.contains("loop")));
        // The included file's Channel selection ends with the file.
        assert_eq!(p.steps[0].channels, vec![0, 1]);
    }

    #[test]
    fn bad_lines_are_reported_not_fatal() {
        let p = compile("Preamp: loud\nSomethingElse: 1\nplain text\nPreamp: -1 dB\nEndIf:\nIf: 1\nPreamp: -2 dB\n");
        assert_eq!(p.steps.len(), 2);
        assert_eq!(errors(&p).len(), 3);
    }

    #[test]
    fn vst_and_loudness() {
        let p = compile("VSTPlugin: Library \"C:\\VST Plugins\\Gain.dll\" ChunkData \"AQID\" Cutoff 0.5 Thread true\nLoudnessCorrection: Reference 80 Attenuation 50%\n");
        assert!(p.diagnostics.is_empty(), "{:?}", errors(&p));
        let Command::Vst(v) = &p.steps[0].command else {
            panic!()
        };
        assert_eq!(v.library, "C:\\VST Plugins\\Gain.dll");
        assert_eq!(v.chunk.as_deref(), Some(&[1u8, 2, 3][..]));
        assert_eq!(v.params, vec![("Cutoff".to_string(), 0.5)]);
        assert!(v.thread);
        assert_eq!(
            p.steps[1].command,
            Command::Loudness(LoudnessSpec {
                reference_phon: 80.0,
                strength: 0.5
            })
        );
    }

    #[test]
    fn channel_names_by_layout() {
        assert_eq!(resolve_channel("RR", 8).unwrap(), 5);
        assert_eq!(resolve_channel("sr", 8).unwrap(), 7);
        assert_eq!(resolve_channel("SL", 6).unwrap(), 4);
        assert_eq!(resolve_channel("C", 1).unwrap(), 0);
        assert!(resolve_channel("LFE", 2).is_err());
        assert!(resolve_channel("3", 2).is_err());
        assert!(resolve_channel("L", 3).is_err());
        assert_eq!(parse_channels("all", 3).unwrap(), vec![0, 1, 2]);
    }
}
