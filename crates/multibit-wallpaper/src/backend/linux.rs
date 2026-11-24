//! Linux: picks the wallpaper tool of the running desktop and drives it with argv-only
//! commands (never a shell string).
//!
//! Everything except [`ProcessRunner`] is pure and compiled on every OS so the command
//! construction is unit-tested on any host. Which tool is used:
//!
//! | session | tool | modes | per display |
//! |---|---|---|---|
//! | Hyprland | `hyprctl hyprpaper preload/wallpaper` | fill, fit, tile | yes |
//! | sway | `swaymsg output <name> bg` | all five | yes |
//! | GNOME, Budgie, Unity, Pantheon | `gsettings org.gnome.desktop.background` | all five | no |
//! | Cinnamon | `gsettings org.cinnamon.desktop.background` | all five | no |
//! | MATE | `gsettings org.mate.background` | all five | no |
//! | KDE Plasma | `plasma-apply-wallpaperimage` | fill only | no |
//! | Xfce | `xfconf-query -c xfce4-desktop` | all five | yes |
//! | other X11 | `feh --bg-*` | all five | no |

use super::{DisplayWallpaper, StaticBackend};
use crate::{Mode, WallpaperError};
use std::path::{Path, PathBuf};
use std::process::Command;

/// One external command: program plus argv.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CmdSpec {
    pub program: String,
    pub args: Vec<String>,
}

impl CmdSpec {
    pub fn new<I, S>(program: &str, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            program: program.to_owned(),
            args: args.into_iter().map(Into::into).collect(),
        }
    }
}

/// The session facts tool detection depends on.
#[derive(Debug, Clone, Default)]
pub struct LinuxEnv {
    /// `XDG_CURRENT_DESKTOP`, e.g. `ubuntu:GNOME`.
    pub desktop: String,
    pub hyprland: bool,
    pub sway: bool,
    /// An X11 `DISPLAY` is available.
    pub x11: bool,
}

