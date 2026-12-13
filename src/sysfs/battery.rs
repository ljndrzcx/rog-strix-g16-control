use std::fs;
use std::io;
use std::path::PathBuf;

use super::{read_trimmed, sys_path, write_value};

const PSU_ROOT: &str = "/sys/class/power_supply";

/// Primer `power_supply` del tipo pedido; `Battery` excluye las de periféricos (`scope=Device`,
/// p. ej. un ratón inalámbrico). Si ninguno declara tipo, usa el nombre clásico (`BAT0`/`ADP0`).
fn find_supply(kind: &str, fallback: &str) -> PathBuf {
    let mut dirs: Vec<PathBuf> = fs::read_dir(sys_path(PSU_ROOT))
        .map(|it| it.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    dirs.sort();
    dirs.into_iter()
        .find(|d| {
            read_trimmed(d.join("type")).is_ok_and(|t| t == kind)
                && read_trimmed(d.join("scope")).map_or(true, |s| s != "Device")
        })
        .unwrap_or_else(|| sys_path(PSU_ROOT).join(fallback))
}

fn battery_dir() -> PathBuf {
    find_supply("Battery", "BAT0")
}

fn ac_online_path() -> PathBuf {
    find_supply("Mains", "ADP0").join("online")
}

/// Ruta del límite de carga, si el firmware lo expone.
pub fn charge_limit_path() -> Option<PathBuf> {
    Some(battery_dir().join("charge_control_end_threshold")).filter(|p| p.exists())
}

#[derive(Debug, Clone)]
pub struct BatteryStatus {
    pub capacity: Option<u8>,
    pub status: String,
    pub charge_limit: Option<u8>,
    pub ac_online: Option<bool>,
}

pub fn read_status() -> BatteryStatus {
    let bat = battery_dir();
    BatteryStatus {
        capacity: read_trimmed(bat.join("capacity")).ok().and_then(|s| s.parse().ok()),
        status: read_trimmed(bat.join("status")).unwrap_or_else(|_| "unknown".into()),
        charge_limit: read_trimmed(bat.join("charge_control_end_threshold"))
            .ok()
            .and_then(|s| s.parse().ok()),
        ac_online: is_ac_online(),
    }
}

pub fn is_ac_online() -> Option<bool> {
    read_trimmed(ac_online_path()).ok().map(|s| s == "1")
}

pub fn set_charge_limit(limit: u8) -> io::Result<()> {
    if !(40..=100).contains(&limit) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Límite de carga {}% fuera de rango seguro (40..=100)", limit),
        ));
    }
    write_value(battery_dir().join("charge_control_end_threshold"), &limit.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sysfs::fake::FakeRoot;

    const BAT_THRESHOLD_PATH: &str = "/sys/class/power_supply/BAT0/charge_control_end_threshold";
    const BAT_CAPACITY_PATH: &str = "/sys/class/power_supply/BAT0/capacity";
    const BAT_STATUS_PATH: &str = "/sys/class/power_supply/BAT0/status";
    const AC_ONLINE_PATH: &str = "/sys/class/power_supply/ADP0/online";

    #[test]
    fn finds_supplies_by_type_and_skips_peripherals() {
        let r = FakeRoot::new();
        assert_eq!(charge_limit_path(), None);
        r.write("/sys/class/power_supply/AC0/type", "Mains\n")
            .write("/sys/class/power_supply/AC0/online", "1\n")
            .write("/sys/class/power_supply/BAT1/type", "Battery\n")
            .write("/sys/class/power_supply/BAT1/capacity", "33\n")
            .write("/sys/class/power_supply/BAT1/charge_control_end_threshold", "60\n")
            .write("/sys/class/power_supply/hidpp_battery_0/type", "Battery\n")
            .write("/sys/class/power_supply/hidpp_battery_0/scope", "Device\n")
            .write("/sys/class/power_supply/hidpp_battery_0/capacity", "90\n")
            .write("/sys/class/power_supply/ucsi-source-psy-USBC000:001/type", "USB\n");
        let s = read_status();
        assert_eq!((s.capacity, s.charge_limit, s.ac_online), (Some(33), Some(60), Some(true)));
        assert!(charge_limit_path().unwrap().ends_with("BAT1/charge_control_end_threshold"));
        set_charge_limit(70).unwrap();
        assert_eq!(r.read("/sys/class/power_supply/BAT1/charge_control_end_threshold"), "70\n");
    }

    #[test]
    fn read_status_parses_every_field() {
        let r = FakeRoot::new();
        r.write(BAT_CAPACITY_PATH, "57\n")
            .write(BAT_STATUS_PATH, "Charging\n")
            .write(BAT_THRESHOLD_PATH, "80\n")
            .write(AC_ONLINE_PATH, "1\n");
        let s = read_status();
        assert_eq!(s.capacity, Some(57));
        assert_eq!(s.status, "Charging");
        assert_eq!(s.charge_limit, Some(80));
        assert_eq!(s.ac_online, Some(true));
        assert_eq!(is_ac_online(), Some(true));
        r.write(AC_ONLINE_PATH, "0\n");
        assert_eq!(read_status().ac_online, Some(false));
        assert_eq!(is_ac_online(), Some(false));
    }

    #[test]
    fn read_status_missing_files() {
        let _r = FakeRoot::new();
        let s = read_status();
        assert_eq!((s.capacity, s.charge_limit, s.ac_online), (None, None, None));
        assert_eq!(s.status, "unknown");
        assert_eq!(is_ac_online(), None);
    }

    #[test]
    fn charge_limit_bounds() {
        let r = FakeRoot::new();
        r.write(BAT_THRESHOLD_PATH, "80\n");
        for bad in [0, 39, 101, 255] {
            let e = set_charge_limit(bad).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
            assert!(e.to_string().contains(&format!("{bad}%")));
        }
        assert_eq!(r.read(BAT_THRESHOLD_PATH), "80\n");
        set_charge_limit(40).unwrap();
        assert_eq!(r.read(BAT_THRESHOLD_PATH), "40\n");
        set_charge_limit(100).unwrap();
        assert_eq!(r.read(BAT_THRESHOLD_PATH), "100\n");
    }
}
