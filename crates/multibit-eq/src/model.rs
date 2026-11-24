//! Structured view of a configuration file for editors: one [`Item`] per line.
//!
//! `parse` never loses text: a line that is not a well-formed command stays [`Item::Raw`] and is
//! written back unchanged. Recognised commands are written in canonical spacing. A command a
//! user switched off in an editor is stored as a `#! ` comment, which every other reader skips.

use crate::script::{
    parse_db, parse_delay, parse_graphic_eq, parse_loudness, parse_vst, split_command, Delay,
    FilterLine,
};
use base64::Engine as _;
use serde::{Deserialize, Serialize};

const DISABLED: &str = "#! ";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Item {
    /// Blank lines and anything not understood, kept verbatim.
    Raw {
        text: String,
    },
    /// `#text`, without the `#`.
    Comment {
        text: String,
    },
    Preamp {
        enabled: bool,
        gain_db: f64,
    },
    Filter(FilterLine),
    GraphicEq {
        enabled: bool,
        points: Vec<(f64, f64)>,
    },
    Delay {
        enabled: bool,
        value: f64,
        unit: String,
    },
    /// The assignments as text: `L=L+0.5*R R=0.0`.
    Copy {
        enabled: bool,
        assignments: String,
    },
    Convolution {
        enabled: bool,
        path: String,
    },
    Include {
        enabled: bool,
        path: String,
    },
    Device {
        patterns: String,
    },
    Channel {
        channels: String,
    },
    Stage {
        stages: String,
    },
    Eval {
        enabled: bool,
        expression: String,
    },
    If {
        expression: String,
    },
    ElseIf {
        expression: String,
    },
    Else,
    EndIf,
    Vst {
        enabled: bool,
        library: String,
        thread: bool,
        /// Base64 plugin state.
        chunk: Option<String>,
        params: Vec<(String, f64)>,
    },
    Loudness {
        enabled: bool,
        reference_phon: f64,
        strength_percent: f64,
    },
}

pub fn parse(text: &str) -> Vec<Item> {
    text.lines().map(parse_line).collect()
}

pub fn render(items: &[Item]) -> String {
    let mut out = String::new();
    for item in items {
        out.push_str(&render_item(item));
        out.push('\n');
    }
    out
}

fn raw(line: &str) -> Item {
    Item::Raw {
        text: line.to_string(),
    }
}

fn parse_line(line: &str) -> Item {
    let trimmed = line.trim();
    let (enabled, body) = match trimmed.strip_prefix(DISABLED) {
        Some(rest) => (false, rest.trim()),
        None => (true, trimmed),
    };
    if body.is_empty() {
        return raw(line);
    }
    if enabled && body.starts_with('#') {
        return Item::Comment {
            text: trimmed[1..].to_string(),
        };
    }
    let Some((name, params)) = split_command(body) else {
        return raw(line);
    };
    parse_command(&name, params, enabled).unwrap_or_else(|| raw(line))
}

