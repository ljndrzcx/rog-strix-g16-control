pub mod client;
pub mod command;

pub use command::{Command, MuxMode, PersistSlot};

use crate::hid::raw::discover_asus_hid;
use crate::sysfs::{armoury, battery, fans, profile, BoardInfo};

pub const DEFAULT_SOCKET: &str = "/run/rogd.sock";
/// Ruta anterior al renombrado a `rogd`: el daemon deja aquí un symlink y los clientes la prueban
/// si no hay socket nuevo (daemon viejo aún corriendo). Retirar en la versión siguiente.
pub const LEGACY_SOCKET: &str = "/run/rog-g614d.sock";

/// Genera un resumen legible del estado real del hardware.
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
        s.push_str(&format!("CPU Temp: {:.1}°C\n", temp));
    }

    let rpms = fans::read_fan_rpms();
    if !rpms.is_empty() {
        let joined: Vec<String> = rpms.iter().map(|f| format!("{}={} RPM", f.label, f.rpm)).collect();
        s.push_str(&format!("Ventiladores: {}\n", joined.join(" | ")));
    }

    s.push_str("\n--- ASUS Armoury (sysfs) ---\n");
    for attr in armoury::read_all() {
        let bounds = match (attr.min, attr.max, &attr.possible) {
            (Some(lo), Some(hi), _) => format!("[{}..{}]", lo, hi),
            (_, _, Some(p)) => format!("{:?}", p),
            _ => String::new(),
        };
        let bounds = if attr.read_only { "(solo lectura)".to_string() } else { bounds };
        s.push_str(&format!("  {:24} = {:<4} {}\n", attr.name, attr.current, bounds));
    }
    if armoury::pending_reboot() {
        s.push_str("  [!] Hay un cambio pendiente de reinicio (pending_reboot=1)\n");
    }

    s.push_str("\n--- HID ASUS N-KEY (Teclado / Aura / LampArray) ---\n");
    let hids = discover_asus_hid();
    if hids.is_empty() {
        s.push_str("  No se detectó ningún dispositivo HID N-KEY de ASUS\n");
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::hid::raw::tests::{hid, AURA_DESC};
    use crate::sysfs::fake::FakeRoot;

    pub(crate) const ARM: &str = "/sys/class/firmware-attributes/asus-armoury/attributes";
    pub(crate) const PROFILE: &str = "/sys/firmware/acpi/platform_profile";
    pub(crate) const CURVE: &str = "/sys/class/hwmon/hwmon5";

    /// `parse` + `execute`, como el modo directo de `rogctl`.
    pub(crate) fn run(cmd: &str) -> Result<String, String> {
        Command::parse(cmd)?.execute()
    }

    pub(crate) fn laptop() -> FakeRoot {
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
        has("CPU Temp: 45.5°C\n");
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
        assert!(s.contains("No se detectó ningún dispositivo HID N-KEY de ASUS\n"));
        assert!(s.contains("AUSENTE (control directo vía hidraw 0x5a)"));
        std::fs::remove_file(r.path("/sys/class/power_supply/ADP0/online")).unwrap();
        assert!(format_status().contains("| AC: ?\n"));
        assert_eq!(run("status"), Ok(format_status()));
    }
}
