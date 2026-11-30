use std::io;

use super::{read_trimmed, write_value};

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
        capacity: read_trimmed(BAT_CAPACITY_PATH).ok().and_then(|s| s.parse().ok()),
        status: read_trimmed(BAT_STATUS_PATH).unwrap_or_else(|_| "unknown".into()),
        charge_limit: read_trimmed(BAT_THRESHOLD_PATH)
            .ok()
            .and_then(|s| s.parse().ok()),
        ac_online: read_trimmed(AC_ONLINE_PATH).ok().map(|s| s == "1"),
    }
}

pub fn is_ac_online() -> Option<bool> {
    read_trimmed(AC_ONLINE_PATH).ok().map(|s| s == "1")
}

pub fn set_charge_limit(limit: u8) -> io::Result<()> {
    if !(40..=100).contains(&limit) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Límite de carga {}% fuera de rango seguro (40..=100)", limit),
        ));
    }
    write_value(BAT_THRESHOLD_PATH, &limit.to_string())
}
