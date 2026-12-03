use crate::hid::aura::{
    set_aura_effect, set_kbd_brightness, set_lamparray_autonomous, set_lamparray_multi,
    set_lamparray_solid, AuraMode, AuraSpeed, AuraZone, Rgb,
};
use crate::hid::raw::discover_asus_hid;
use crate::sysfs::{armoury, battery, fans, profile, BoardInfo};

pub const DEFAULT_SOCKET: &str = "/run/rog-g614d.sock";

/// Genera un resumen legible del estado real del hardware G614PR.
pub fn format_status() -> String {
    let mut s = String::new();
    let board = BoardInfo::read();
    s.push_str(&format!(
        "Equipo: {} (Board: {}, BIOS: {})\n",
        board.product_name, board.board_name, board.bios_version
    ));

    let prof = profile::read_profile()
        .map(|p| p.as_str().to_string())
        .unwrap_or_else(|_| "N/A".into());
    let choices = profile::read_choices().join(", ");
    s.push_str(&format!("Perfil: {} [disponibles: {}]\n", prof, choices));

    let bat = battery::read_status();
    s.push_str(&format!(
        "Batería: {}% ({}) | Límite carga: {}% | AC: {}\n",
        bat.capacity.map(|v| v.to_string()).unwrap_or_else(|| "?".into()),
        bat.status,
        bat.charge_limit.map(|v| v.to_string()).unwrap_or_else(|| "?".into()),
        match bat.ac_online {
            Some(true) => "conectado",
            Some(false) => "batería",
            None => "?",
        }
    ));

    if let Some(temp) = fans::read_cpu_temp_c() {
        s.push_str(&format!("CPU Temp (k10temp): {:.1}°C\n", temp));
    }

    let rpms = fans::read_fan_rpms();
    if !rpms.is_empty() {
        let joined: Vec<String> = rpms.iter().map(|f| format!("{}={} RPM", f.label, f.rpm)).collect();
        s.push_str(&format!("Ventiladores: {}\n", joined.join(" | ")));
    }

    s.push_str("\n--- ASUS Armoury (sysfs) ---\n");
    for attr in armoury::read_all_known() {
        let bounds = match (attr.min, attr.max, &attr.possible) {
            (Some(lo), Some(hi), _) => format!("[{}..{}]", lo, hi),
            (_, _, Some(p)) => format!("{:?}", p),
            _ => String::new(),
        };
        s.push_str(&format!("  {:24} = {:<4} {}\n", attr.name, attr.current, bounds));
    }
    if armoury::pending_reboot() {
        s.push_str("  [!] Hay un cambio pendiente de reinicio (pending_reboot=1)\n");
    }

    s.push_str("\n--- HID 0b05:19b6 (Teclado / Aura / LampArray) ---\n");
    let hids = discover_asus_hid();
    if hids.is_empty() {
        s.push_str("  No se detectó ningún dispositivo HID 0b05:19b6\n");
    } else {
        for h in hids {
            s.push_str(&format!(
                "  {:?}: {} ({}, desc={}B)\n",
                h.role,
                h.hidraw_path.display(),
                h.sysfs_id,
                h.descriptor_len
            ));
        }
    }
    let kbd_led_exists = std::path::Path::new("/sys/class/leds/asus::kbd_backlight").exists();
    s.push_str(&format!(
        "  sysfs asus::kbd_backlight: {}\n",
        if kbd_led_exists { "OK" } else { "AUSENTE (control directo vía hidraw 0x5a)" }
    ));

    s
}

