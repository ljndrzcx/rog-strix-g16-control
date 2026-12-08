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
            let line = raw_line.split('#').next().unwrap_or("").trim();
            if line.is_empty() || line.starts_with('[') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim();
            let val = v.trim().trim_matches('"').trim_matches('\'');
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
}
