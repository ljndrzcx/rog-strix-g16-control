use std::fs;
use std::path::Path;

use crate::input::evdev::{KEY_F16, KEY_PROG1, KEY_PROG3, KEY_PROG4};
use crate::protocol::Command;
use crate::sysfs::profile::PlatformProfile;

/// The kernel truncates `/proc/<pid>/comm` to 15 bytes (TASK_COMM_LEN - 1).
const COMM_MAX: usize = 15;

/// Automatic profile rule (`[[rule]]`): AND-ed conditions and protocol actions.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub name: String,
    pub ac: Option<bool>,
    /// Matches if any is running (exact `comm` name, already truncated to 15 bytes).
    pub process: Vec<String>,
    /// Turns on at `temp >= N` and off at `temp < N - hysteresis`.
    pub cpu_temp_above: Option<u8>,
    pub hysteresis: u8,
    pub actions: Vec<Command>,
}

impl Rule {
    /// Conditions as text, for `rules`.
    pub fn conditions(&self) -> String {
        let mut c = Vec::new();
        if let Some(ac) = self.ac {
            c.push(format!("ac={ac}"));
        }
        if !self.process.is_empty() {
            c.push(format!("process={}", self.process.join("|")));
        }
        if let Some(t) = self.cpu_temp_above {
            c.push(format!("cpu_temp_above={t} hysteresis={}", self.hysteresis));
        }
        c.join(" ")
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    pub socket_path: String,
    pub socket_group: String,
    pub state_path: String,
    pub ac_profile: Option<PlatformProfile>,
    pub bat_profile: Option<PlatformProfile>,
    pub charge_limit: Option<u8>,
    pub remap_copilot_to_rctrl: bool,
    pub m4_keycodes: Vec<u16>,
    pub m5_keycodes: Vec<u16>,
    pub m4_action: String,
    pub m5_action: String,
    pub initial_aura_color: Option<String>,
    pub initial_aura_mode: String,
    pub initial_kbd_brightness: Option<u8>,
    pub rules: Vec<Rule>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            socket_path: "/run/rogd.sock".into(),
            socket_group: "wheel".into(),
            state_path: "/var/lib/rogd/state.json".into(),
            ac_profile: Some(PlatformProfile::Performance),
            bat_profile: Some(PlatformProfile::Quiet),
            charge_limit: Some(80),
            remap_copilot_to_rctrl: true,
            m4_keycodes: vec![KEY_PROG4, KEY_F16],
            m5_keycodes: vec![KEY_PROG3, KEY_PROG1],
            m4_action: "cycle_profile".into(),
            m5_action: "cycle_brightness".into(),
            initial_aura_color: None,
            initial_aura_mode: "static".into(),
            initial_kbd_brightness: None,
            rules: Vec::new(),
        }
    }
}