fn parse_command(name: &str, params: &str, enabled: bool) -> Option<Item> {
    Some(match name {
        "preamp" => Item::Preamp {
            enabled,
            gain_db: parse_db(params).ok()?,
        },
        "filter" => {
            let mut line = FilterLine::parse(params).ok()?;
            line.enabled &= enabled;
            Item::Filter(line)
        }
        "graphiceq" => Item::GraphicEq {
            enabled,
            points: parse_graphic_eq(params).ok()?,
        },
        "delay" => {
            let (value, unit) = match parse_delay(params).ok()? {
                Delay::Ms(v) => (v, "ms"),
                Delay::Samples(v) => (v, "samples"),
            };
            Item::Delay {
                enabled,
                value,
                unit: unit.into(),
            }
        }
        "copy" => Item::Copy {
            enabled,
            assignments: params.to_string(),
        },
        "convolution" => Item::Convolution {
            enabled,
            path: params.trim_matches('"').to_string(),
        },
        "include" => Item::Include {
            enabled,
            path: params.trim_matches('"').to_string(),
        },
        "eval" => Item::Eval {
            enabled,
            expression: params.to_string(),
        },
        "vstplugin" => {
            let spec = parse_vst(params).ok()?;
            Item::Vst {
                enabled,
                library: spec.library,
                thread: spec.thread,
                chunk: spec
                    .chunk
                    .map(|c| base64::engine::general_purpose::STANDARD.encode(c)),
                params: spec.params,
            }
        }
        "loudnesscorrection" => {
            let spec = parse_loudness(params).ok()?;
            Item::Loudness {
                enabled,
                reference_phon: spec.reference_phon,
                strength_percent: spec.strength * 100.0,
            }
        }
        // Control commands cannot be switched off: a `#!` prefix would unbalance If/EndIf.
        _ if !enabled => return None,
        "device" => Item::Device {
            patterns: params.to_string(),
        },
        "channel" => Item::Channel {
            channels: params.to_string(),
        },
        "stage" => Item::Stage {
            stages: params.to_string(),
        },
        "if" => Item::If {
            expression: params.to_string(),
        },
        "elseif" => Item::ElseIf {
            expression: params.to_string(),
        },
        "else" if params.is_empty() => Item::Else,
        "endif" if params.is_empty() => Item::EndIf,
        _ => return None,
    })
}

fn quote(text: &str) -> String {
    format!("\"{text}\"")
}

