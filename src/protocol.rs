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
    let kbd_led_exists = crate::sysfs::sys_path("/sys/class/leds/asus::kbd_backlight").exists();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid::raw::tests::{hid, AURA_DESC, LAMP_DESC};
    use crate::sysfs::fake::FakeRoot;

    const ARM: &str = "/sys/class/firmware-attributes/asus-armoury/attributes";
    const PROFILE: &str = "/sys/firmware/acpi/platform_profile";
    const CURVE: &str = "/sys/class/hwmon/hwmon5";

    fn run(cmd: &str) -> Result<String, String> {
        let t: Vec<String> = cmd.split_whitespace().map(String::from).collect();
        execute_command(&t)
    }

    fn laptop() -> FakeRoot {
        let r = FakeRoot::new();
        r.write("/sys/class/dmi/id/product_name", "ROG Strix G16\n")
            .write("/sys/class/dmi/id/board_name", "G614PR\n")
            .write("/sys/class/dmi/id/bios_version", "G614PR.312\n")
            .write(PROFILE, "performance\n")
            .write("/sys/firmware/acpi/platform_profile_choices", "quiet balanced performance\n")
            .write("/sys/class/power_supply/BAT0/capacity", "57\n")
            .write("/sys/class/power_supply/BAT0/status", "Charging\n")
            .write("/sys/class/power_supply/BAT0/charge_control_end_threshold", "80\n")
            .write("/sys/class/power_supply/ADP0/online", "1\n")
            .write(&format!("{ARM}/ppt_pl1_spl/current_value"), "80\n")
            .write(&format!("{ARM}/ppt_pl1_spl/min_value"), "30\n")
            .write(&format!("{ARM}/ppt_pl1_spl/max_value"), "120\n")
            .write(&format!("{ARM}/gpu_mux_mode/current_value"), "1\n")
            .write(&format!("{ARM}/gpu_mux_mode/possible_values"), "0;1\n")
            .write(&format!("{ARM}/boot_sound/current_value"), "0\n")
            .write(&format!("{CURVE}/name"), "asus_custom_fan_curve\n");
        for ch in 1..=3 {
            r.write(&format!("{CURVE}/pwm{ch}_enable"), "2\n");
        }
        r
    }

    #[test]
    fn status_reports_every_section() {
        let r = laptop();
        r.write("/sys/class/hwmon/hwmon0/name", "k10temp\n")
            .write("/sys/class/hwmon/hwmon0/temp1_input", "45500\n")
            .write("/sys/class/hwmon/hwmon1/name", "asus\n")
            .write("/sys/class/hwmon/hwmon1/fan1_input", "2100\n")
            .write("/sys/class/hwmon/hwmon1/fan1_label", "cpu_fan\n")
            .write("/sys/class/hwmon/hwmon1/fan2_input", "1900\n")
            .write("/sys/class/hwmon/hwmon1/fan2_label", "gpu_fan\n")
            .write(&format!("{ARM}/pending_reboot"), "1\n")
            .write("/sys/class/leds/asus::kbd_backlight/brightness", "1\n");
        hid(&r, "0003:0B05:19B6.0001", AURA_DESC, Some("hidraw3"));
        let s = format_status();
        let has = |x: &str| assert!(s.contains(x), "falta {x:?} en:\n{s}");
        has("Equipo: ROG Strix G16 (Board: G614PR, BIOS: G614PR.312)\n");
        has("Perfil: performance [disponibles: quiet, balanced, performance]\n");
        has("Batería: 57% (Charging) | Límite carga: 80% | AC: conectado\n");
        has("CPU Temp (k10temp): 45.5°C\n");
        has("Ventiladores: cpu_fan=2100 RPM | gpu_fan=1900 RPM\n");
        has(&format!("  {:24} = {:<4} [30..120]\n", "ppt_pl1_spl", 80));
        has(&format!("  {:24} = {:<4} [0, 1]\n", "gpu_mux_mode", 1));
        has(&format!("  {:24} = {:<4} \n", "boot_sound", 0));
        has("[!] Hay un cambio pendiente de reinicio");
        has(&format!("  AuraNKey: {} (0003:0B05:19B6.0001, desc={}B)\n", r.path("/dev/hidraw3").display(), AURA_DESC.len()));
        has("  sysfs asus::kbd_backlight: OK\n");
        assert!(!s.contains("No se detectó"));
    }

    #[test]
    fn status_on_bare_machine() {
        let r = FakeRoot::new();
        r.write("/sys/class/power_supply/ADP0/online", "0\n");
        let s = format_status();
        assert!(s.contains("Equipo: unknown (Board: unknown, BIOS: unknown)\n"));
        assert!(s.contains("Perfil: N/A [disponibles: ]\n"));
        assert!(s.contains("Batería: ?% (unknown) | Límite carga: ?% | AC: batería\n"));
        assert!(!s.contains("CPU Temp") && !s.contains("Ventiladores") && !s.contains("[!]"));
        assert!(s.contains("No se detectó ningún dispositivo HID 0b05:19b6\n"));
        assert!(s.contains("AUSENTE (control directo vía hidraw 0x5a)"));
        std::fs::remove_file(r.path("/sys/class/power_supply/ADP0/online")).unwrap();
        assert!(format_status().contains("| AC: ?\n"));
        assert_eq!(run("status"), Ok(format_status()));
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
        assert_eq!(run("profile set max"), Err("Perfil inválido 'max'".into()));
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
        assert!(run("power set").unwrap_err().starts_with("Uso: power set <ppt_pl1_spl"));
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
        assert_eq!(run("fan auto"), Ok("Curvas de los 3 ventiladores restauradas a automático (EC)".into()));
        assert_eq!(r.read(&format!("{CURVE}/pwm1_enable")), "2\n");
        let spec = "30:0,45:0,55:10,65:25,75:45,82:65,88:85,93:100";
        assert_eq!(run(&format!("fan set gpu {spec}")), Ok("Curva aplicada a ventilador gpu".into()));
        assert_eq!(r.read(&format!("{CURVE}/pwm2_auto_point8_temp")), "93\n");
        assert_eq!(r.read(&format!("{CURVE}/pwm2_enable")), "1\n");
        assert_eq!(run("fan set"), Err("Uso: fan set <cpu|gpu|mid> <t1:p1,...,t8:p8>".into()));
        assert_eq!(run("fan set cpu"), Err("Falta especificación de 8 puntos temp:pct".into()));
        assert_eq!(run(&format!("fan set gpx {spec}")), Err("Canal inválido 'gpx' (usa cpu, gpu o mid)".into()));
        assert!(run("fan set cpu 1:2").unwrap_err().contains("8 puntos"));
        assert_eq!(run("fan"), Err("Uso: fan auto | fan set <cpu|gpu|mid> <t1:p1,...,t8:p8>".into()));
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
        nf("aura leds 0:ff0000, 4:00ff00,");
        nf("aura color 00ff00 wave high lightbar");
        nf("aura color 00ff00 xx yy zz");
        assert_eq!(run("aura autonomous on"), Ok("LampArray AutonomousMode = true".into()));
        assert_eq!(run("aura autonomous 0"), Ok("LampArray AutonomousMode = false".into()));
        for on in ["1", "true", "off", "false"] {
            assert!(run(&format!("aura autonomous {on}")).is_ok());
        }
        assert_eq!(run("aura autonomous"), Err("Uso: aura autonomous <on|off>".into()));
        assert_eq!(run("aura brightness"), Err("Uso: aura brightness <0..3>".into()));
        assert_eq!(run("aura brightness alto"), Err("Nivel de brillo inválido (0..3)".into()));
        assert_eq!(run("aura lamparray"), Err("Uso: aura lamparray <RRGGBB> [intensidad 0..255]".into()));
        assert!(run("aura lamparray zz").unwrap_err().starts_with("Color inválido"));
        assert!(run("aura leds").unwrap_err().starts_with("Uso: aura leds"));
        assert_eq!(run("aura leds 0-ff0000"), Err("Formato inválido '0-ff0000', esperado id:RRGGBB".into()));
        assert_eq!(run("aura leds x:ff0000"), Err("ID de LED inválido 'x'".into()));
        assert!(run("aura leds 0:fff").unwrap_err().starts_with("Color inválido"));
        assert!(run("aura leds ,").unwrap_err().contains("Sin LEDs"));
        assert!(run("aura color").unwrap_err().starts_with("Uso: aura color <RRGGBB>"));
        assert!(run("aura color 12").unwrap_err().starts_with("Color inválido"));
        assert!(run("aura").unwrap_err().starts_with("Uso: aura brightness <0..3> | aura color"));
        assert_eq!(run("reboot now"), Err("Comando desconocido: 'reboot'".into()));
        assert_eq!(execute_command(&[]), Err("Comando vacío".into()));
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
