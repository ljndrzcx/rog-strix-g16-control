use std::io;
use std::path::{Path, PathBuf};

use super::{read_trimmed, sys_path, write_value};

const ARMOURY_ROOT: &str = "/sys/class/firmware-attributes/asus-armoury/attributes";

/// Atributo entero/enumerado expuesto por `asus-armoury` en sysfs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArmouryAttr {
    pub name: String,
    pub current: i32,
    pub min: Option<i32>,
    pub max: Option<i32>,
    pub possible: Option<Vec<i32>>,
    /// `current_value` sin bit de escritura (p. ej. `nv_base_tgp`, 0444): el firmware solo informa.
    pub read_only: bool,
}

/// Carpeta del atributo bajo `ARMOURY_ROOT`. Valida el nombre: así ningún llamador puede salir de la raíz.
pub fn attr_dir(name: &str) -> io::Result<PathBuf> {
    check_name(name)?;
    Ok(sys_path(ARMOURY_ROOT).join(name))
}

/// El nombre llega del socket: sin este filtro `../..` escapa de ARMOURY_ROOT y root escribe fuera.
fn check_name(name: &str) -> io::Result<()> {
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("Atributo inválido '{name}'")));
    }
    Ok(())
}

pub fn read_attr(name: &str) -> io::Result<ArmouryAttr> {
    read_attr_from(&sys_path(ARMOURY_ROOT), name)
}

pub fn read_attr_from(root: &Path, name: &str) -> io::Result<ArmouryAttr> {
    check_name(name)?;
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
    let read_only = {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(dir.join("current_value")).is_ok_and(|m| m.permissions().mode() & 0o222 == 0)
    };

    Ok(ArmouryAttr {
        name: name.to_string(),
        current,
        min,
        max,
        possible,
        read_only,
    })
}

/// Valida contra los límites reales del kernel antes de escribir al EC.
pub fn validate_attr_value(attr: &ArmouryAttr, value: i32) -> Result<(), String> {
    if attr.read_only {
        return Err(format!("{}: es de solo lectura", attr.name));
    }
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
    write_value(attr_dir(name)?.join("current_value"), &value.to_string())
}

pub fn pending_reboot() -> bool {
    read_trimmed(sys_path(ARMOURY_ROOT).join("pending_reboot"))
        .map(|s| s == "1")
        .unwrap_or(false)
}

/// Todos los atributos enteros que este equipo expone en `asus-armoury`, por nombre.
/// Se listan del kernel en vez de asumir una lista: cada modelo trae los suyos.
pub fn read_all() -> Vec<ArmouryAttr> {
    let root = sys_path(ARMOURY_ROOT);
    let mut names: Vec<String> = std::fs::read_dir(&root)
        .map(|it| it.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    names.sort();
    names
        .iter()
        .filter(|n| *n != "pending_reboot")
        .filter_map(|n| read_attr_from(&root, n).ok())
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
            read_only: false,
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
            read_only: false,
        };
        assert!(validate_attr_value(&mux, 1).is_ok());
        assert!(validate_attr_value(&mux, 2).is_err());

        let base = ArmouryAttr { name: "nv_base_tgp".into(), read_only: true, ..mux };
        assert_eq!(validate_attr_value(&base, 0), Err("nv_base_tgp: es de solo lectura".into()));
    }
}

#[cfg(test)]
mod fs_tests {
    use super::*;
    use crate::sysfs::fake::FakeRoot;

    fn attr(r: &FakeRoot, name: &str, files: &[(&str, &str)]) {
        for (f, v) in files {
            r.write(&format!("{ARMOURY_ROOT}/{name}/{f}"), v);
        }
    }

