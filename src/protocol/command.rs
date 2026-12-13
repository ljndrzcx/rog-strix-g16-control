use std::fmt;

use crate::hid::aura::{
    set_aura_effect, set_kbd_brightness, set_lamparray_autonomous, set_lamparray_multi,
    set_lamparray_solid, AuraMode, AuraSpeed, AuraZone, Rgb,
};
use crate::sysfs::fans::{FanChannel, FanCurve};
use crate::sysfs::profile::PlatformProfile;
use crate::sysfs::{armoury, battery, fans, profile};

const USO_POWER_SET: &str = "Uso: power set <atributo de asus-armoury, ver `rogctl caps`> <valor>";
const USO_FAN: &str = "Uso: fan auto | fan set <cpu|gpu|mid> <t1:p1,...,t8:p8>";
const USO_AURA: &str = "Uso: aura brightness <0..3> | aura color <RRGGBB> [modo] [vel] [zona] | aura lamparray <RRGGBB> [intensidad 0..255] | aura leds <id:RRGGBB,...> | aura autonomous <on|off>";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MuxMode {
    Dedicated = 0,
    Hybrid = 1,
}

impl MuxMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dedicated => "dedicated",
            Self::Hybrid => "hybrid",
        }
    }
}

/// Hueco de `state.json` donde el daemon guarda el último comando para reaplicarlo tras reiniciar o suspender.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersistSlot {
    Brightness,
    Aura,
    /// `battery limit N`: overrides the config's `charge_limit` on every restore.
    ChargeLimit,
    /// `fan auto` / `fan set`: whether the daemon may re-enable the custom curves.
    Fans,
}

/// Comando del protocolo del daemon. El texto se parsea una sola vez aquí; `Display` da la forma canónica
/// que viaja por el socket y se guarda en `state.json`, y `parse(cmd.to_string()) == cmd`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Status,
    /// Qué expone este equipo (ver `caps::Capabilities`).
    Caps,
    /// Solo lo atiende el daemon: reaplica el estado guardado.
    Restore,
    /// Solo lo atiende el daemon: regla automática activa y lista de reglas.
    Rules,
    ProfileGet,
    ProfileNext,
    ProfileSet(PlatformProfile),
    BatteryLimit(u8),
    PowerSet { attr: String, value: i32 },
    MuxGet,
    MuxSet(MuxMode),
    FanAuto,
    FanSet(FanCurve),
    AuraBrightness(u8),
    AuraAutonomous(bool),
    AuraLampArray { color: Rgb, intensity: u8 },
    AuraLeds(Vec<(u16, Rgb)>),
    AuraColor { color: Rgb, mode: AuraMode, speed: AuraSpeed, zone: AuraZone },
}

impl Command {
    /// Consultas sin efecto en el hardware. El daemon no las registra (la TUI las sondea cada pocos segundos)
    /// y no valen como acción de regla.
    pub fn is_query(&self) -> bool {
        matches!(self, Self::Status | Self::Caps | Self::Rules | Self::ProfileGet | Self::MuxGet)
    }

    /// Parseo estricto: un opcional ausente toma su valor por defecto, pero uno mal escrito o
    /// un argumento de más es error (antes `aura color ff0033 breath` se aplicaba como `static`).
    pub fn parse(line: &str) -> Result<Self, String> {
        let mut t = line.split_whitespace();
        let cmd = Self::parse_tokens(&mut t)?;
        let rest: Vec<&str> = t.collect();
        if rest.is_empty() {
            Ok(cmd)
        } else {
            Err(format!("Sobran argumentos: '{}'", rest.join(" ")))
        }
    }

