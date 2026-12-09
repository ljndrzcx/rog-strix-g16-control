use std::fs;
use std::path::Path;

use crate::input::evdev::{KEY_F16, KEY_PROG1, KEY_PROG3, KEY_PROG4};
use crate::sysfs::profile::PlatformProfile;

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
}

impl Default for Config {
    fn default() -> Self {
        Self {
            socket_path: "/run/rog-g614d.sock".into(),
            socket_group: "wheel".into(),
            state_path: "/var/lib/rog-g614/state.json".into(),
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
        }
    }
}

impl Config {
    /// Carga un archivo `key = value` (subconjunto plano de TOML).
    pub fn load(path: impl AsRef<Path>) -> Self {
        let mut cfg = Self::default();
        let Ok(content) = fs::read_to_string(path) else {
            return cfg;
        };
        for raw_line in content.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim();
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
        cfg
    }
}

/// Valor TOML de una línea: "básico" (escapes \\ \" \n \t), 'literal' o desnudo hasta `#`.
/// Cortar en `#` antes de mirar las comillas perdía `"#ff0033"` y los comandos con `#`.
fn parse_value(raw: &str) -> String {
    let raw = raw.trim();
    let mut chars = raw.chars();
    match chars.next() {
        Some('"') => {
            let mut out = String::new();
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' => match chars.next() {
                        Some('n') => out.push('\n'),
                        Some('t') => out.push('\t'),
                        Some(other) => out.push(other),
                        None => break,
                    },
                    c => out.push(c),
                }
            }
            out
        }
        Some('\'') => chars.take_while(|&c| c != '\'').collect(),
        _ => raw.split('#').next().unwrap_or("").trim().to_string(),
    }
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
        assert_eq!(parse_value(" 80 # límite"), "80");
    }

    #[test]
    fn load_regression_hash_color_and_quoted_command() {
        let p = std::env::temp_dir().join(format!("rog_cfg_{}.toml", std::process::id()));
        fs::write(
            &p,
            "# comentario\n[seccion]\ninitial_aura_color = \"#ff0033\"\nm4_action = \"sh -c 'notify-send hola'\"\ncharge_limit = 70 # tope\n",
        )
        .unwrap();
        let c = Config::load(&p);
        let _ = fs::remove_file(&p);
        assert_eq!(c.initial_aura_color.as_deref(), Some("#ff0033"));
        assert_eq!(c.m4_action, "sh -c 'notify-send hola'");
        assert_eq!(c.charge_limit, Some(70));
    }
}

#[cfg(test)]
mod load_tests {
    use super::*;

    fn load(body: &str) -> Config {
        let p = std::env::temp_dir().join(format!("rog_cfg_load_{}_{}.toml", std::process::id(), body.len()));
        fs::write(&p, body).unwrap();
        let c = Config::load(&p);
        let _ = fs::remove_file(&p);
        c
    }

    #[test]
    fn missing_file_gives_defaults() {
        let c = Config::load("/nonexistent/rog.toml");
        let d = Config::default();
        assert_eq!(c.socket_path, "/run/rog-g614d.sock");
        assert_eq!(c.socket_group, "wheel");
        assert_eq!(c.state_path, "/var/lib/rog-g614/state.json");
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
            "sin_igual\n",
            "otra = 1\n",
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
        assert_eq!(parse_value(r#""sin cierre"#), "sin cierre");
        assert_eq!(parse_value(r#""barra final \"#), "barra final ");
        assert_eq!(parse_value("'sin cierre"), "sin cierre");
        assert_eq!(parse_value("  "), "");
        assert_eq!(parse_value(r#""a" resto"#), "a");
        assert_eq!(parse_u16_list("[1, x, 70000, 3]"), vec![1, 3]);
        assert!(parse_u16_list("[]").is_empty());
    }
}