impl LinuxEnv {
    pub fn from_process() -> Self {
        let set = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
        Self {
            desktop: std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
            hyprland: set("HYPRLAND_INSTANCE_SIGNATURE"),
            sway: set("SWAYSOCK"),
            x11: set("DISPLAY"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Hyprland,
    Sway,
    Gnome,
    Cinnamon,
    Mate,
    Kde,
    Xfce,
    Feh,
}

pub fn detect(env: &LinuxEnv) -> Option<Tool> {
    if env.hyprland {
        return Some(Tool::Hyprland);
    }
    if env.sway {
        return Some(Tool::Sway);
    }
    let upper = env.desktop.to_ascii_uppercase();
    let has = |name: &str| upper.split(':').any(|d| d == name);
    if has("CINNAMON") || has("X-CINNAMON") {
        Some(Tool::Cinnamon)
    } else if has("MATE") {
        Some(Tool::Mate)
    } else if has("GNOME") || has("UNITY") || has("PANTHEON") || has("BUDGIE") {
        Some(Tool::Gnome)
    } else if has("KDE") {
        Some(Tool::Kde)
    } else if has("XFCE") {
        Some(Tool::Xfce)
    } else if env.x11 {
        Some(Tool::Feh)
    } else {
        None
    }
}

fn no_per_display(tool: &str) -> WallpaperError {
    WallpaperError::Unsupported(format!(
        "{tool} sets one wallpaper for every display; omit `display`"
    ))
}

fn unsupported_mode(tool: &str, mode: Mode) -> WallpaperError {
    WallpaperError::Unsupported(format!("{tool} does not support mode `{}`", mode.as_str()))
}

/// Value of `picture-options` shared by GNOME, Cinnamon and MATE.
pub fn gsettings_option(mode: Mode) -> &'static str {
    match mode {
        Mode::Fill => "zoom",
        Mode::Fit => "scaled",
        Mode::Stretch => "stretched",
        Mode::Center => "centered",
        Mode::Tile => "wallpaper",
    }
}

/// `file://` URI with RFC 3986 percent-encoding of everything but unreserved bytes and `/`.
pub fn file_uri(path: &Path) -> String {
    let mut out = String::from("file://");
    for b in path.to_string_lossy().bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Inverse of [`file_uri`]; `None` if `uri` is not a `file://` URI.
pub fn path_from_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok().map(PathBuf::from)
}

/// Quotes `s` as one token for the sway/swaymsg command parser (which re-parses the joined
/// argv): double quotes with `\` and `"` escaped.
pub fn sway_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        if c == '\\' || c == '"' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

fn reject_control(path: &Path) -> Result<(), WallpaperError> {
    if path.to_string_lossy().chars().any(char::is_control) {
        return Err(WallpaperError::InvalidArgument(
            "path contains control characters".into(),
        ));
    }
    Ok(())
}

/// Commands for the tools that need no discovery step (everything except Xfce, sway and
/// Hyprland when targeting a display).
pub fn simple_commands(
    tool: Tool,
    path: &Path,
    mode: Mode,
    display: Option<u64>,
) -> Result<Vec<CmdSpec>, WallpaperError> {
    reject_control(path)?;
    let p = path.to_string_lossy().into_owned();
    match tool {
        Tool::Gnome => {
            if display.is_some() {
                return Err(no_per_display("GNOME"));
            }
            let schema = "org.gnome.desktop.background";
            let uri = file_uri(path);
            Ok(vec![
                CmdSpec::new(
                    "gsettings",
                    ["set", schema, "picture-options", gsettings_option(mode)],
                ),
                CmdSpec::new("gsettings", ["set", schema, "picture-uri", &uri]),
                CmdSpec::new("gsettings", ["set", schema, "picture-uri-dark", &uri]),
            ])
        }
        Tool::Cinnamon => {
            if display.is_some() {
                return Err(no_per_display("Cinnamon"));
            }
            let schema = "org.cinnamon.desktop.background";
            Ok(vec![
                CmdSpec::new(
                    "gsettings",
                    ["set", schema, "picture-options", gsettings_option(mode)],
                ),
                CmdSpec::new("gsettings", ["set", schema, "picture-uri", &file_uri(path)]),
            ])
        }
        Tool::Mate => {
            if display.is_some() {
                return Err(no_per_display("MATE"));
            }
            let schema = "org.mate.background";
            Ok(vec![
                CmdSpec::new(
                    "gsettings",
                    ["set", schema, "picture-options", gsettings_option(mode)],
                ),
                CmdSpec::new("gsettings", ["set", schema, "picture-filename", &p]),
            ])
        }
        Tool::Kde => {
            if display.is_some() {
                return Err(no_per_display("KDE Plasma"));
            }
            if mode != Mode::Fill {
                return Err(unsupported_mode("plasma-apply-wallpaperimage", mode));
            }
            Ok(vec![CmdSpec::new("plasma-apply-wallpaperimage", [p])])
        }
        Tool::Feh => {
            if display.is_some() {
                return Err(no_per_display("feh"));
            }
            let flag = match mode {
                Mode::Fill => "--bg-fill",
                Mode::Fit => "--bg-max",
                Mode::Stretch => "--bg-scale",
                Mode::Center => "--bg-center",
                Mode::Tile => "--bg-tile",
            };
            Ok(vec![CmdSpec::new("feh", [flag, "--", &p])])
        }
        Tool::Xfce | Tool::Sway | Tool::Hyprland => Err(WallpaperError::Backend(
            "tool needs output discovery first".into(),
        )),
    }
}

// ---- Xfce -----------------------------------------------------------------------------

pub fn xfce_list_command() -> CmdSpec {
    CmdSpec::new("xfconf-query", ["-c", "xfce4-desktop", "-l"])
}

pub fn xfce_image_style(mode: Mode) -> &'static str {
    match mode {
        Mode::Center => "1",
        Mode::Tile => "2",
        Mode::Stretch => "3",
        Mode::Fit => "4",
        Mode::Fill => "5",
    }
}

/// `(monitor, property)` for every `.../monitor<name>/.../last-image` property, in listing order.
pub fn xfce_image_properties(list: &str) -> Vec<(String, String)> {
    list.lines()
        .map(str::trim)
        .filter(|l| l.ends_with("/last-image"))
        .filter_map(|l| {
            let monitor = l
                .split('/')
                .find(|seg| seg.starts_with("monitor"))?
                .to_owned();
            Some((monitor, l.to_owned()))
        })
        .collect()
}

fn xfce_monitor_names(props: &[(String, String)]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for (m, _) in props {
        if !names.contains(m) {
            names.push(m.clone());
        }
    }
    names
}

pub fn xfce_commands(
    list: &str,
    path: &Path,
    mode: Mode,
    display: Option<u64>,
) -> Result<Vec<CmdSpec>, WallpaperError> {
    reject_control(path)?;
    let props = xfce_image_properties(list);
    if props.is_empty() {
        return Err(WallpaperError::Backend(
            "xfconf-query lists no xfce4-desktop backdrop properties; set a wallpaper once \
             through Xfce settings first"
                .into(),
        ));
    }
    let wanted = match display {
        None => None,
        Some(i) => Some(
            usize::try_from(i)
                .ok()
                .and_then(|i| xfce_monitor_names(&props).into_iter().nth(i))
                .ok_or_else(|| WallpaperError::NotFound(format!("display {i}")))?,
        ),
    };
    let p = path.to_string_lossy().into_owned();
    let mut cmds = Vec::new();
    for (monitor, prop) in &props {
        if wanted.as_ref().is_some_and(|w| w != monitor) {
            continue;
        }
        let style_prop = format!("{}image-style", &prop[..prop.len() - "last-image".len()]);
        cmds.push(CmdSpec::new(
            "xfconf-query",
            [
                "-c",
                "xfce4-desktop",
                "-p",
                &style_prop,
                "-n",
                "-t",
                "int",
                "-s",
                xfce_image_style(mode),
            ],
        ));
        cmds.push(CmdSpec::new(
            "xfconf-query",
            [
                "-c",
                "xfce4-desktop",
                "-p",
                prop,
                "-n",
                "-t",
                "string",
                "-s",
                &p,
            ],
        ));
    }
    Ok(cmds)
}

// ---- sway -----------------------------------------------------------------------------

pub fn sway_outputs_command() -> CmdSpec {
    CmdSpec::new("swaymsg", ["-t", "get_outputs", "-r"])
}

/// Active output names from `swaymsg -t get_outputs -r`, in compositor order.
pub fn parse_sway_outputs(json: &str) -> Result<Vec<String>, WallpaperError> {
    let v: serde_json::Value = serde_json::from_str(json)
        .map_err(|e| WallpaperError::Backend(format!("unreadable swaymsg output: {e}")))?;
    Ok(v.as_array()
        .map(|a| {
            a.iter()
                .filter(|o| o.get("active").and_then(|x| x.as_bool()).unwrap_or(true))
                .filter_map(|o| o.get("name").and_then(|n| n.as_str()).map(str::to_owned))
                .collect()
        })
        .unwrap_or_default())
}

/// `outputs` is only consulted when `display` is set.
pub fn sway_commands(
    path: &Path,
    mode: Mode,
    display: Option<u64>,
    outputs: &[String],
) -> Result<Vec<CmdSpec>, WallpaperError> {
    reject_control(path)?;
    let target = match display {
        None => "*".to_owned(),
        Some(i) => usize::try_from(i)
            .ok()
            .and_then(|i| outputs.get(i))
            .cloned()
            .ok_or_else(|| WallpaperError::NotFound(format!("display {i}")))?,
    };
    Ok(vec![CmdSpec::new(
        "swaymsg",
        [
            "output".to_owned(),
            sway_quote(&target),
            "bg".to_owned(),
            sway_quote(&path.to_string_lossy()),
            mode.as_str().to_owned(),
        ],
    )])
}

// ---- Hyprland ---------------------------------------------------------------------------

pub fn hypr_monitors_command() -> CmdSpec {
    CmdSpec::new("hyprctl", ["monitors", "-j"])
}

pub fn parse_hypr_monitors(json: &str) -> Result<Vec<String>, WallpaperError> {
    let v: serde_json::Value = serde_json::from_str(json)
        .map_err(|e| WallpaperError::Backend(format!("unreadable hyprctl output: {e}")))?;
    Ok(v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| m.get("name").and_then(|n| n.as_str()).map(str::to_owned))
                .collect()
        })
        .unwrap_or_default())
}