    fn parse_tokens<'a>(t: &mut impl Iterator<Item = &'a str>) -> Result<Self, String> {
        let head = t.next().ok_or("Comando vacío")?;
        Ok(match head {
            "status" => Self::Status,
            "caps" => Self::Caps,
            "restore" => Self::Restore,
            "rules" => Self::Rules,
            "profile" => match t.next() {
                None | Some("get") => Self::ProfileGet,
                Some("next") => Self::ProfileNext,
                Some("set") => {
                    let raw = t.next().ok_or("Uso: profile set <quiet|balanced|performance>")?;
                    Self::ProfileSet(
                        PlatformProfile::from_str(raw).ok_or_else(|| format!("Invalid profile '{raw}'"))?,
                    )
                }
                Some(other) => return Err(format!("Subcomando profile desconocido: {other}")),
            },
            "battery" => match t.next() {
                Some("limit") => Self::BatteryLimit(
                    t.next()
                        .ok_or("Uso: battery limit <40..100>")?
                        .parse()
                        .map_err(|_| "Límite de batería inválido")?,
                ),
                _ => return Err("Uso: battery limit <40..100>".into()),
            },
            "power" => match t.next() {
                Some("set") => {
                    let attr = t.next().ok_or(USO_POWER_SET)?.to_string();
                    let value = t
                        .next()
                        .ok_or("Falta el valor numérico")?
                        .parse()
                        .map_err(|_| "Valor entero inválido")?;
                    Self::PowerSet { attr, value }
                }
                _ => return Err("Uso: power set <atributo> <valor>".into()),
            },
            "mux" => match t.next() {
                None | Some("get" | "status") => Self::MuxGet,
                Some("set") => {
                    let mode = t.next().ok_or("Uso: mux set <dedicated|hybrid|0|1>")?;
                    Self::MuxSet(match mode.to_ascii_lowercase().as_str() {
                        "0" | "dedicated" | "dgpu" => MuxMode::Dedicated,
                        "1" | "hybrid" | "optimus" => MuxMode::Hybrid,
                        _ => return Err("Valor MUX inválido: usa dedicated (0) o hybrid (1)".into()),
                    })
                }
                Some(other) => return Err(format!("Subcomando mux desconocido: {other}")),
            },
            "fan" => match t.next() {
                Some("auto") => Self::FanAuto,
                Some("set") => {
                    let ch_s = t.next().ok_or("Uso: fan set <cpu|gpu|mid> <t1:p1,...,t8:p8>")?;
                    let spec = t.next().ok_or("Falta especificación de 8 puntos temp:pct")?;
                    let ch = FanChannel::from_str(ch_s)
                        .ok_or_else(|| format!("Canal inválido '{ch_s}' (usa cpu, gpu o mid)"))?;
                    Self::FanSet(fans::parse_curve_spec(ch, spec)?)
                }
                _ => return Err(USO_FAN.into()),
            },
            "aura" => match t.next() {
                Some("brightness") => {
                    let lvl: u8 = t
                        .next()
                        .ok_or("Uso: aura brightness <0..3>")?
                        .parse()
                        .map_err(|_| "Nivel de brillo inválido (0..3)")?;
                    if lvl > 3 {
                        return Err("Nivel de brillo inválido (0..3)".into());
                    }
                    Self::AuraBrightness(lvl)
                }
                Some("autonomous") => Self::AuraAutonomous(match t.next() {
                    Some("on" | "1" | "true") => true,
                    Some("off" | "0" | "false") => false,
                    _ => return Err("Uso: aura autonomous <on|off>".into()),
                }),
                Some("lamparray") => {
                    let color =
                        Rgb::from_hex(t.next().ok_or("Uso: aura lamparray <RRGGBB> [intensidad 0..255]")?)?;
                    let intensity = optional(t.next(), |s| s.parse().ok(), "Intensidad inválida", 255)?;
                    Self::AuraLampArray { color, intensity }
                }
                Some("leds") => {
                    let spec = t
                        .next()
                        .ok_or("Uso: aura leds <id:RRGGBB,id:RRGGBB,...> (ej. 0:ff0000,4:00ffcc)")?;
                    let mut leds = Vec::new();
                    for part in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                        let (id_s, hex) = part
                            .split_once(':')
                            .ok_or_else(|| format!("Formato inválido '{part}', esperado id:RRGGBB"))?;
                        let id: u16 = id_s
                            .trim()
                            .parse()
                            .map_err(|_| format!("ID de LED inválido '{id_s}'"))?;
                        leds.push((id, Rgb::from_hex(hex)?));
                    }
                    if leds.is_empty() {
                        return Err("Sin LEDs para actualizar".into());
                    }
                    Self::AuraLeds(leds)
                }
                Some("color") => {
                    let color = Rgb::from_hex(t.next().ok_or(
                        "Uso: aura color <RRGGBB> [static|breathe|cycle|wave|pulse] [low|med|high] [all|key1..key4|lightbar]",
                    )?)?;
                    let mode = optional(t.next(), AuraMode::from_str, "Modo Aura inválido", AuraMode::Static)?;
                    let speed = optional(t.next(), AuraSpeed::from_str, "Velocidad inválida", AuraSpeed::Med)?;
                    let zone = optional(t.next(), AuraZone::from_str, "Zona Aura inválida", AuraZone::All)?;
                    Self::AuraColor { color, mode, speed, zone }
                }
                _ => return Err(USO_AURA.into()),
            },
            other => return Err(format!("Comando desconocido: '{other}'")),
        })
    }

    /// Qué hueco de `state.json` actualiza este comando tras aplicarse con éxito.
    pub fn persist_slot(&self) -> Option<PersistSlot> {
        match self {
            Self::AuraBrightness(_) => Some(PersistSlot::Brightness),
            // `autonomous` también ocupa el hueco Aura: si no, el siguiente restore repinta el último color.
            Self::AuraColor { .. } | Self::AuraLampArray { .. } | Self::AuraLeds(_) | Self::AuraAutonomous(_) => {
                Some(PersistSlot::Aura)
            }
            Self::BatteryLimit(_) => Some(PersistSlot::ChargeLimit),
            Self::FanAuto | Self::FanSet(_) => Some(PersistSlot::Fans),
            _ => None,
        }
    }

    /// Aplica el comando al hardware (lo comparten el daemon y el modo directo de `rogctl`).
    pub fn execute(&self) -> Result<String, String> {
        self.execute_with(true)
    }

    /// Como `execute`. `reenable_curves=false` deja `pwmN_enable` como esté tras `profile next|set`:
    /// el daemon lo usa mientras la usuaria tenga elegido `fan auto`.
    pub fn execute_with(&self, reenable_curves: bool) -> Result<String, String> {
        // Un nodo ausente en sysfs/hidraw casi siempre es hardware que este modelo no tiene.
        let e = |err: std::io::Error| match err.kind() {
            std::io::ErrorKind::NotFound => format!("not supported on this machine ({err})"),
            _ => err.to_string(),
        };
        match self {
            Self::Status => Ok(super::format_status()),
            Self::Caps => Ok(crate::caps::Capabilities::detect().to_text()),
            Self::Restore => Err("restore requiere el daemon rogd".into()),
            Self::Rules => Err("rules requiere el daemon rogd".into()),
            Self::ProfileGet => profile::read_profile().map(|p| p.as_str().to_string()).map_err(e),
            Self::ProfileNext => {
                let p = profile::cycle_profile().map_err(e)?;
                if reenable_curves {
                    let _ = fans::enable_custom_curves();
                }
                Ok(format!("Perfil cambiado a: {}", p.as_str()))
            }
            Self::ProfileSet(p) => {
                profile::set_profile(*p).map_err(e)?;
                if reenable_curves {
                    let _ = fans::enable_custom_curves();
                }
                Ok(format!("Perfil aplicado: {}", p.as_str()))
            }
            Self::BatteryLimit(v) => {
                battery::set_charge_limit(*v).map_err(e)?;
                Ok(format!("Límite de carga ajustado a {v}%"))
            }
            Self::PowerSet { attr, value } => {
                armoury::write_attr(attr, *value).map_err(e)?;
                Ok(format!("{attr} = {value}"))
            }
            Self::MuxGet => {
                let attr = armoury::read_attr("gpu_mux_mode").map_err(e)?;
                Ok(format!(
                    "gpu_mux_mode = {} ({})",
                    attr.current,
                    if attr.current == 0 { "dedicated/dGPU" } else { "hybrid/Optimus" }
                ))
            }
            Self::MuxSet(mode) => {
                armoury::write_attr("gpu_mux_mode", *mode as i32).map_err(e)?;
                Ok(format!("gpu_mux_mode = {} (requiere reinicio para surtir efecto)", *mode as i32))
            }
            Self::FanAuto => {
                fans::reset_fans_auto().map_err(e)?;
                Ok("Ventiladores devueltos al control automático del EC".into())
            }
            Self::FanSet(curve) => {
                fans::write_fan_curve(curve).map_err(e)?;
                Ok(format!("Curva aplicada a ventilador {}", curve.channel.label()))
            }
            Self::AuraBrightness(lvl) => {
                set_kbd_brightness(*lvl).map_err(e)?;
                Ok(format!("Brillo de teclado ajustado a {lvl}/3 vía HID 0x5a"))
            }
            Self::AuraAutonomous(on) => {
                set_lamparray_autonomous(*on).map_err(e)?;
                Ok(format!("LampArray AutonomousMode = {on}"))
            }
            Self::AuraLampArray { color, intensity } => {
                let count = set_lamparray_solid(*color, *intensity).map_err(e)?;
                Ok(format!("LampArray aplicado a {count} LEDs: #{color} (intensidad {intensity})"))
            }
            Self::AuraLeds(leds) => {
                let entries: Vec<(u16, Rgb, u8)> = leds.iter().map(|&(id, c)| (id, c, 255)).collect();
                let n = set_lamparray_multi(&entries).map_err(e)?;
                Ok(format!("LampArray multi-LED aplicado a {n} LEDs"))
            }
            Self::AuraColor { color, mode, speed, zone } => {
                set_aura_effect(*zone, *mode, *color, Rgb { r: 0, g: 0, b: 0 }, *speed).map_err(e)?;
                Ok(format!("Aura aplicado: #{color} modo={mode:?} vel={speed:?} zona={zone:?}"))
            }
        }
    }
}

