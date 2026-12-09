use std::io;

use super::{read_trimmed, sys_path, write_value};

const BAT_THRESHOLD_PATH: &str = "/sys/class/power_supply/BAT0/charge_control_end_threshold";
const BAT_CAPACITY_PATH: &str = "/sys/class/power_supply/BAT0/capacity";
const BAT_STATUS_PATH: &str = "/sys/class/power_supply/BAT0/status";
const AC_ONLINE_PATH: &str = "/sys/class/power_supply/ADP0/online";

#[derive(Debug, Clone)]
pub struct BatteryStatus {
    pub capacity: Option<u8>,
    pub status: String,
    pub charge_limit: Option<u8>,
    pub ac_online: Option<bool>,
}

pub fn read_status() -> BatteryStatus {
    BatteryStatus {
        capacity: read_trimmed(sys_path(BAT_CAPACITY_PATH)).ok().and_then(|s| s.parse().ok()),
        status: read_trimmed(sys_path(BAT_STATUS_PATH)).unwrap_or_else(|_| "unknown".into()),
        charge_limit: read_trimmed(sys_path(BAT_THRESHOLD_PATH))
            .ok()
            .and_then(|s| s.parse().ok()),
        ac_online: read_trimmed(sys_path(AC_ONLINE_PATH)).ok().map(|s| s == "1"),
    }
}

pub fn is_ac_online() -> Option<bool> {
    read_trimmed(sys_path(AC_ONLINE_PATH)).ok().map(|s| s == "1")
}

pub fn set_charge_limit(limit: u8) -> io::Result<()> {
    if !(40..=100).contains(&limit) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Límite de carga {}% fuera de rango seguro (40..=100)", limit),
        ));
    }
    write_value(sys_path(BAT_THRESHOLD_PATH), &limit.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sysfs::fake::FakeRoot;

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