fn hypr_prefix(mode: Mode) -> Result<&'static str, WallpaperError> {
    match mode {
        Mode::Fill => Ok(""),
        Mode::Fit => Ok("contain:"),
        Mode::Tile => Ok("tile:"),
        Mode::Stretch | Mode::Center => Err(unsupported_mode("hyprpaper", mode)),
    }
}

/// `monitors` is only consulted when `display` is set. `hyprctl hyprpaper` needs the image
/// preloaded; an empty monitor name targets every monitor.
pub fn hypr_commands(
    path: &Path,
    mode: Mode,
    display: Option<u64>,
    monitors: &[String],
) -> Result<Vec<CmdSpec>, WallpaperError> {
    reject_control(path)?;
    let prefix = hypr_prefix(mode)?;
    let monitor = match display {
        None => String::new(),
        Some(i) => usize::try_from(i)
            .ok()
            .and_then(|i| monitors.get(i))
            .cloned()
            .ok_or_else(|| WallpaperError::NotFound(format!("display {i}")))?,
    };
    let p = path.to_string_lossy();
    Ok(vec![
        CmdSpec::new("hyprctl", ["hyprpaper", "preload", &p]),
        CmdSpec::new(
            "hyprctl",
            [
                "hyprpaper".to_owned(),
                "wallpaper".to_owned(),
                format!("{monitor},{prefix}{p}"),
            ],
        ),
        CmdSpec::new("hyprctl", ["hyprpaper", "unload", "unused"]),
    ])
}