impl Config {
    /// Loads a `key = value` file (flat subset of TOML) plus `[[rule]]` blocks.
    /// A missing file means defaults; any other read error (permissions, a directory, invalid UTF-8)
    /// and an invalid rule are errors: the daemon doesn't start with a config it could not read.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, String> {
        Ok(Self::load_opt(path)?.unwrap_or_default())
    }

    /// Like `load`, but a missing file is an error too. For a path the user named explicitly.
    pub fn load_required(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        Self::load_opt(path)?.ok_or_else(|| format!("{} does not exist", path.display()))
    }

    /// `Ok(None)` only when the file does not exist.
    pub fn load_opt(path: impl AsRef<Path>) -> Result<Option<Self>, String> {
        let path = path.as_ref();
        match fs::read_to_string(path) {
            Ok(content) => Self::parse(&content).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("could not read {}: {e}", path.display())),
        }
    }

    pub fn parse(content: &str) -> Result<Self, String> {
        let mut cfg = Self::default();
        let mut raws: Vec<RawRule> = Vec::new();
        let mut in_rule = false;
        let mut lines = content.lines();
        while let Some(raw_line) = lines.next() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') {
                in_rule = line.starts_with("[[rule]]");
                if in_rule {
                    raws.push(RawRule::default());
                } else if line.starts_with("[[") {
                    return Err(format!("Unknown table '{line}' (only [[rule]] exists)"));
                }
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim();
            if in_rule {
                let mut text = v.to_string();
                // A list can span several lines: keep joining until it closes.
                let n = raws.len();
                let value = if text.trim_start().starts_with('[') {
                    loop {
                        match parse_str_list(&text).map_err(|e| format!("rule #{n}: {key}: {e}"))? {
                            Some(list) => break list,
                            None => {
                                let more = lines.next().ok_or_else(|| format!("rule #{n}: {key}: unclosed list"))?;
                                text.push('\n');
                                text.push_str(more);
                            }
                        }
                    }
                } else {
                    vec![parse_value(&text)]
                };
                if let Some(r) = raws.last_mut() {
                    r.set(key, value).map_err(|e| format!("rule #{n}: {e}"))?;
                }
                continue;
            }
            let parsed = parse_value(v);
            let val = parsed.as_str();
            match key {
                "socket_path" => cfg.socket_path = val.to_string(),
                "socket_group" => cfg.socket_group = val.to_string(),
                "state_path" => cfg.state_path = val.to_string(),
                "ac_profile" => cfg.ac_profile = PlatformProfile::from_str(val),
                "bat_profile" => cfg.bat_profile = PlatformProfile::from_str(val),
                "charge_limit" => cfg.charge_limit = val.parse().ok(),
                "remap_copilot_to_rctrl" => cfg.remap_copilot_to_rctrl = val == "true",
                "m4_keycodes" => cfg.m4_keycodes = parse_u16_list(val),
                "m5_keycodes" => cfg.m5_keycodes = parse_u16_list(val),
                "m4_action" => cfg.m4_action = val.to_string(),
                "m5_action" => cfg.m5_action = val.to_string(),
                "initial_aura_color" => {
                    if !val.is_empty() {
                        cfg.initial_aura_color = Some(val.to_string());
                    }
                }
                "initial_aura_mode" => cfg.initial_aura_mode = val.to_string(),
                "initial_kbd_brightness" => cfg.initial_kbd_brightness = val.parse().ok(),
                _ => {}
            }
        }
        for (i, raw) in raws.into_iter().enumerate() {
            let rule = raw.finish(i + 1)?;
            if cfg.rules.iter().any(|r| r.name == rule.name) {
                return Err(format!("rule '{}': duplicate name", rule.name));
            }
            cfg.rules.push(rule);
        }
        Ok(cfg)
    }
}

/// Keys of a `[[rule]]` as they arrive, not yet validated.
#[derive(Default)]
struct RawRule {
    name: Option<String>,
    ac: Option<bool>,
    process: Vec<String>,
    cpu_temp_above: Option<u8>,
    hysteresis: Option<u8>,
    actions: Vec<String>,
}

impl RawRule {
    fn set(&mut self, key: &str, mut v: Vec<String>) -> Result<(), String> {
        let one = |v: &mut Vec<String>| -> Result<String, String> {
            if v.len() == 1 { Ok(v.remove(0)) } else { Err(format!("{key} expects a single value")) }
        };
        match key {
            "name" => self.name = Some(one(&mut v)?),
            "ac" => {
                self.ac = Some(match one(&mut v)?.as_str() {
                    "true" => true,
                    "false" => false,
                    o => return Err(format!("invalid ac '{o}' (true or false)")),
                })
            }
            "process" => self.process = v,
            "cpu_temp_above" => {
                let s = one(&mut v)?;
                self.cpu_temp_above = Some(s.parse().map_err(|_| format!("invalid cpu_temp_above '{s}' (integer 0..255 °C)"))?);
            }
            "hysteresis" => {
                let s = one(&mut v)?;
                self.hysteresis = Some(s.parse().map_err(|_| format!("invalid hysteresis '{s}' (integer 0..255 °C)"))?);
            }
            "actions" => self.actions = v,
            other => return Err(format!("unknown key '{other}'")),
        }
        Ok(())
    }

