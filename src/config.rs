use std::fs;
use std::path::Path;

use crate::input::evdev::{KEY_F16, KEY_PROG1, KEY_PROG3, KEY_PROG4};
use crate::protocol::Command;
use crate::sysfs::profile::PlatformProfile;

/// El kernel trunca `/proc/<pid>/comm` a 15 bytes (TASK_COMM_LEN - 1).
const COMM_MAX: usize = 15;

/// Regla de perfil automático (`[[rule]]`): condiciones con AND y acciones del protocolo.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub name: String,
    pub ac: Option<bool>,
    /// Coincide si corre alguno (nombre exacto de `comm`, ya truncado a 15 bytes).
    pub process: Vec<String>,
    /// Sube con `temp >= N` y baja con `temp < N - hysteresis`.
    pub cpu_temp_above: Option<u8>,
    pub hysteresis: u8,
    pub actions: Vec<Command>,
}

impl Rule {
    /// Condiciones en texto, para `rules`.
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
            rules: Vec::new(),
        }
    }
}

impl Config {
    /// Carga un archivo `key = value` (subconjunto plano de TOML) más bloques `[[rule]]`.
    /// Sin archivo, defaults; una regla inválida es error (el daemon no arranca con reglas a medias).
    pub fn load(path: impl AsRef<Path>) -> Result<Self, String> {
        match fs::read_to_string(path) {
            Ok(content) => Self::parse(&content),
            Err(_) => Ok(Self::default()),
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
                    return Err(format!("Tabla desconocida '{line}' (solo existe [[rule]])"));
                }
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim();
            if in_rule {
                let mut text = v.to_string();
                // Una lista puede ocupar varias líneas: se junta hasta que cierre.
                let n = raws.len();
                let value = if text.trim_start().starts_with('[') {
                    loop {
                        match parse_str_list(&text).map_err(|e| format!("regla #{n}: {key}: {e}"))? {
                            Some(list) => break list,
                            None => {
                                let more = lines.next().ok_or_else(|| format!("regla #{n}: {key}: lista sin cerrar"))?;
                                text.push('\n');
                                text.push_str(more);
                            }
                        }
                    }
                } else {
                    vec![parse_value(&text)]
                };
                if let Some(r) = raws.last_mut() {
                    r.set(key, value).map_err(|e| format!("regla #{n}: {e}"))?;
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
                return Err(format!("regla '{}': nombre repetido", rule.name));
            }
            cfg.rules.push(rule);
        }
        Ok(cfg)
    }
}

/// Claves de un `[[rule]]` tal como llegan, sin validar todavía.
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
            if v.len() == 1 { Ok(v.remove(0)) } else { Err(format!("{key} espera un solo valor")) }
        };
        match key {
            "name" => self.name = Some(one(&mut v)?),
            "ac" => {
                self.ac = Some(match one(&mut v)?.as_str() {
                    "true" => true,
                    "false" => false,
                    o => return Err(format!("ac inválido '{o}' (true o false)")),
                })
            }
            "process" => self.process = v,
            "cpu_temp_above" => {
                let s = one(&mut v)?;
                self.cpu_temp_above = Some(s.parse().map_err(|_| format!("cpu_temp_above inválido '{s}' (entero 0..255 °C)"))?);
            }
            "hysteresis" => {
                let s = one(&mut v)?;
                self.hysteresis = Some(s.parse().map_err(|_| format!("hysteresis inválido '{s}' (entero 0..255 °C)"))?);
            }
            "actions" => self.actions = v,
            other => return Err(format!("clave desconocida '{other}'")),
        }
        Ok(())
    }

    fn finish(self, n: usize) -> Result<Rule, String> {
        let name = self.name.ok_or_else(|| format!("regla #{n}: falta name"))?;
        let bad = |m: &str| format!("regla '{name}': {m}");
        if name.is_empty() || !name.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-')) {
            return Err(format!("regla #{n}: name '{name}' inválido (solo a-z, 0-9, _ y -)"));
        }
        if self.ac.is_none() && self.process.is_empty() && self.cpu_temp_above.is_none() {
            return Err(bad("necesita al menos una condición (ac, process o cpu_temp_above)"));
        }
        if self.hysteresis.is_some() && self.cpu_temp_above.is_none() {
            return Err(bad("hysteresis sin cpu_temp_above"));
        }
        let mut process = Vec::new();
        for p in self.process {
            if p.is_empty() || p.contains('\n') {
                return Err(bad("process vacío o con salto de línea"));
            }
            if p.len() > COMM_MAX {
                // Se corta en límite de carácter: `comm` nunca trae más de 15 bytes.
                let cut = (0..=COMM_MAX).rev().find(|&i| p.is_char_boundary(i)).unwrap_or(0);
                eprintln!("[rog-g614d] Aviso: regla '{name}': process '{p}' supera {COMM_MAX} caracteres; el kernel trunca comm, se compara '{}'", &p[..cut]);
                process.push(p[..cut].to_string());
            } else {
                process.push(p);
            }
        }
        if self.actions.is_empty() {
            return Err(bad("actions vacío"));
        }
        let mut actions = Vec::new();
        for line in &self.actions {
            let cmd = Command::parse(line).map_err(|e| bad(&format!("acción '{line}': {e}")))?;
            if matches!(cmd, Command::Restore | Command::Status | Command::Caps | Command::Rules | Command::ProfileGet | Command::MuxGet) {
                return Err(bad(&format!("acción '{line}' no permitida (restore y los comandos de solo lectura no cambian nada)")));
            }
            // El MUX pide reinicio y no se revierte al desactivarse: no puede cambiar solo por un proceso o la temperatura.
            if matches!(cmd, Command::MuxSet(_)) {
                return Err(bad(&format!("acción '{line}' no permitida (el MUX requiere reinicio)")));
            }
            actions.push(cmd);
        }
        Ok(Rule { name, ac: self.ac, process, cpu_temp_above: self.cpu_temp_above, hysteresis: self.hysteresis.unwrap_or(5), actions })
    }
}