// ---- reading the current wallpaper ------------------------------------------------------------

/// Parses `gsettings get` output (`'file:///x%20y.png'` or `'/x y.png'`).
pub fn parse_gsettings_path(output: &str) -> Option<PathBuf> {
    let value = output.trim().trim_matches('\'');
    if value.is_empty() {
        return None;
    }
    if value.starts_with("file://") {
        path_from_uri(value)
    } else {
        Some(PathBuf::from(value))
    }
}

// ---- execution -----------------------------------------------------------------------------

pub trait Runner: Send + Sync {
    /// Runs the command and returns stdout; a non-zero exit is an error.
    fn run(&self, cmd: &CmdSpec) -> Result<String, WallpaperError>;
}

pub struct ProcessRunner;

impl Runner for ProcessRunner {
    fn run(&self, cmd: &CmdSpec) -> Result<String, WallpaperError> {
        let output = Command::new(&cmd.program)
            .args(&cmd.args)
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    WallpaperError::Unsupported(format!(
                        "`{}` is not installed or not in PATH",
                        cmd.program
                    ))
                } else {
                    WallpaperError::io(format!("running {}", cmd.program), e)
                }
            })?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stderr: String = stderr.trim().chars().take(300).collect();
            return Err(WallpaperError::Backend(format!(
                "{} exited with {}: {}",
                cmd.program, output.status, stderr
            )));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

pub struct LinuxBackend {
    env: LinuxEnv,
    runner: Box<dyn Runner>,
}

impl LinuxBackend {
    pub fn new(env: LinuxEnv, runner: Box<dyn Runner>) -> Self {
        Self { env, runner }
    }

    pub fn from_process() -> Self {
        Self::new(LinuxEnv::from_process(), Box::new(ProcessRunner))
    }

    fn tool(&self) -> Result<Tool, WallpaperError> {
        detect(&self.env).ok_or_else(|| {
            WallpaperError::Unsupported(
                "no supported wallpaper tool: not GNOME/KDE/Xfce/Cinnamon/MATE/sway/Hyprland \
                 and no X11 DISPLAY for feh"
                    .into(),
            )
        })
    }

