use std::io;
use std::path::{Path, PathBuf};

use super::{read_trimmed, write_value};

const ARMOURY_ROOT: &str = "/sys/class/firmware-attributes/asus-armoury/attributes";

/// Atributo entero/enumerado expuesto por `asus-armoury` en sysfs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArmouryAttr {
    pub name: String,
    pub current: i32,
    pub min: Option<i32>,
    pub max: Option<i32>,
    pub possible: Option<Vec<i32>>,
}

pub fn attr_dir(name: &str) -> PathBuf {
    Path::new(ARMOURY_ROOT).join(name)
}

pub fn read_attr(name: &str) -> io::Result<ArmouryAttr> {
    read_attr_from(Path::new(ARMOURY_ROOT), name)
}

pub fn read_attr_from(root: &Path, name: &str) -> io::Result<ArmouryAttr> {
    // El nombre llega del socket: sin este filtro `../..` escapa de ARMOURY_ROOT y root escribe fuera.
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Atributo inválido '{name}'"),
        ));
    }
    let dir = root.join(name);
    let current = read_trimmed(dir.join("current_value"))?
        .parse::<i32>()
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let min = read_trimmed(dir.join("min_value"))
        .ok()
        .and_then(|s| s.parse::<i32>().ok());
    let max = read_trimmed(dir.join("max_value"))
        .ok()
        .and_then(|s| s.parse::<i32>().ok());
    let possible = read_trimmed(dir.join("possible_values"))
        .ok()
        .map(|s| {
            s.split(';')
                .filter_map(|v| v.trim().parse::<i32>().ok())
                .collect::<Vec<_>>()
        })
        .filter(|v| !v.is_empty());

    Ok(ArmouryAttr {
        name: name.to_string(),
        current,
        min,
        max,
        possible,
    })
}

/// Valida contra los límites reales del kernel antes de escribir al EC.
pub fn validate_attr_value(attr: &ArmouryAttr, value: i32) -> Result<(), String> {
    if let Some(ref allowed) = attr.possible {
        if !allowed.contains(&value) {
            return Err(format!(
                "{}: valor {} no permitido (válidos: {:?})",
                attr.name, value, allowed
            ));
        }
    }
    if let Some(min) = attr.min {
        if value < min {
            return Err(format!(
                "{}: valor {} menor que el mínimo permitido ({})",
                attr.name, value, min
            ));
        }
    }
    if let Some(max) = attr.max {
        if value > max {
            return Err(format!(
                "{}: valor {} mayor que el máximo permitido ({})",
                attr.name, value, max
            ));
        }
    }
    Ok(())
}

pub fn write_attr(name: &str, value: i32) -> io::Result<()> {
    let attr = read_attr(name)?;
    validate_attr_value(&attr, value)
        .map_err(|msg| io::Error::new(io::ErrorKind::InvalidInput, msg))?;
    write_value(attr_dir(name).join("current_value"), &value.to_string())
}

pub fn pending_reboot() -> bool {
    read_trimmed(Path::new(ARMOURY_ROOT).join("pending_reboot"))
        .map(|s| s == "1")
        .unwrap_or(false)
}

/// Lista estándar de atributos de interés en el G614PR.
pub const KNOWN_ATTRS: &[&str] = &[
    "ppt_pl1_spl",
    "ppt_pl2_sppt",
    "ppt_pl3_fppt",
    "nv_tgp",
    "nv_dynamic_boost",
    "nv_temp_target",
    "gpu_mux_mode",
    "dgpu_disable",
    "panel_overdrive",
    "boot_sound",
    "screen_auto_brightness",
    "charge_mode",
];

pub fn read_all_known() -> Vec<ArmouryAttr> {
    KNOWN_ATTRS
        .iter()
        .filter_map(|name| read_attr(name).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn rejects_attr_names_that_escape_root() {
        let root = std::env::temp_dir().join(format!("rog_arm_{}", std::process::id()));
        fs::create_dir_all(root.join("nv_tgp")).unwrap();
        fs::write(root.join("nv_tgp/current_value"), "100\n").unwrap();
        fs::write(root.join("current_value"), "7\n").unwrap();
        let sub = root.join("nv_tgp");
        for bad in ["..", "../nv_tgp", "nv_tgp/..", "", "a b"] {
            let e = read_attr_from(&sub, bad).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::InvalidInput, "{bad}");
        }
        assert_eq!(read_attr_from(&root, "nv_tgp").unwrap().current, 100);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn validates_range_and_possible_values() {
        let pl1 = ArmouryAttr {
            name: "ppt_pl1_spl".into(),
            current: 120,
            min: Some(30),
            max: Some(120),
            possible: None,
        };
        assert!(validate_attr_value(&pl1, 80).is_ok());
        assert!(validate_attr_value(&pl1, 25).is_err());
        assert!(validate_attr_value(&pl1, 130).is_err());

        let mux = ArmouryAttr {
            name: "gpu_mux_mode".into(),
            current: 0,
            min: None,
            max: None,
            possible: Some(vec![0, 1]),
        };
        assert!(validate_attr_value(&mux, 1).is_ok());
        assert!(validate_attr_value(&mux, 2).is_err());
    }
}