/// Lista TOML de cadenas (puede abarcar varias líneas). `Ok(None)` = aún sin cerrar.
fn parse_str_list(s: &str) -> Result<Option<Vec<String>>, String> {
    let mut c = s.trim_start().chars();
    c.next(); // el '[' lo comprobó el llamador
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
            Some(o) => return Err(format!("elemento inválido '{o}' en la lista (usa comillas)")),
        }
    }
}

/// Valor TOML de una línea: "básico" (escapes \\ \" \n \t), 'literal' o desnudo hasta `#`.
/// Cortar en `#` antes de mirar las comillas perdía `"#ff0033"` y los comandos con `#`.
fn parse_value(raw: &str) -> String {
    let raw = raw.trim();
    let mut chars = raw.chars();
    match chars.next() {
        Some('"') => take_basic(&mut chars).0,
        Some('\'') => chars.take_while(|&c| c != '\'').collect(),
        _ => raw.split('#').next().unwrap_or("").trim().to_string(),
    }
}

/// Cuerpo de una cadena básica tras la comilla de apertura; `true` si encontró la de cierre.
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
        let c = Config::load(&p).unwrap();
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
        let c = Config::load(&p).unwrap();
        let _ = fs::remove_file(&p);
        c
    }

    #[test]
    fn missing_file_gives_defaults() {
        let c = Config::load("/nonexistent/rog.toml").unwrap();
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

#[cfg(test)]
mod rule_tests {
    use super::*;

    const GAME: &str = "[[rule]]\nname = \"juego\"\nprocess = \"steam\"\nactions = [\"profile set performance\"]\n";

    #[test]
    fn parses_rules_in_file_order_with_lists_and_defaults() {
        let c = Config::parse(&format!(
            "charge_limit = 70\n{GAME}\n[[rule]]\nname = \"calor_2\" # nota\nac = false\nprocess = [\"a\", 'b' # c\n  , \"x,y\"]\ncpu_temp_above = 95\nhysteresis = 3\nactions = [\n  \"profile set quiet\",\n  \"fan auto\", # ventiladores\n]\n"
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
        assert!(err(&format!("ac = true\n{act}")).contains("falta name"));
        assert!(err(&format!("name = \"Juego\"\nac = true\n{act}")).contains("name 'Juego' inválido"));
        assert!(err(&format!("name = \"\"\nac = true\n{act}")).contains("inválido"));
        assert!(err(&format!("name = \"a\"\n{act}")).contains("al menos una condición"));
        assert!(err(&format!("name = \"a\"\nhysteresis = 3\nac = true\n{act}")).contains("hysteresis sin cpu_temp_above"));
        assert!(err("name = \"a\"\nac = true\n").contains("actions vacío"));
        assert!(err("name = \"a\"\nac = yes\nactions = [\"fan auto\"]\n").contains("ac inválido 'yes'"));
        assert!(err("name = \"a\"\nac = true\ncpu_temp_above = x\nactions = [\"fan auto\"]\n").contains("cpu_temp_above inválido"));
        assert!(err("name = \"a\"\nac = true\nfoo = 1\nactions = [\"fan auto\"]\n").contains("clave desconocida 'foo'"));
        assert!(err("name = \"a\"\nac = true\nactions = [\"profile set max\"]\n").contains("acción 'profile set max': Perfil inválido 'max'"));
        for bad in ["restore", "status", "caps", "rules", "profile get", "mux get", "mux set dedicated"] {
            assert!(err(&format!("name = \"a\"\nac = true\nactions = [\"{bad}\"]\n")).contains("no permitida"), "{bad}");
        }
        assert!(err("name = \"a\"\nac = true\nactions = [\"fan auto\"").contains("lista sin cerrar"));
        assert!(err("name = \"a\"\nac = true\nactions = [fan]\n").contains("usa comillas"));
        assert!(err("name = \"a\"\nprocess = [\"\"]\nactions = [\"fan auto\"]\n").contains("process vacío"));
        assert!(Config::parse(&format!("{GAME}{GAME}")).unwrap_err().contains("nombre repetido"));
        assert!(Config::parse("[[regla]]\n").unwrap_err().contains("Tabla desconocida"));
    }

    #[test]
    fn long_process_name_is_truncated_like_comm() {
        let c = Config::parse("[[rule]]\nname = \"a\"\nprocess = \"abcdefghijklmnopqrst\"\nactions = [\"fan auto\"]\n").unwrap();
        assert_eq!(c.rules[0].process, ["abcdefghijklmno"]);
    }
}