    fn finish(self, n: usize) -> Result<Rule, String> {
        let name = self.name.ok_or_else(|| format!("rule #{n}: missing name"))?;
        let bad = |m: &str| format!("rule '{name}': {m}");
        if name.is_empty() || !name.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-')) {
            return Err(format!("rule #{n}: invalid name '{name}' (only a-z, 0-9, _ and -)"));
        }
        if self.ac.is_none() && self.process.is_empty() && self.cpu_temp_above.is_none() {
            return Err(bad("needs at least one condition (ac, process or cpu_temp_above)"));
        }
        if self.hysteresis.is_some() && self.cpu_temp_above.is_none() {
            return Err(bad("hysteresis without cpu_temp_above"));
        }
        let mut process = Vec::new();
        for p in self.process {
            if p.is_empty() || p.contains('\n') {
                return Err(bad("empty process or contains a newline"));
            }
            if p.len() > COMM_MAX {
                // Cut at a character boundary: `comm` never holds more than 15 bytes.
                let cut = (0..=COMM_MAX).rev().find(|&i| p.is_char_boundary(i)).unwrap_or(0);
                eprintln!("[rogd] Warning: rule '{name}': process '{p}' exceeds {COMM_MAX} characters; the kernel truncates comm, comparing '{}'", &p[..cut]);
                process.push(p[..cut].to_string());
            } else {
                process.push(p);
            }
        }
        if self.actions.is_empty() {
            return Err(bad("empty actions"));
        }
        let mut actions = Vec::new();
        for line in &self.actions {
            let cmd = Command::parse(line).map_err(|e| bad(&format!("action '{line}': {e}")))?;
            if cmd == Command::Restore || cmd.is_query() {
                return Err(bad(&format!("action '{line}' not allowed (restore and read-only commands change nothing)")));
            }
            // The MUX needs a reboot and isn't reverted when the rule deactivates: it must not change on its own because of a process or the temperature.
            if matches!(cmd, Command::MuxSet(_)) {
                return Err(bad(&format!("action '{line}' not allowed (the MUX requires a reboot)")));
            }
            actions.push(cmd);
        }
        Ok(Rule { name, ac: self.ac, process, cpu_temp_above: self.cpu_temp_above, hysteresis: self.hysteresis.unwrap_or(5), actions })
    }
}

/// TOML list of strings (may span several lines). `Ok(None)` = not closed yet.
fn parse_str_list(s: &str) -> Result<Option<Vec<String>>, String> {
    let mut c = s.trim_start().chars();
    c.next(); // the caller already checked the '['
    let mut out = Vec::new();
    loop {
        match c.next() {
            None => return Ok(None),
            Some(ch) if ch.is_whitespace() || ch == ',' => {}
            Some('#') => for x in c.by_ref() { if x == '\n' { break } },
            Some(']') => return Ok(Some(out)),
            Some('"') => match take_basic(&mut c) {
                (v, true) => out.push(v),
                _ => return Ok(None),
            },
            Some('\'') => {
                let mut v = String::new();
                loop {
                    match c.next() {
                        None => return Ok(None),
                        Some('\'') => break,
                        Some(x) => v.push(x),
                    }
                }
                out.push(v);
            }
            Some(o) => return Err(format!("invalid element '{o}' in the list (use quotes)")),
        }
    }
}

/// Single-line TOML value: "basic" (escapes \\ \" \n \t), 'literal' or bare up to `#`.
/// Cutting at `#` before looking at the quotes lost `"#ff0033"` and commands containing `#`.
fn parse_value(raw: &str) -> String {
    let raw = raw.trim();
    let mut chars = raw.chars();
    match chars.next() {
        Some('"') => take_basic(&mut chars).0,
        Some('\'') => chars.take_while(|&c| c != '\'').collect(),
        _ => raw.split('#').next().unwrap_or("").trim().to_string(),
    }
}

/// Body of a basic string after the opening quote; `true` if the closing quote was found.
fn take_basic(chars: &mut impl Iterator<Item = char>) -> (String, bool) {
    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => return (out, true),
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => break,
            },
            c => out.push(c),
        }
    }
    (out, false)
}