/// Argumento opcional: ausente -> `default`; presente pero inválido -> error con el texto recibido.
fn optional<T>(tok: Option<&str>, parse: impl Fn(&str) -> Option<T>, what: &str, default: T) -> Result<T, String> {
    match tok {
        None => Ok(default),
        Some(s) => parse(s).ok_or_else(|| format!("{what} '{s}'")),
    }
}

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Status => f.write_str("status"),
            Self::Caps => f.write_str("caps"),
            Self::Restore => f.write_str("restore"),
            Self::Rules => f.write_str("rules"),
            Self::ProfileGet => f.write_str("profile get"),
            Self::ProfileNext => f.write_str("profile next"),
            Self::ProfileSet(p) => write!(f, "profile set {}", p.as_str()),
            Self::BatteryLimit(v) => write!(f, "battery limit {v}"),
            Self::PowerSet { attr, value } => write!(f, "power set {attr} {value}"),
            Self::MuxGet => f.write_str("mux get"),
            Self::MuxSet(mode) => write!(f, "mux set {}", mode.as_str()),
            Self::FanAuto => f.write_str("fan auto"),
            Self::FanSet(curve) => {
                write!(f, "fan set {} ", curve.channel.label())?;
                for (i, pt) in curve.points.iter().enumerate() {
                    let sep = if i == 0 { "" } else { "," };
                    write!(f, "{sep}{}:{}", pt.temp_c, fans::pwm_to_pct(pt.pwm))?;
                }
                Ok(())
            }
            Self::AuraBrightness(lvl) => write!(f, "aura brightness {lvl}"),
            Self::AuraAutonomous(on) => write!(f, "aura autonomous {}", if *on { "on" } else { "off" }),
            Self::AuraLampArray { color, intensity } => write!(f, "aura lamparray {color} {intensity}"),
            Self::AuraLeds(leds) => {
                f.write_str("aura leds ")?;
                for (i, (id, color)) in leds.iter().enumerate() {
                    let sep = if i == 0 { "" } else { "," };
                    write!(f, "{sep}{id}:{color}")?;
                }
                Ok(())
            }
            Self::AuraColor { color, mode, speed, zone } => {
                write!(f, "aura color {color} {} {} {}", mode.as_str(), speed.as_str(), zone.as_str())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid::raw::tests::{hid, AURA_DESC, LAMP_DESC};
    use crate::protocol::tests::{laptop, run, ARM, CURVE, PROFILE};
    use crate::sysfs::fake::{FakeRoot, XorShift};

    #[test]
    fn queries_are_read_only_commands_only() {
        for q in ["status", "caps", "rules", "profile get", "mux get"] {
            assert!(Command::parse(q).unwrap().is_query(), "{q}");
        }
        for w in ["restore", "profile set quiet", "profile next", "battery limit 80", "fan auto", "mux set hybrid"] {
            assert!(!Command::parse(w).unwrap().is_query(), "{w}");
        }
    }

    #[test]
    fn display_is_canonical_and_parses_back() {
        let spec = "30:0,45:1,55:10,65:25,75:45,82:65,88:99,93:100";
        for line in [
            "status",
            "caps",
            "restore",
            "rules",
            "profile get",
            "profile next",
            "profile set performance",
            "battery limit 60",
            "power set ppt_pl1_spl -5",
            "mux get",
            "mux set dedicated",
            "mux set hybrid",
            "fan auto",
            &format!("fan set mid {spec}"),
            "aura brightness 0",
            "aura brightness 3",
            "aura autonomous on",
            "aura autonomous off",
            "aura lamparray 0a0b0c 7",
            "aura leds 0:ff0033,7:a855f7",
            "aura color ff0033 breathe high lightbar",
        ] {
            let cmd = Command::parse(line).unwrap();
            assert_eq!(cmd.to_string(), line);
            assert_eq!(Command::parse(&cmd.to_string()), Ok(cmd));
        }
        // Alias y opcionales ausentes se normalizan a la forma canónica.
        for (alias, canon) in [
            ("profile", "profile get"),
            ("  profile   set turbo ", "profile set performance"),
            ("mux", "mux get"),
            ("mux status", "mux get"),
            ("mux set 0", "mux set dedicated"),
            ("mux set Optimus", "mux set hybrid"),
            ("aura autonomous 1", "aura autonomous on"),
            ("aura autonomous false", "aura autonomous off"),
            ("aura lamparray #FF0000", "aura lamparray ff0000 255"),
            ("aura leds 0:FF0000,,4:00ff00,", "aura leds 0:ff0000,4:00ff00"),
            ("aura color 00FF00", "aura color 00ff00 static med all"),
            ("aura color 00ff00 rainbow fast bar", "aura color 00ff00 cycle high lightbar"),
        ] {
            assert_eq!(Command::parse(alias).unwrap().to_string(), canon, "{alias}");
        }
    }

    /// Fuzz determinista: `parse` nunca hace panic y lo que parsea sobrevive a `to_string` + `parse`.
    #[test]
    fn fuzz_parse_never_panics_and_roundtrips() {
        const SEEDS: &[&str] = &[
            "status", "caps", "restore", "rules", "profile set performance", "profile next", "battery limit 60",
            "power set ppt_pl1_spl -5", "mux set dedicated", "fan auto",
            "fan set mid 30:0,45:1,55:10,65:25,75:45,82:65,88:99,93:100", "aura brightness 3",
            "aura autonomous on", "aura lamparray 0a0b0c 7", "aura leds 0:ff0033,7:a855f7,65535:#FFFFFF",
            "aura color ff0033 breathe high lightbar",
        ];
        const WORDS: &[&str] = &[
            "aura", "leds", "color", "fan", "set", "cpu", "mid", "power", "mux", "profile", "battery", "limit",
            "0:ff0000,", "30:0,45:1,55:10,65:25,75:45,82:65,88:99,93:100", "#", "ff00zz", "-1", "65536", "255", "\u{a0}",
        ];
        const CHARS: &[char] = &[' ', '\t', ':', ',', '#', '%', '-', '+', '0', '9', 'f', 'Z', 'é', '\u{a0}', '\0', '\n', '\u{10ffff}'];
        let mut rng = XorShift(0x9E37_79B9_7F4A_7C15);
        let (mut ok, mut seen) = (0, std::collections::HashSet::new());
        for _ in 0..20_000 {
            let mut line: Vec<char> = match rng.below(3) {
                0 => (0..rng.below(40)).map(|_| CHARS[rng.below(CHARS.len())]).collect(),
                1 => (0..rng.below(8)).map(|_| WORDS[rng.below(WORDS.len())]).collect::<Vec<_>>().join(" ").chars().collect(),
                _ => SEEDS[rng.below(SEEDS.len())].chars().collect(),
            };
            for _ in 0..rng.below(5) {
                let i = rng.below(line.len() + 1);
                match rng.below(5) {
                    0 if i < line.len() => { line.remove(i); }
                    1 => line.insert(i, CHARS[rng.below(CHARS.len())]),
                    2 if i < line.len() => line[i] = CHARS[rng.below(CHARS.len())],
                    3 => line.truncate(i),
                    _ if i < line.len() => line.extend_from_within(i..),
                    _ => {}
                }
            }
            let line: String = line.into_iter().collect();
            let parsed = std::panic::catch_unwind(|| Command::parse(&line))
                .unwrap_or_else(|_| panic!("Command::parse hizo panic con {line:?}"));
            if let Ok(cmd) = parsed {
                let canon = cmd.to_string();
                assert!(!canon.contains('\n'), "forma canónica con salto de línea: {line:?}");
                assert_eq!(Command::parse(&canon), Ok(cmd), "{line:?} -> {canon:?}");
                ok += 1;
                seen.insert(canon.split(' ').next().unwrap_or("").to_string());
            }
        }
        // Que el fuzz llegue a comandos válidos de varias familias, no solo a errores.
        assert!(ok > 500 && seen.len() >= 6, "cobertura pobre: {ok} válidos, familias {seen:?}");
    }

    #[test]
    fn fan_percent_roundtrips_for_every_value() {
        for pct in 0..=100u8 {
            let spec = format!("30:{pct},40:{pct},50:{pct},60:{pct},70:{pct},80:{pct},90:{pct},100:{pct}");
            let line = format!("fan set cpu {spec}");
            assert_eq!(Command::parse(&line).unwrap().to_string(), line);
        }
    }

    #[test]
    fn strict_parse_rejects_typos_and_leftovers() {
        let err = |line: &str| Command::parse(line).unwrap_err();
        assert_eq!(err(""), "Comando vacío");
        assert_eq!(err("   "), "Comando vacío");
        assert_eq!(err("aura color 00ff00 breath"), "Modo Aura inválido 'breath'");
        assert_eq!(err("aura color 00ff00 static rapido"), "Velocidad inválida 'rapido'");
        assert_eq!(err("aura color 00ff00 static low teclado"), "Zona Aura inválida 'teclado'");
        assert_eq!(err("aura lamparray ff0000 999"), "Intensidad inválida '999'");
        assert_eq!(err("aura brightness 4"), "Nivel de brillo inválido (0..3)");
        // Antes el espacio tras la coma hacía que el LED 4 se perdiera en silencio.
        assert_eq!(err("aura leds 0:ff0000, 4:00ff00"), "Sobran argumentos: '4:00ff00'");
        assert_eq!(err("profile get ya"), "Sobran argumentos: 'ya'");
        assert_eq!(err("mux toggle"), "Subcomando mux desconocido: toggle");
        assert_eq!(err("restore all now"), "Sobran argumentos: 'all now'");
    }

    #[test]
    fn persist_slots() {
        let slot = |line: &str| Command::parse(line).unwrap().persist_slot();
        assert_eq!(slot("aura brightness 2"), Some(PersistSlot::Brightness));
        assert_eq!(slot("battery limit 60"), Some(PersistSlot::ChargeLimit));
        assert_eq!(slot("fan auto"), Some(PersistSlot::Fans));
        for line in ["aura color ff0000", "aura lamparray ff0000", "aura leds 0:ff0000", "aura autonomous on", "aura autonomous off"] {
            assert_eq!(slot(line), Some(PersistSlot::Aura), "{line}");
        }
        for line in ["profile set quiet", "status", "restore"] {
            assert_eq!(slot(line), None, "{line}");
        }
    }

    #[test]
    fn restore_needs_the_daemon() {
        let _r = FakeRoot::new();
        assert_eq!(run("restore"), Err("restore requiere el daemon rogd".into()));
        assert_eq!(run("rules"), Err("rules requiere el daemon rogd".into()));
    }

    #[test]
    fn profile_commands() {
        let r = laptop();
        assert_eq!(run("profile"), Ok("performance".into()));
        assert_eq!(run("profile get"), Ok("performance".into()));
        assert_eq!(run("profile next"), Ok("Perfil cambiado a: quiet".into()));
        assert_eq!(r.read(&format!("{CURVE}/pwm2_enable")), "1\n");
        assert_eq!(run("profile set balanced"), Ok("Perfil aplicado: balanced".into()));
        assert_eq!(r.read(PROFILE), "balanced\n");
        r.write(&format!("{CURVE}/pwm3_enable"), "2\n");
        run("profile set turbo").unwrap();
        assert_eq!(r.read(&format!("{CURVE}/pwm3_enable")), "1\n");
        assert_eq!(run("profile set"), Err("Uso: profile set <quiet|balanced|performance>".into()));
        assert_eq!(run("profile set max"), Err("Invalid profile 'max'".into()));
        assert_eq!(run("profile foo"), Err("Subcomando profile desconocido: foo".into()));
        let _bare = FakeRoot::new();
        assert!(run("profile get").is_err());
        assert!(run("profile next").is_err());
        assert!(run("profile set quiet").is_err());
    }

    #[test]
    fn battery_power_and_mux_commands() {
        let r = laptop();
        assert_eq!(run("battery limit 60"), Ok("Límite de carga ajustado a 60%".into()));
        assert_eq!(r.read("/sys/class/power_supply/BAT0/charge_control_end_threshold"), "60\n");
        assert_eq!(run("battery limit"), Err("Uso: battery limit <40..100>".into()));
        assert_eq!(run("battery limit x"), Err("Límite de batería inválido".into()));
        assert!(run("battery limit 30").unwrap_err().contains("fuera de rango"));
        assert_eq!(run("battery"), Err("Uso: battery limit <40..100>".into()));

        assert_eq!(run("power set ppt_pl1_spl 100"), Ok("ppt_pl1_spl = 100".into()));
        assert_eq!(r.read(&format!("{ARM}/ppt_pl1_spl/current_value")), "100\n");
        assert!(run("power set ppt_pl1_spl 500").unwrap_err().contains("mayor que el máximo"));
        assert!(run("power set ../../x 1").unwrap_err().contains("Atributo inválido"));
        assert!(run("power set").unwrap_err().starts_with("Uso: power set <atributo"));
        assert_eq!(run("power set ppt_pl1_spl"), Err("Falta el valor numérico".into()));
        assert_eq!(run("power set ppt_pl1_spl x"), Err("Valor entero inválido".into()));
        assert_eq!(run("power"), Err("Uso: power set <atributo> <valor>".into()));

        assert_eq!(run("mux"), Ok("gpu_mux_mode = 1 (hybrid/Optimus)".into()));
        assert_eq!(run("mux set dGPU"), Ok("gpu_mux_mode = 0 (requiere reinicio para surtir efecto)".into()));
        assert_eq!(run("mux status"), Ok("gpu_mux_mode = 0 (dedicated/dGPU)".into()));
        for (m, v) in [("0", "0"), ("dedicated", "0"), ("1", "1"), ("hybrid", "1"), ("optimus", "1")] {
            run(&format!("mux set {m}")).unwrap();
            assert_eq!(r.read(&format!("{ARM}/gpu_mux_mode/current_value")), format!("{v}\n"), "{m}");
        }
        assert_eq!(run("mux set 2"), Err("Valor MUX inválido: usa dedicated (0) o hybrid (1)".into()));
        assert_eq!(run("mux set"), Err("Uso: mux set <dedicated|hybrid|0|1>".into()));
        let _bare = FakeRoot::new();
        assert!(run("mux").is_err());
        assert!(run("mux set 1").is_err());
    }

    #[test]
    fn fan_commands() {
        let r = laptop();
        r.write(&format!("{CURVE}/pwm1_enable"), "1\n");
        assert_eq!(run("fan auto"), Ok("Ventiladores devueltos al control automático del EC".into()));
        assert_eq!(r.read(&format!("{CURVE}/pwm1_enable")), "2\n");
        let spec = "30:0,45:0,55:10,65:25,75:45,82:65,88:85,93:100";
        assert_eq!(run(&format!("fan set gpu {spec}")), Ok("Curva aplicada a ventilador gpu".into()));
        assert_eq!(r.read(&format!("{CURVE}/pwm2_auto_point8_temp")), "93\n");
        assert_eq!(r.read(&format!("{CURVE}/pwm2_enable")), "1\n");
        assert_eq!(run("fan set"), Err("Uso: fan set <cpu|gpu|mid> <t1:p1,...,t8:p8>".into()));
        assert_eq!(run("fan set cpu"), Err("Falta especificación de 8 puntos temp:pct".into()));
        assert_eq!(run(&format!("fan set gpx {spec}")), Err("Canal inválido 'gpx' (usa cpu, gpu o mid)".into()));
        assert!(run("fan set cpu 1:2").unwrap_err().contains("8 puntos"));
        assert_eq!(run("fan"), Err(USO_FAN.into()));
        let _bare = FakeRoot::new();
        assert!(run("fan auto").is_err());
        assert!(run(&format!("fan set cpu {spec}")).is_err());
    }

    #[test]
    fn aura_commands_parse_before_touching_hid() {
        let _r = FakeRoot::new();
        let nf = |c: &str| {
            let e = run(c).unwrap_err();
            assert!(e.contains("no encontrada"), "{c}: {e}");
        };
        nf("aura brightness 2");
        nf("aura lamparray ff0000");
        nf("aura lamparray ff0000 10");
        nf("aura leds 0:ff0000,4:00ff00,");
        nf("aura color 00ff00 wave high lightbar");
        assert_eq!(run("aura autonomous on"), Ok("LampArray AutonomousMode = true".into()));
        assert_eq!(run("aura autonomous 0"), Ok("LampArray AutonomousMode = false".into()));
        assert_eq!(run("aura autonomous"), Err("Uso: aura autonomous <on|off>".into()));
        assert_eq!(run("aura autonomous quizas"), Err("Uso: aura autonomous <on|off>".into()));
        assert_eq!(run("aura brightness"), Err("Uso: aura brightness <0..3>".into()));
        assert_eq!(run("aura brightness alto"), Err("Nivel de brillo inválido (0..3)".into()));
        assert_eq!(run("aura lamparray"), Err("Uso: aura lamparray <RRGGBB> [intensidad 0..255]".into()));
        assert!(run("aura lamparray zz").unwrap_err().starts_with("Color inválido"));
        assert!(run("aura leds").unwrap_err().starts_with("Uso: aura leds"));
        assert_eq!(run("aura leds 0-ff0000"), Err("Formato inválido '0-ff0000', esperado id:RRGGBB".into()));
        assert_eq!(run("aura leds x:ff0000"), Err("ID de LED inválido 'x'".into()));
        assert!(run("aura leds 0:fff").unwrap_err().starts_with("Color inválido"));
        assert_eq!(run("aura leds ,"), Err("Sin LEDs para actualizar".into()));
        assert!(run("aura color").unwrap_err().starts_with("Uso: aura color <RRGGBB>"));
        assert!(run("aura color 12").unwrap_err().starts_with("Color inválido"));
        assert_eq!(run("aura"), Err(USO_AURA.into()));
        assert_eq!(run("aura rgb"), Err(USO_AURA.into()));
        assert_eq!(run("reboot now"), Err("Comando desconocido: 'reboot'".into()));
    }

    #[test]
    fn aura_commands_reach_the_device() {
        let r = FakeRoot::new();
        hid(&r, "0003:0B05:19B6.0001", AURA_DESC, Some("hidraw3"));
        hid(&r, "0003:0B05:19B6.0002", LAMP_DESC, Some("hidraw4"));
        // Nodos de archivo regular: el ioctl falla y el error del kernel llega al cliente.
        for c in ["aura brightness 1", "aura lamparray ff0000", "aura leds 0:ff0000", "aura color ff0000", "aura autonomous on"] {
            let e = run(c).unwrap_err();
            assert!(!e.contains("no encontrada") && !e.starts_with("Uso"), "{c}: {e}");
        }
    }
}