fn render_item(item: &Item) -> String {
    let off = |enabled: &bool| if *enabled { "" } else { DISABLED };
    match item {
        Item::Raw { text } => text.clone(),
        Item::Comment { text } => format!("#{text}"),
        Item::Preamp { enabled, gain_db } => format!("{}Preamp: {gain_db} dB", off(enabled)),
        Item::Filter(line) => format!("Filter: {}", line.render()),
        Item::GraphicEq { enabled, points } => format!(
            "{}GraphicEQ: {}",
            off(enabled),
            points
                .iter()
                .map(|(f, g)| format!("{f} {g}"))
                .collect::<Vec<_>>()
                .join("; ")
        ),
        Item::Delay {
            enabled,
            value,
            unit,
        } => format!("{}Delay: {value} {unit}", off(enabled)),
        Item::Copy {
            enabled,
            assignments,
        } => format!("{}Copy: {assignments}", off(enabled)),
        Item::Convolution { enabled, path } => format!("{}Convolution: {path}", off(enabled)),
        Item::Include { enabled, path } => format!("{}Include: {path}", off(enabled)),
        Item::Device { patterns } => format!("Device: {patterns}"),
        Item::Channel { channels } => format!("Channel: {channels}"),
        Item::Stage { stages } => format!("Stage: {stages}"),
        Item::Eval {
            enabled,
            expression,
        } => format!("{}Eval: {expression}", off(enabled)),
        Item::If { expression } => format!("If: {expression}"),
        Item::ElseIf { expression } => format!("ElseIf: {expression}"),
        Item::Else => "Else:".to_string(),
        Item::EndIf => "EndIf:".to_string(),
        Item::Vst {
            enabled,
            library,
            thread,
            chunk,
            params,
        } => {
            let mut out = format!("{}VSTPlugin: Library {}", off(enabled), quote(library));
            if *thread {
                out.push_str(" Thread true");
            }
            if let Some(chunk) = chunk {
                out.push_str(&format!(" ChunkData {}", quote(chunk)));
            }
            for (name, value) in params {
                let name = if name.contains(char::is_whitespace) {
                    quote(name)
                } else {
                    name.clone()
                };
                out.push_str(&format!(" {name} {value}"));
            }
            out
        }
        Item::Loudness {
            enabled,
            reference_phon,
            strength_percent,
        } => format!(
            "{}LoudnessCorrection: Reference {reference_phon} Attenuation {strength_percent}%",
            off(enabled)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# Room correction\n\
        Preamp: -6 dB\n\
        Device: High Definition Audio Device\n\
        Channel: L R\n\
        Filter: ON PK Fc 50 Hz Gain -3 dB Q 10\n\
        Filter: OFF LSC 10.8 dB Fc 300 Hz Gain 5 dB\n\
        Filter: ON IIR Order 1 Coefficients 1 0 1 0\n\
        GraphicEQ: 25 6; 1000 0\n\
        Delay: 50.5 ms\n\
        Copy: L=L+0.5*R R=0.0\n\
        Convolution: church.wav\n\
        Include: example.txt\n\
        If: sampleRate == 48000\n\
        Eval: a = 1\n\
        ElseIf: true\n\
        Else:\n\
        EndIf:\n\
        VSTPlugin: Library \"C:\\VST\\Gain.dll\" Thread true ChunkData \"AQID\" Cutoff 0.5 \"Wet Mix\" 1\n\
        LoudnessCorrection: Reference 83 Attenuation 50%\n\
        #! Preamp: -1 dB\n\
        \n\
        Unknown: thing\n\
        Preamp: loud\n";

    #[test]
    fn canonical_text_round_trips_exactly() {
        let items = parse(SAMPLE);
        assert_eq!(render(&items), SAMPLE);
        assert_eq!(parse(&render(&items)), items);
    }

    #[test]
    fn items_are_structured() {
        let items = parse(SAMPLE);
        assert_eq!(
            items[0],
            Item::Comment {
                text: " Room correction".into()
            }
        );
        assert_eq!(
            items[1],
            Item::Preamp {
                enabled: true,
                gain_db: -6.0
            }
        );
        let Item::Filter(f) = &items[4] else { panic!() };
        assert_eq!(
            (f.ftype.as_str(), f.fc, f.gain, f.q),
            ("PK", Some(50.0), Some(-3.0), Some(10.0))
        );
        let Item::Filter(off) = &items[5] else {
            panic!()
        };
        assert!(!off.enabled && off.slope == Some(10.8));
        assert_eq!(
            items[19],
            Item::Preamp {
                enabled: false,
                gain_db: -1.0
            }
        );
        assert_eq!(
            items[21],
            Item::Raw {
                text: "Unknown: thing".into()
            }
        );
        assert_eq!(
            items[22],
            Item::Raw {
                text: "Preamp: loud".into()
            }
        );
        let Item::Vst { params, chunk, .. } = &items[17] else {
            panic!()
        };
        assert_eq!(
            params,
            &vec![("Cutoff".to_string(), 0.5), ("Wet Mix".to_string(), 1.0)]
        );
        assert_eq!(chunk.as_deref(), Some("AQID"));
    }

    #[test]
    fn sloppy_spacing_is_normalised_and_unparsable_lines_survive() {
        let items =
            parse("Filter  1:   on  pk fc 100 hz gain 3 db q 2\n   Filter: ON PK Fc x Hz\n");
        assert_eq!(
            render(&items),
            "Filter: ON PK Fc 100 Hz Gain 3 dB Q 2\n   Filter: ON PK Fc x Hz\n"
        );
    }

    #[test]
    fn json_shape_is_flat_with_a_kind_tag() {
        let v = serde_json::to_value(parse(
            "Filter: ON PK Fc 50 Hz Gain -3 dB Q 10\nPreamp: -3 dB\n",
        ))
        .unwrap();
        assert_eq!(v[0]["kind"], "filter");
        assert_eq!(v[0]["ftype"], "PK");
        assert_eq!(v[0]["fc"], 50.0);
        assert_eq!(
            v[1],
            serde_json::json!({"kind": "preamp", "enabled": true, "gain_db": -3.0})
        );
        let back: Vec<Item> = serde_json::from_value(v).unwrap();
        assert_eq!(back.len(), 2);
    }

    #[test]
    fn disabled_control_flow_stays_raw() {
        let items = parse("#! EndIf:\n");
        assert_eq!(
            items,
            vec![Item::Raw {
                text: "#! EndIf:".into()
            }]
        );
    }
}