fn parse_u16_list(s: &str) -> Vec<u16> {
    s.trim_matches(|c| c == '[' || c == ']')
        .split(',')
        .filter_map(|p| p.trim().parse::<u16>().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_key_list() {
        assert_eq!(parse_u16_list("[203, 186]"), vec![203, 186]);
    }

    #[test]
    fn value_keeps_hash_and_quotes_inside_strings() {
        assert_eq!(parse_value(r##" "#ff0033" # color"##), "#ff0033");
        assert_eq!(parse_value(r##" "sh -c 'echo #1'" "##), "sh -c 'echo #1'");
        assert_eq!(parse_value(r##""notify-send \"M4\" \\ x\tz""##), "notify-send \"M4\" \\ x\tz");
        assert_eq!(parse_value(r"'lit \n' # c"), r"lit \n");
        assert_eq!(parse_value(" 80 # limit"), "80");
    }

    #[test]
    fn load_regression_hash_color_and_quoted_command() {
        let p = std::env::temp_dir().join(format!("rog_cfg_{}.toml", std::process::id()));
        fs::write(
            &p,
            "# comment\n[section]\ninitial_aura_color = \"#ff0033\"\nm4_action = \"sh -c 'notify-send hello'\"\ncharge_limit = 70 # cap\n",
        )
        .unwrap();
        let c = Config::load(&p).unwrap();
        let _ = fs::remove_file(&p);
        assert_eq!(c.initial_aura_color.as_deref(), Some("#ff0033"));
        assert_eq!(c.m4_action, "sh -c 'notify-send hello'");
        assert_eq!(c.charge_limit, Some(70));
    }
}

#[cfg(test)]
mod load_tests {
    use super::*;

    fn load(body: &str) -> Config {
        let p = std::env::temp_dir().join(format!("rog_cfg_load_{}_{}.toml", std::process::id(), body.len()));
        fs::write(&p, body).unwrap();
        let c = Config::load(&p).unwrap();
        let _ = fs::remove_file(&p);
        c
    }

    #[test]
    fn unreadable_file_is_an_error_not_defaults() {
        let dir = std::env::temp_dir().join(format!("rog_cfg_dir_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert!(Config::load(&dir).is_err(), "a directory must not silently give defaults");
        let p = dir.join("latin1.toml");
        fs::write(&p, b"charge_limit = 60 # l\xedmite\n").unwrap();
        let e = Config::load(&p).unwrap_err();
        let _ = fs::remove_dir_all(&dir);
        assert!(e.contains("could not read"), "{e}");
    }

    #[test]
    fn load_required_rejects_a_missing_file() {
        let e = Config::load_required("/nonexistent/rog.toml").unwrap_err();
        assert!(e.contains("does not exist"), "{e}");
        assert!(Config::load_opt("/nonexistent/rog.toml").unwrap().is_none());
    }

    #[test]
    fn missing_file_gives_defaults() {
        let c = Config::load("/nonexistent/rog.toml").unwrap();
        let d = Config::default();
        assert_eq!(c.socket_path, "/run/rogd.sock");
        assert_eq!(c.socket_group, "wheel");
        assert_eq!(c.state_path, "/var/lib/rogd/state.json");
        assert_eq!((c.ac_profile, c.bat_profile), (Some(PlatformProfile::Performance), Some(PlatformProfile::Quiet)));
        assert_eq!(c.charge_limit, Some(80));
        assert!(c.remap_copilot_to_rctrl);
        assert_eq!((c.m4_keycodes, c.m5_keycodes), (vec![203, 186], vec![202, 148]));
        assert_eq!((c.m4_action.as_str(), c.m5_action.as_str()), ("cycle_profile", "cycle_brightness"));
        assert_eq!((c.initial_aura_color, c.initial_aura_mode.as_str(), c.initial_kbd_brightness), (None, "static", None));
        assert_eq!(d.socket_path, c.socket_path);
    }

    #[test]
    fn every_key_is_parsed() {
        let c = load(concat!(
            "socket_path = \"/tmp/s.sock\"\n",
            "socket_group = \"users\"\n",
            "state_path = '/tmp/st.json'\n",
            "ac_profile = \"balanced\"\n",
            "bat_profile = \"nope\"\n",
            "charge_limit = 61\n",
            "remap_copilot_to_rctrl = false\n",
            "m4_keycodes = [1, 2]\n",
            "m5_keycodes = [3]\n",
            "m4_action = \"none\"\n",
            "m5_action = \"cycle_profile\"\n",
            "initial_aura_color = \"\"\n",
            "initial_aura_mode = \"wave\"\n",
            "initial_kbd_brightness = 3\n",
            "no_equals\n",
            "other = 1\n",
        ));
        assert_eq!((c.socket_path.as_str(), c.socket_group.as_str(), c.state_path.as_str()), ("/tmp/s.sock", "users", "/tmp/st.json"));
        assert_eq!((c.ac_profile, c.bat_profile), (Some(PlatformProfile::Balanced), None));
        assert_eq!(c.charge_limit, Some(61));
        assert!(!c.remap_copilot_to_rctrl);
        assert_eq!((c.m4_keycodes, c.m5_keycodes), (vec![1, 2], vec![3]));
        assert_eq!((c.m4_action.as_str(), c.m5_action.as_str()), ("none", "cycle_profile"));
        assert_eq!(c.initial_aura_color, None);
        assert_eq!(c.initial_aura_mode, "wave");
        assert_eq!(c.initial_kbd_brightness, Some(3));
        assert!(load("remap_copilot_to_rctrl = true\n").remap_copilot_to_rctrl);
        assert!(!load("remap_copilot_to_rctrl = yes\n").remap_copilot_to_rctrl);
        assert_eq!(load("charge_limit = x\n").charge_limit, None);
    }

    #[test]
    fn value_edge_cases() {
        assert_eq!(parse_value(r#""unclosed"#), "unclosed");
        assert_eq!(parse_value(r#""trailing slash \"#), "trailing slash ");
        assert_eq!(parse_value("'unclosed"), "unclosed");
        assert_eq!(parse_value("  "), "");
        assert_eq!(parse_value(r#""a" rest"#), "a");
        assert_eq!(parse_u16_list("[1, x, 70000, 3]"), vec![1, 3]);
        assert!(parse_u16_list("[]").is_empty());
    }
}

#[cfg(test)]
mod rule_tests {
    use super::*;

    const GAME: &str = "[[rule]]\nname = \"juego\"\nprocess = \"steam\"\nactions = [\"profile set performance\"]\n";

    #[test]
    fn parses_rules_in_file_order_with_lists_and_defaults() {
        let c = Config::parse(&format!(
            "charge_limit = 70\n{GAME}\n[[rule]]\nname = \"calor_2\" # note\nac = false\nprocess = [\"a\", 'b' # c\n  , \"x,y\"]\ncpu_temp_above = 95\nhysteresis = 3\nactions = [\n  \"profile set quiet\",\n  \"fan auto\", # fans\n]\n"
        ))
        .unwrap();
        assert_eq!(c.charge_limit, Some(70));
        let names: Vec<&str> = c.rules.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["juego", "calor_2"]);
        let (g, h) = (&c.rules[0], &c.rules[1]);
        assert_eq!((g.process.as_slice(), g.hysteresis, g.ac, g.cpu_temp_above), (["steam".to_string()].as_slice(), 5, None, None));
        assert_eq!(g.actions, vec![Command::parse("profile set performance").unwrap()]);
        assert_eq!((h.ac, h.cpu_temp_above, h.hysteresis, h.process.as_slice()), (Some(false), Some(95), 3, ["a".to_string(), "b".into(), "x,y".into()].as_slice()));
        assert_eq!(h.actions.len(), 2);
        assert_eq!(h.conditions(), "ac=false process=a|b|x,y cpu_temp_above=95 hysteresis=3");
        assert!(Config::parse("charge_limit = 70\n").unwrap().rules.is_empty());
    }

    #[test]
    fn invalid_rules_are_config_errors() {
        let err = |body: &str| Config::parse(&format!("[[rule]]\n{body}")).unwrap_err();
        let act = "actions = [\"profile set quiet\"]\n";
        assert!(err(&format!("ac = true\n{act}")).contains("missing name"));
        assert!(err(&format!("name = \"Juego\"\nac = true\n{act}")).contains("invalid name 'Juego'"));
        assert!(err(&format!("name = \"\"\nac = true\n{act}")).contains("invalid"));
        assert!(err(&format!("name = \"a\"\n{act}")).contains("at least one condition"));
        assert!(err(&format!("name = \"a\"\nhysteresis = 3\nac = true\n{act}")).contains("hysteresis without cpu_temp_above"));
        assert!(err("name = \"a\"\nac = true\n").contains("empty actions"));
        assert!(err("name = \"a\"\nac = yes\nactions = [\"fan auto\"]\n").contains("invalid ac 'yes'"));
        assert!(err("name = \"a\"\nac = true\ncpu_temp_above = x\nactions = [\"fan auto\"]\n").contains("invalid cpu_temp_above"));
        assert!(err("name = \"a\"\nac = true\nfoo = 1\nactions = [\"fan auto\"]\n").contains("unknown key 'foo'"));
        assert!(err("name = \"a\"\nac = true\nactions = [\"profile set max\"]\n").contains("action 'profile set max': Invalid profile 'max'"));
        for bad in ["restore", "status", "caps", "rules", "profile get", "mux get", "mux set dedicated"] {
            assert!(err(&format!("name = \"a\"\nac = true\nactions = [\"{bad}\"]\n")).contains("not allowed"), "{bad}");
        }
        assert!(err("name = \"a\"\nac = true\nactions = [\"fan auto\"").contains("unclosed list"));
        assert!(err("name = \"a\"\nac = true\nactions = [fan]\n").contains("use quotes"));
        assert!(err("name = \"a\"\nprocess = [\"\"]\nactions = [\"fan auto\"]\n").contains("empty process"));
        assert!(Config::parse(&format!("{GAME}{GAME}")).unwrap_err().contains("duplicate name"));
        assert!(Config::parse("[[rules]]\n").unwrap_err().contains("Unknown table"));
    }

    #[test]
    fn long_process_name_is_truncated_like_comm() {
        let c = Config::parse("[[rule]]\nname = \"a\"\nprocess = \"abcdefghijklmnopqrst\"\nactions = [\"fan auto\"]\n").unwrap();
        assert_eq!(c.rules[0].process, ["abcdefghijklmno"]);
    }
}