    #[test]
    fn read_attr_parses_bounds_and_possible_values() {
        let r = FakeRoot::new();
        attr(&r, "nv_tgp", &[("current_value", "100\n"), ("min_value", "65\n"), ("max_value", "115\n")]);
        attr(&r, "gpu_mux_mode", &[("current_value", "1\n"), ("possible_values", "0;1\n")]);
        attr(&r, "boot_sound", &[("current_value", "0\n"), ("possible_values", "x;\n"), ("min_value", "?")]);
        let a = read_attr("nv_tgp").unwrap();
        assert_eq!((a.name.as_str(), a.current, a.min, a.max, a.possible), ("nv_tgp", 100, Some(65), Some(115), None));
        assert_eq!(read_attr("gpu_mux_mode").unwrap().possible, Some(vec![0, 1]));
        let b = read_attr("boot_sound").unwrap();
        assert_eq!((b.min, b.possible), (None, None));
        attr(&r, "bad", &[("current_value", "x\n")]);
        assert_eq!(read_attr("bad").unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(read_attr("missing").unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(attr_dir("nv_tgp").unwrap(), r.path(&format!("{ARMOURY_ROOT}/nv_tgp")));
        for bad in ["", "..", "../x", "a/b", "nv tgp"] {
            assert_eq!(attr_dir(bad).unwrap_err().kind(), io::ErrorKind::InvalidInput, "{bad:?}");
        }
    }

    #[test]
    fn current_value_without_write_bit_is_read_only_and_never_written() {
        use std::os::unix::fs::PermissionsExt;
        let r = FakeRoot::new();
        attr(&r, "nv_base_tgp", &[("current_value", "0\n")]);
        let cv = r.path(&format!("{ARMOURY_ROOT}/nv_base_tgp/current_value"));
        std::fs::set_permissions(&cv, std::fs::Permissions::from_mode(0o444)).unwrap();
        assert!(read_attr("nv_base_tgp").unwrap().read_only);
        let e = write_attr("nv_base_tgp", 5).unwrap_err();
        assert!(e.to_string().contains("solo lectura"), "{e}");
        attr(&r, "nv_tgp", &[("current_value", "100\n")]);
        assert!(!read_attr("nv_tgp").unwrap().read_only);
    }

    #[test]
    fn validate_messages_name_the_limit() {
        let a = ArmouryAttr { name: "x".into(), current: 0, min: Some(10), max: Some(20), possible: Some(vec![10, 15, 20, 25]), read_only: false };
        assert!(validate_attr_value(&a, 10).is_ok());
        assert!(validate_attr_value(&a, 20).is_ok());
        assert!(validate_attr_value(&a, 12).unwrap_err().contains("no permitido"));
        assert!(validate_attr_value(&a, 25).unwrap_err().contains("mayor que el máximo permitido (20)"));
        let lo = ArmouryAttr { possible: None, ..a.clone() };
        assert!(validate_attr_value(&lo, 9).unwrap_err().contains("menor que el mínimo permitido (10)"));
        let open = ArmouryAttr { min: None, max: None, possible: None, ..a };
        assert!(validate_attr_value(&open, i32::MIN).is_ok());
    }

    #[test]
    fn write_attr_validates_before_writing() {
        let r = FakeRoot::new();
        attr(&r, "nv_tgp", &[("current_value", "100\n"), ("min_value", "65\n"), ("max_value", "115\n")]);
        write_attr("nv_tgp", 90).unwrap();
        assert_eq!(r.read(&format!("{ARMOURY_ROOT}/nv_tgp/current_value")), "90\n");
        let e = write_attr("nv_tgp", 200).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(r.read(&format!("{ARMOURY_ROOT}/nv_tgp/current_value")), "90\n");
        assert!(write_attr("../nv_tgp", 90).is_err());
    }

    #[test]
    fn pending_reboot_and_listed_attrs() {
        let r = FakeRoot::new();
        assert!(!pending_reboot());
        r.write(&format!("{ARMOURY_ROOT}/pending_reboot"), "0\n");
        assert!(!pending_reboot());
        r.write(&format!("{ARMOURY_ROOT}/pending_reboot"), "1\n");
        assert!(pending_reboot());
        attr(&r, "nv_tgp", &[("current_value", "100\n")]);
        attr(&r, "ppt_pl1_spl", &[("current_value", "80\n")]);
        attr(&r, "bad..name", &[("current_value", "1\n")]);
        attr(&r, "texto", &[("current_value", "abc\n")]);
        let names: Vec<_> = read_all().into_iter().map(|a| a.name).collect();
        assert_eq!(names, ["nv_tgp", "ppt_pl1_spl"]);
    }
}