    fn run_all(&self, cmds: &[CmdSpec]) -> Result<(), WallpaperError> {
        cmds.iter().try_for_each(|c| self.runner.run(c).map(drop))
    }
}

impl StaticBackend for LinuxBackend {
    fn set(&self, path: &Path, display: Option<u64>, mode: Mode) -> Result<(), WallpaperError> {
        let cmds = match self.tool()? {
            Tool::Xfce => {
                let list = self.runner.run(&xfce_list_command())?;
                xfce_commands(&list, path, mode, display)?
            }
            Tool::Sway => {
                let outputs = match display {
                    Some(_) => parse_sway_outputs(&self.runner.run(&sway_outputs_command())?)?,
                    None => Vec::new(),
                };
                sway_commands(path, mode, display, &outputs)?
            }
            Tool::Hyprland => {
                hypr_prefix(mode)?;
                let monitors = match display {
                    Some(_) => parse_hypr_monitors(&self.runner.run(&hypr_monitors_command())?)?,
                    None => Vec::new(),
                };
                hypr_commands(path, mode, display, &monitors)?
            }
            tool => simple_commands(tool, path, mode, display)?,
        };
        self.run_all(&cmds)
    }

    fn get(&self) -> Result<Vec<DisplayWallpaper>, WallpaperError> {
        let gsettings = |schema: &str, key: &str| -> Option<PathBuf> {
            self.runner
                .run(&CmdSpec::new("gsettings", ["get", schema, key]))
                .ok()
                .and_then(|o| parse_gsettings_path(&o))
        };
        let single = |path| vec![DisplayWallpaper { id: 0, path }];
        let named = |names: Vec<String>| {
            names
                .into_iter()
                .enumerate()
                .map(|(i, _)| DisplayWallpaper {
                    id: i as u64,
                    path: None,
                })
                .collect::<Vec<_>>()
        };
        Ok(match self.tool()? {
            Tool::Gnome => single(gsettings("org.gnome.desktop.background", "picture-uri")),
            Tool::Cinnamon => single(gsettings("org.cinnamon.desktop.background", "picture-uri")),
            Tool::Mate => single(gsettings("org.mate.background", "picture-filename")),
            Tool::Kde | Tool::Feh => single(None),
            Tool::Sway => named(parse_sway_outputs(
                &self.runner.run(&sway_outputs_command())?,
            )?),
            Tool::Hyprland => named(parse_hypr_monitors(
                &self.runner.run(&hypr_monitors_command())?,
            )?),
            Tool::Xfce => {
                let list = self.runner.run(&xfce_list_command())?;
                let props = xfce_image_properties(&list);
                let mut seen: Vec<String> = Vec::new();
                let mut out = Vec::new();
                for (monitor, prop) in props {
                    if seen.contains(&monitor) {
                        continue;
                    }
                    seen.push(monitor);
                    let path = self
                        .runner
                        .run(&CmdSpec::new(
                            "xfconf-query",
                            ["-c", "xfce4-desktop", "-p", &prop],
                        ))
                        .ok()
                        .map(|o| PathBuf::from(o.trim()))
                        .filter(|p| !p.as_os_str().is_empty());
                    out.push(DisplayWallpaper {
                        id: (seen.len() - 1) as u64,
                        path,
                    });
                }
                out
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn env(desktop: &str) -> LinuxEnv {
        LinuxEnv {
            desktop: desktop.into(),
            ..Default::default()
        }
    }

    #[test]
    fn detection_order() {
        assert_eq!(
            detect(&LinuxEnv {
                hyprland: true,
                sway: true,
                ..env("GNOME")
            }),
            Some(Tool::Hyprland)
        );
        assert_eq!(
            detect(&LinuxEnv {
                sway: true,
                ..env("")
            }),
            Some(Tool::Sway)
        );
        assert_eq!(detect(&env("ubuntu:GNOME")), Some(Tool::Gnome));
        assert_eq!(detect(&env("X-Cinnamon")), Some(Tool::Cinnamon));
        assert_eq!(detect(&env("MATE")), Some(Tool::Mate));
        assert_eq!(detect(&env("KDE")), Some(Tool::Kde));
        assert_eq!(detect(&env("XFCE")), Some(Tool::Xfce));
        assert_eq!(
            detect(&LinuxEnv {
                x11: true,
                ..env("LXQt")
            }),
            Some(Tool::Feh)
        );
        assert_eq!(detect(&env("LXQt")), None);
    }

    #[test]
    fn uri_encoding_round_trips() {
        let p = Path::new("/home/a b/ü'x\"$.png");
        let uri = file_uri(p);
        assert_eq!(uri, "file:///home/a%20b/%C3%BC%27x%22%24.png");
        assert_eq!(path_from_uri(&uri).unwrap(), p);
        assert_eq!(path_from_uri("http://x"), None);
    }

    #[test]
    fn gnome_commands_use_argv_and_both_keys() {
        let cmds = simple_commands(Tool::Gnome, Path::new("/p/a b.png"), Mode::Fit, None).unwrap();
        assert_eq!(cmds.len(), 3);
        assert_eq!(
            cmds[0].args,
            [
                "set",
                "org.gnome.desktop.background",
                "picture-options",
                "scaled"
            ]
        );
        assert_eq!(cmds[1].args[2], "picture-uri");
        assert_eq!(cmds[1].args[3], "file:///p/a%20b.png");
        assert_eq!(cmds[2].args[2], "picture-uri-dark");
        assert!(simple_commands(Tool::Gnome, Path::new("/a.png"), Mode::Fill, Some(1)).is_err());
    }

    #[test]
    fn cinnamon_mate_kde_feh() {
        let p = Path::new("/a.png");
        let c = simple_commands(Tool::Cinnamon, p, Mode::Tile, None).unwrap();
        assert_eq!(c[0].args[1], "org.cinnamon.desktop.background");
        assert_eq!(c[0].args[3], "wallpaper");
        let m = simple_commands(Tool::Mate, p, Mode::Center, None).unwrap();
        assert_eq!(
            m[1].args,
            ["set", "org.mate.background", "picture-filename", "/a.png"]
        );
        let k = simple_commands(Tool::Kde, p, Mode::Fill, None).unwrap();
        assert_eq!(
            k[0],
            CmdSpec::new("plasma-apply-wallpaperimage", ["/a.png"])
        );
        assert!(simple_commands(Tool::Kde, p, Mode::Tile, None).is_err());
        let f = simple_commands(Tool::Feh, p, Mode::Stretch, None).unwrap();
        assert_eq!(f[0].args, ["--bg-scale", "--", "/a.png"]);
        assert!(simple_commands(Tool::Gnome, Path::new("/a\n.png"), Mode::Fill, None).is_err());
    }

    #[test]
    fn xfce_targets_monitors_by_index() {
        let list = "/backdrop/screen0/monitorHDMI-1/workspace0/last-image\n\
                    /backdrop/screen0/monitorHDMI-1/workspace0/image-style\n\
                    /backdrop/screen0/monitoreDP-1/workspace0/last-image\n\
                    /other\n";
        let all = xfce_commands(list, Path::new("/x y.png"), Mode::Fill, None).unwrap();
        assert_eq!(all.len(), 4);
        assert_eq!(
            all[0].args[3],
            "/backdrop/screen0/monitorHDMI-1/workspace0/image-style"
        );
        assert_eq!(all[0].args.last().unwrap(), "5");
        assert_eq!(all[1].args.last().unwrap(), "/x y.png");
        let second = xfce_commands(list, Path::new("/x.png"), Mode::Tile, Some(1)).unwrap();
        assert_eq!(second.len(), 2);
        assert!(second[1].args[3].contains("monitoreDP-1"));
        assert!(xfce_commands(list, Path::new("/x.png"), Mode::Fill, Some(2)).is_err());
        assert!(xfce_commands("", Path::new("/x.png"), Mode::Fill, None).is_err());
    }

    #[test]
    fn sway_quotes_the_path_for_swaymsg_reparsing() {
        assert_eq!(sway_quote(r#"/a "b"\c.png"#), r#""/a \"b\"\\c.png""#);
        let c = sway_commands(Path::new("/a b.png"), Mode::Fit, None, &[]).unwrap();
        assert_eq!(c[0].args, ["output", "\"*\"", "bg", "\"/a b.png\"", "fit"]);
        let outs = parse_sway_outputs(
            r#"[{"name":"DP-1","active":true},{"name":"X","active":false},{"name":"HDMI-A-1"}]"#,
        )
        .unwrap();
        assert_eq!(outs, ["DP-1", "HDMI-A-1"]);
        let c = sway_commands(Path::new("/a.png"), Mode::Tile, Some(1), &outs).unwrap();
        assert_eq!(c[0].args[1], "\"HDMI-A-1\"");
        assert!(sway_commands(Path::new("/a.png"), Mode::Fill, Some(5), &outs).is_err());
    }

    #[test]
    fn hyprland_modes_and_targets() {
        let c = hypr_commands(Path::new("/a,b.png"), Mode::Fit, None, &[]).unwrap();
        assert_eq!(c[0].args, ["hyprpaper", "preload", "/a,b.png"]);
        assert_eq!(c[1].args[2], ",contain:/a,b.png");
        let mons = parse_hypr_monitors(r#"[{"name":"DP-1"},{"name":"eDP-1"}]"#).unwrap();
        let c = hypr_commands(Path::new("/a.png"), Mode::Fill, Some(1), &mons).unwrap();
        assert_eq!(c[1].args[2], "eDP-1,/a.png");
        assert!(hypr_commands(Path::new("/a.png"), Mode::Stretch, None, &[]).is_err());
        assert!(hypr_commands(Path::new("/a.png"), Mode::Center, None, &[]).is_err());
    }

    #[test]
    fn gsettings_output_parsing() {
        assert_eq!(
            parse_gsettings_path("'file:///a%20b.png'\n"),
            Some(PathBuf::from("/a b.png"))
        );
        assert_eq!(
            parse_gsettings_path("'/x/y.png'"),
            Some(PathBuf::from("/x/y.png"))
        );
        assert_eq!(parse_gsettings_path("''"), None);
    }

    struct Fake {
        calls: Mutex<Vec<CmdSpec>>,
        replies: Vec<(&'static str, &'static str)>,
    }
    impl Runner for Fake {
        fn run(&self, cmd: &CmdSpec) -> Result<String, WallpaperError> {
            self.calls.lock().unwrap().push(cmd.clone());
            Ok(self
                .replies
                .iter()
                .find(|(p, _)| *p == cmd.program)
                .map(|(_, r)| (*r).to_owned())
                .unwrap_or_default())
        }
    }

    #[test]
    fn backend_discovers_outputs_before_targeting_a_display() {
        let fake = std::sync::Arc::new(Fake {
            calls: Mutex::new(Vec::new()),
            replies: vec![("swaymsg", r#"[{"name":"A"},{"name":"B"}]"#)],
        });
        struct Shared(std::sync::Arc<Fake>);
        impl Runner for Shared {
            fn run(&self, c: &CmdSpec) -> Result<String, WallpaperError> {
                self.0.run(c)
            }
        }
        let b = LinuxBackend::new(
            LinuxEnv {
                sway: true,
                ..Default::default()
            },
            Box::new(Shared(fake.clone())),
        );
        b.set(Path::new("/w.png"), Some(1), Mode::Fill).unwrap();
        let calls = fake.calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0], sway_outputs_command());
        assert_eq!(calls[1].args[1], "\"B\"");
        drop(calls);
        assert_eq!(b.get().unwrap().len(), 2);
    }

    #[test]
    fn backend_without_a_tool_is_unsupported() {
        let b = LinuxBackend::new(LinuxEnv::default(), Box::new(ProcessRunner));
        assert!(matches!(
            b.set(Path::new("/a.png"), None, Mode::Fill),
            Err(WallpaperError::Unsupported(_))
        ));
    }
}
