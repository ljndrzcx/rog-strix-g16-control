pub mod client;
pub mod command;

pub use command::{Command, MuxMode, PersistSlot};

use crate::hid::raw::discover_asus_hid;
use crate::sysfs::{armoury, battery, fans, profile, BoardInfo};

pub const DEFAULT_SOCKET: &str = "/run/rogd.sock";

/// Builds a human-readable summary of the real hardware state.
pub fn format_status() -> String {
    let mut s = String::new();
    let board = BoardInfo::read();
    s.push_str(&format!(
        "Machine: {} (Board: {}, BIOS: {})\n",
        board.product_name, board.board_name, board.bios_version
    ));

    let prof = profile::read_profile()
        .map(|p| p.as_str().to_string())
        .unwrap_or_else(|_| "N/A".into());
    let choices = profile::read_choices().join(", ");
    s.push_str(&format!("Profile: {} [available: {}]\n", prof, choices));

    let bat = battery::read_status();
    s.push_str(&format!(
        "Battery: {}% ({}) | Charge limit: {}% | AC: {}\n",
        bat.capacity.map(|v| v.to_string()).unwrap_or_else(|| "?".into()),
        bat.status,
        bat.charge_limit.map(|v| v.to_string()).unwrap_or_else(|| "?".into()),
        match bat.ac_online {
            Some(true) => "plugged in",
            Some(false) => "battery",
            None => "?",
        }
    ));

    if let Some(temp) = fans::read_cpu_temp_c() {
        s.push_str(&format!("CPU Temp: {:.1}°C\n", temp));
    }

    let rpms = fans::read_fan_rpms();
    if !rpms.is_empty() {
        let joined: Vec<String> = rpms.iter().map(|f| format!("{}={} RPM", f.label, f.rpm)).collect();
        s.push_str(&format!("Fans: {}\n", joined.join(" | ")));
    }

    s.push_str("\n--- ASUS Armoury (sysfs) ---\n");
    for attr in armoury::read_all() {
        let bounds = match (attr.min, attr.max, &attr.possible) {
            (Some(lo), Some(hi), _) => format!("[{}..{}]", lo, hi),
            (_, _, Some(p)) => format!("{:?}", p),
            _ => String::new(),
        };
        let bounds = if attr.read_only { "(read-only)".to_string() } else { bounds };
        s.push_str(&format!("  {:24} = {:<4} {}\n", attr.name, attr.current, bounds));
    }
    if armoury::pending_reboot() {
        s.push_str("  [!] A change is pending a reboot (pending_reboot=1)\n");
    }

    s.push_str("\n--- HID ASUS N-KEY (Keyboard / Aura / LampArray) ---\n");
    let hids = discover_asus_hid();
    if hids.is_empty() {
        s.push_str("  No ASUS N-KEY HID device detected\n");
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
        if kbd_led_exists { "OK" } else { "MISSING (direct control via hidraw 0x5a)" }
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

    /// `parse` + `execute`, like `rogctl` direct mode.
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
        let has = |x: &str| assert!(s.contains(x), "missing {x:?} in:\n{s}");
        has("Machine: ROG Strix G16 (Board: G614PR, BIOS: G614PR.312)\n");
        has("Profile: performance [available: quiet, balanced, performance]\n");
        has("Battery: 57% (Charging) | Charge limit: 80% | AC: plugged in\n");
        has("CPU Temp: 45.5°C\n");
        has("Fans: cpu_fan=2100 RPM | gpu_fan=1900 RPM\n");
        has(&format!("  {:24} = {:<4} [30..120]\n", "ppt_pl1_spl", 80));
        has(&format!("  {:24} = {:<4} [0, 1]\n", "gpu_mux_mode", 1));
        has(&format!("  {:24} = {:<4} \n", "boot_sound", 0));
        has("[!] A change is pending a reboot");
        has(&format!("  AuraNKey: {} (0003:0B05:19B6.0001, desc={}B)\n", r.path("/dev/hidraw3").display(), AURA_DESC.len()));
        has("  sysfs asus::kbd_backlight: OK\n");
        assert!(!s.contains("No ASUS N-KEY"));
    }

    #[test]
    fn status_on_bare_machine() {
        let r = FakeRoot::new();
        r.write("/sys/class/power_supply/ADP0/online", "0\n");
        let s = format_status();
        assert!(s.contains("Machine: unknown (Board: unknown, BIOS: unknown)\n"));
        assert!(s.contains("Profile: N/A [available: ]\n"));
        assert!(s.contains("Battery: ?% (unknown) | Charge limit: ?% | AC: battery\n"));
        assert!(!s.contains("CPU Temp") && !s.contains("Fans") && !s.contains("[!]"));
        assert!(s.contains("No ASUS N-KEY HID device detected\n"));
        assert!(s.contains("MISSING (direct control via hidraw 0x5a)"));
        std::fs::remove_file(r.path("/sys/class/power_supply/ADP0/online")).unwrap();
        assert!(format_status().contains("| AC: ?\n"));
        assert_eq!(run("status"), Ok(format_status()));
    }
}