/// Ejecuta un comando de control (compartido entre el daemon y el modo directo de `rogctl`).
pub fn execute_command(tokens: &[String]) -> Result<String, String> {
    if tokens.is_empty() {
        return Err("Comando vacío".into());
    }
    match tokens[0].as_str() {
        "status" => Ok(format_status()),
        "profile" => match tokens.get(1).map(String::as_str) {
            Some("get") | None => profile::read_profile()
                .map(|p| p.as_str().to_string())
                .map_err(|e| e.to_string()),
            Some("next") => profile::cycle_profile()
                .map(|p| {
                    let _ = fans::enable_custom_curves();
                    format!("Perfil cambiado a: {}", p.as_str())
                })
                .map_err(|e| e.to_string()),
            Some("set") => {
                let raw = tokens.get(2).ok_or("Uso: profile set <quiet|balanced|performance>")?;
                let p = profile::PlatformProfile::from_str(raw)
                    .ok_or_else(|| format!("Perfil inválido '{raw}'"))?;
                profile::set_profile(p).map_err(|e| e.to_string())?;
                let _ = fans::enable_custom_curves();
                Ok(format!("Perfil aplicado: {}", p.as_str()))
            }
            Some(other) => Err(format!("Subcomando profile desconocido: {other}")),
        },
        "battery" => match tokens.get(1).map(String::as_str) {
            Some("limit") => {
                let val: u8 = tokens
                    .get(2)
                    .ok_or("Uso: battery limit <40..100>")?
                    .parse()
                    .map_err(|_| "Límite de batería inválido")?;
                battery::set_charge_limit(val).map_err(|e| e.to_string())?;
                Ok(format!("Límite de carga ajustado a {val}%"))
            }
            _ => Err("Uso: battery limit <40..100>".into()),
        },
        "power" => match tokens.get(1).map(String::as_str) {
            Some("set") => {
                let name = tokens
                    .get(2)
                    .ok_or("Uso: power set <ppt_pl1_spl|ppt_pl2_sppt|ppt_pl3_fppt|nv_tgp|nv_dynamic_boost|nv_temp_target|panel_overdrive|boot_sound> <valor>")?;
                let val: i32 = tokens
                    .get(3)
                    .ok_or("Falta el valor numérico")?
                    .parse()
                    .map_err(|_| "Valor entero inválido")?;
                armoury::write_attr(name, val).map_err(|e| e.to_string())?;
                Ok(format!("{name} = {val}"))
            }
            _ => Err("Uso: power set <atributo> <valor>".into()),
        },
        "mux" => match tokens.get(1).map(String::as_str) {
            Some("set") => {
                let mode = tokens.get(2).ok_or("Uso: mux set <dedicated|hybrid|0|1>")?;
                let val = match mode.to_ascii_lowercase().as_str() {
                    "0" | "dedicated" | "dgpu" => 0,
                    "1" | "hybrid" | "optimus" => 1,
                    _ => return Err("Valor MUX inválido: usa dedicated (0) o hybrid (1)".into()),
                };
                armoury::write_attr("gpu_mux_mode", val).map_err(|e| e.to_string())?;
                Ok(format!(
                    "gpu_mux_mode = {val} (requiere reinicio para surtir efecto)"
                ))
            }
            _ => {
                let attr = armoury::read_attr("gpu_mux_mode").map_err(|e| e.to_string())?;
                Ok(format!(
                    "gpu_mux_mode = {} ({})",
                    attr.current,
                    if attr.current == 0 { "dedicated/dGPU" } else { "hybrid/Optimus" }
                ))
            }
        },
        "fan" => match tokens.get(1).map(String::as_str) {
            Some("auto") => {
                fans::reset_fans_auto().map_err(|e| e.to_string())?;
                Ok("Curvas de los 3 ventiladores restauradas a automático (EC)".into())
            }
            Some("set") => {
                let ch_s = tokens.get(2).ok_or("Uso: fan set <cpu|gpu|mid> <t1:p1,...,t8:p8>")?;
                let spec = tokens.get(3).ok_or("Falta especificación de 8 puntos temp:pct")?;
                let ch = fans::FanChannel::from_str(ch_s)
                    .ok_or_else(|| format!("Canal inválido '{ch_s}' (usa cpu, gpu o mid)"))?;
                let curve = fans::parse_curve_spec(ch, spec)?;
                fans::write_fan_curve(&curve).map_err(|e| e.to_string())?;
                Ok(format!("Curva aplicada a ventilador {}", ch.label()))
            }
            _ => Err("Uso: fan auto | fan set <cpu|gpu|mid> <t1:p1,...,t8:p8>".into()),
        },
        "aura" => match tokens.get(1).map(String::as_str) {
            Some("brightness") => {
                let lvl: u8 = tokens
                    .get(2)
                    .ok_or("Uso: aura brightness <0..3>")?
                    .parse()
                    .map_err(|_| "Nivel de brillo inválido (0..3)")?;
                set_kbd_brightness(lvl).map_err(|e| e.to_string())?;
                Ok(format!("Brillo de teclado ajustado a {}/3 vía HID 0x5a", lvl.min(3)))
            }
            Some("autonomous") => {
                let on = match tokens.get(2).map(String::as_str) {
                    Some("on" | "1" | "true") => true,
                    Some("off" | "0" | "false") => false,
                    _ => return Err("Uso: aura autonomous <on|off>".into()),
                };
                set_lamparray_autonomous(on).map_err(|e| e.to_string())?;
                Ok(format!("LampArray AutonomousMode = {}", on))
            }
            Some("lamparray") => {
                let hex = tokens.get(2).ok_or("Uso: aura lamparray <RRGGBB> [intensidad 0..255]")?;
                let color = Rgb::from_hex(hex)?;
                let intensity: u8 = tokens
                    .get(3)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(255);
                let count = set_lamparray_solid(color, intensity).map_err(|e| e.to_string())?;
                Ok(format!(
                    "LampArray aplicado a {} LEDs: #{:02x}{:02x}{:02x} (intensidad {})",
                    count, color.r, color.g, color.b, intensity
                ))
            }
            Some("leds") => {
                let spec = tokens
                    .get(2)
                    .ok_or("Uso: aura leds <id:RRGGBB,id:RRGGBB,...> (ej. 0:ff0000,4:00ffcc)")?;
                let mut entries = Vec::new();
                for part in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    let (id_s, hex) = part
                        .split_once(':')
                        .ok_or_else(|| format!("Formato inválido '{part}', esperado id:RRGGBB"))?;
                    let id: u16 = id_s
                        .trim()
                        .parse()
                        .map_err(|_| format!("ID de LED inválido '{id_s}'"))?;
                    let color = Rgb::from_hex(hex)?;
                    entries.push((id, color, 255u8));
                }
                let n = set_lamparray_multi(&entries).map_err(|e| e.to_string())?;
                Ok(format!("LampArray multi-LED aplicado a {n} LEDs"))
            }
            Some("color") => {
                let hex = tokens
                    .get(2)
                    .ok_or("Uso: aura color <RRGGBB> [static|breathe|cycle|wave|pulse] [low|med|high] [all|key1..key4|lightbar]")?;
                let c1 = Rgb::from_hex(hex)?;
                let mode = tokens
                    .get(3)
                    .and_then(|s| AuraMode::from_str(s))
                    .unwrap_or(AuraMode::Static);
                let speed = tokens
                    .get(4)
                    .and_then(|s| AuraSpeed::from_str(s))
                    .unwrap_or(AuraSpeed::Med);
                let zone = tokens
                    .get(5)
                    .and_then(|s| AuraZone::from_str(s))
                    .unwrap_or(AuraZone::All);
                set_aura_effect(zone, mode, c1, Rgb { r: 0, g: 0, b: 0 }, speed)
                    .map_err(|e| e.to_string())?;
                Ok(format!(
                    "Aura aplicado: #{:02x}{:02x}{:02x} modo={:?} vel={:?} zona={:?}",
                    c1.r, c1.g, c1.b, mode, speed, zone
                ))
            }
            _ => Err("Uso: aura brightness <0..3> | aura color <RRGGBB> [modo] [vel] [zona] | aura lamparray <RRGGBB> | aura autonomous <on|off>".into()),
        },
        other => Err(format!("Comando desconocido: '{other}'")),
    }
}
