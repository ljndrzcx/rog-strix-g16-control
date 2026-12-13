//! `rogctl probe --dump <dir>`: copia a `<dir>` un árbol con las mismas rutas que el sistema, de modo que
//! `<dir>` sirva como `--sys-root`. Lista blanca estricta: solo lo que leen nuestros módulos y nada identificable.

use std::fs;
use std::io::Read;
use std::path::Path;

use crate::hid::raw::is_nkey;
use crate::sysfs::{read_trimmed, sys_path};

/// Tope por archivo: un volcado debe ser texto pequeño, nunca un binario ni un blob de firmware.
const MAX_FILE: u64 = 64 * 1024;

const DMI: &[&str] = &["board_name", "board_vendor", "product_name", "product_family", "sys_vendor", "bios_version"];
const ARMOURY_FILES: &[&str] =
    &["current_value", "default_value", "min_value", "max_value", "possible_values", "scalar_increment", "type", "display_name"];
const PSU_FILES: &[&str] = &[
    "type", "scope", "online", "status", "capacity", "charge_control_end_threshold", "power_now", "energy_now", "current_now",
    "voltage_now", "charge_now",
];
const HWMON_NAMES: &[&str] = &["k10temp", "coretemp", "amdgpu", "asus", "asus_custom_fan_curve"];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct DumpReport {
    pub copied: usize,
    /// Existían pero no se pudieron leer, o eran demasiado grandes/no texto.
    pub skipped: usize,
}

/// Nombres que nunca se copian, ni como archivo ni como directorio.
fn forbidden(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("serial") || n.contains("uuid") || n.contains("uniq") || n.contains("phys") || n == "manufacturer" || n == "model_name"
}

fn safe_name(name: &str) -> bool {
    !name.is_empty() && !forbidden(name) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
}

struct Dumper<'a> {
    dest: &'a Path,
    rep: DumpReport,
}

impl Dumper<'_> {
    /// Subdirectorios/archivos con nombre seguro de `abs` (ordenados para un volcado reproducible).
    fn list(&self, abs: &str) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(sys_path(abs))
            .map(|it| it.flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| safe_name(n)).collect())
            .unwrap_or_default();
        v.sort();
        v
    }

    /// Lee `abs` (solo archivo regular, texto ≤ 64 KiB); `filter` permite recortar líneas (uevent).
    fn copy(&mut self, abs: &str, filter: impl Fn(&str) -> bool) {
        let leaf = abs.rsplit('/').next().unwrap_or("");
        let src = sys_path(abs);
        let meta = match fs::symlink_metadata(&src) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) => return self.rep.skipped += 1,
        };
        if forbidden(leaf) || !meta.is_file() || meta.len() > MAX_FILE {
            return self.rep.skipped += 1;
        }
        let mut raw = Vec::new();
        let read = fs::File::open(&src).and_then(|f| f.take(MAX_FILE + 1).read_to_end(&mut raw));
        let text = match (read, String::from_utf8(raw)) {
            (Ok(_), Ok(t)) if t.len() as u64 <= MAX_FILE => t,
            _ => return self.rep.skipped += 1,
        };
        let kept: String = text.lines().filter(|l| filter(l)).map(|l| format!("{l}\n")).collect();
        let out = self.dest.join(abs.trim_start_matches('/'));
        let ok = out.parent().is_some_and(|p| fs::create_dir_all(p).is_ok()) && fs::write(out, kept).is_ok();
        if ok {
            self.rep.copied += 1;
        } else {
            self.rep.skipped += 1;
        }
    }

    fn copy_all(&mut self, dir: &str, files: &[&str]) {
        for f in files {
            self.copy(&format!("{dir}/{f}"), |_| true);
        }
    }
}

/// Copia el árbol de diagnóstico a `dest` (se crea; error si existe y no está vacío).
pub fn dump(dest: &Path) -> Result<DumpReport, String> {
    if dest.is_dir() && fs::read_dir(dest).map_err(|e| format!("{}: {e}", dest.display()))?.next().is_some() {
        return Err(format!("{} ya existe y no está vacío", dest.display()));
    }
    fs::create_dir_all(dest).map_err(|e| format!("no se pudo crear {}: {e}", dest.display()))?;
    let mut d = Dumper { dest, rep: DumpReport::default() };

    d.copy_all("/sys/class/dmi/id", DMI);
    d.copy_all("/sys/firmware/acpi", &["platform_profile", "platform_profile_choices"]);
    d.copy("/proc/sys/kernel/osrelease", |_| true);

    let armoury = "/sys/class/firmware-attributes/asus-armoury/attributes";
    for attr in d.list(armoury) {
        d.copy_all(&format!("{armoury}/{attr}"), ARMOURY_FILES);
    }

    for hw in d.list("/sys/class/hwmon") {
        let dir = format!("/sys/class/hwmon/{hw}");
        let Ok(name) = read_trimmed(sys_path(&dir).join("name")) else { continue };
        if !HWMON_NAMES.contains(&name.as_str()) {
            continue;
        }
        d.copy(&format!("{dir}/name"), |_| true);
        for f in d.list(&dir) {
            let sensor = (f.starts_with("fan") && (f.ends_with("_input") || f.ends_with("_label"))) || (f.starts_with("temp") && f.ends_with("_input"));
            if sensor || (name == "asus_custom_fan_curve" && f.starts_with("pwm")) {
                d.copy(&format!("{dir}/{f}"), |_| true);
            }
        }
    }

    // Solo baterías y cargadores del equipo: los periféricos (`scope=Device`) llevan MAC/serial en el nombre.
    for ps in d.list("/sys/class/power_supply") {
        let dir = format!("/sys/class/power_supply/{ps}");
        let kind = read_trimmed(sys_path(&dir).join("type")).unwrap_or_default();
        let device = read_trimmed(sys_path(&dir).join("scope")).is_ok_and(|s| s == "Device");
        if matches!(kind.as_str(), "Battery" | "Mains") && !device {
            d.copy_all(&dir, PSU_FILES);
        }
    }

    // N-KEY: solo `HID_ID`/`HID_NAME` del uevent (`HID_UNIQ`/`HID_PHYS` identifican la máquina).
    for id in d.list("/sys/bus/hid/devices") {
        let mut ids = id.split(['.', ':']).skip(1);
        if matches!((ids.next(), ids.next()), (Some(v), Some(p)) if is_nkey(v, p)) {
            d.copy(&format!("/sys/bus/hid/devices/{id}/uevent"), |l| l.starts_with("HID_ID=") || l.starts_with("HID_NAME="));
        }
    }

    for ev in d.list("/sys/class/input").into_iter().filter(|n| n.starts_with("event")) {
        let dev = format!("/sys/class/input/{ev}/device");
        let rd = |f: &str| read_trimmed(sys_path(&format!("{dev}/{f}"))).unwrap_or_default().to_ascii_lowercase();
        if is_nkey(&rd("id/vendor"), &rd("id/product")) || rd("name").contains("asus wmi hotkeys") {
            d.copy_all(&dev, &["name", "id/vendor", "id/product", "capabilities/led"]);
        }
    }

    let readme = format!(
        "Volcado de diagnóstico generado con rogctl probe --dump el {}.\nUsable como raíz simulada: rogctl --sys-root <este directorio> ...\nSolo contiene archivos de texto de la lista blanca de rog-g614 (sin seriales, UUID ni identificadores).\n",
        today()
    );
    fs::write(dest.join("README"), readme).map_err(|e| format!("no se pudo escribir README: {e}"))?;
    Ok(d.rep)
}

/// Fecha UTC `AAAA-MM-DD` sin dependencias (días desde 1970 → calendario civil).
fn today() -> String {
    let days = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400) as i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sysfs::fake::FakeRoot;

    fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for e in fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else {
                out.push(p);
            }
        }
    }

    #[test]
    fn dump_copies_whitelist_and_never_identifiers() {
        let r = FakeRoot::new();
        let dmi = "/sys/class/dmi/id";
        for f in ["product_serial", "board_serial", "chassis_serial", "product_uuid"] {
            r.write(&format!("{dmi}/{f}"), "SECRETO-123\n");
        }
        r.write("/sys/class/dmi/id/board_name", "G614PR\n").write("/proc/sys/kernel/osrelease", "6.19.2\n");
        r.write("/sys/class/power_supply/BAT0/type", "Battery\n")
            .write("/sys/class/power_supply/BAT0/capacity", "57\n")
            .write("/sys/class/power_supply/BAT0/serial_number", "SECRETO-123\n")
            .write("/sys/class/power_supply/BAT0/manufacturer", "SECRETO-123\n")
            .write("/sys/class/power_supply/BAT0/model_name", "SECRETO-123\n")
            .write("/sys/class/power_supply/hidpp_battery_0/type", "Battery\n")
            .write("/sys/class/power_supply/hidpp_battery_0/scope", "Device\n")
            .write("/sys/class/power_supply/hidpp_battery_0/capacity", "90\n");
        r.write("/sys/bus/hid/devices/0003:0B05:19B6.0001/uevent", "DRIVER=asus\nHID_ID=0003:00000B05:000019B6\nHID_NAME=ASUS N-KEY\nHID_PHYS=usb-0000:6a:00.3-3/input0\nHID_UNIQ=SECRETO-123\n")
            .write("/sys/bus/hid/devices/0003:046D:C539.0003/uevent", "HID_ID=0003:0000046D:0000C539\nHID_NAME=Raton\n");
        r.write("/sys/class/hwmon/hwmon4/name", "asus_custom_fan_curve\n")
            .write("/sys/class/hwmon/hwmon4/pwm1_enable", "1\n")
            .write("/sys/class/hwmon/hwmon9/name", "nvme\n")
            .write("/sys/class/hwmon/hwmon9/temp1_input", "40000\n");
        r.write("/sys/class/input/event3/device/name", "Asus Keyboard\n")
            .write("/sys/class/input/event3/device/id/vendor", "0b05\n")
            .write("/sys/class/input/event3/device/id/product", "19b6\n")
            .write("/sys/class/input/event5/device/name", "Mi Raton Bluetooth\n")
            .write("/sys/class/input/event5/device/id/vendor", "046d\n")
            .write("/sys/class/input/event5/device/id/product", "c539\n");
        r.write("/etc/group", "root:x:0:\n").write("/etc/hostname", "mi-maquina\n");

        let out = r.0.join("volcado");
        let rep = dump(&out).unwrap();
        assert!(rep.copied > 0);
        let mut files = Vec::new();
        walk(&out, &mut files);
        for f in &files {
            let rel = f.strip_prefix(&out).unwrap().to_string_lossy().to_string();
            let body = fs::read_to_string(f).unwrap();
            assert!(!body.contains("SECRETO") && !body.contains("HID_UNIQ") && !body.contains("HID_PHYS"), "{rel}");
            for bad in ["serial", "uuid", "manufacturer", "model_name", "etc/", "hidpp", "nvme", "hwmon9", "event5", "C539"] {
                assert!(!rel.contains(bad), "{rel}");
            }
        }
        let read = |p: &str| fs::read_to_string(out.join(p)).unwrap();
        assert_eq!(read("sys/class/dmi/id/board_name"), "G614PR\n");
        assert_eq!(read("proc/sys/kernel/osrelease"), "6.19.2\n");
        assert_eq!(read("sys/class/power_supply/BAT0/capacity"), "57\n");
        assert_eq!(read("sys/bus/hid/devices/0003:0B05:19B6.0001/uevent"), "HID_ID=0003:00000B05:000019B6\nHID_NAME=ASUS N-KEY\n");
        assert_eq!(read("sys/class/hwmon/hwmon4/pwm1_enable"), "1\n");
        assert_eq!(read("sys/class/input/event3/device/name"), "Asus Keyboard\n");
        assert!(read("README").contains("generado con rogctl probe --dump"));
        // Un segundo volcado sobre un directorio con contenido se rechaza.
        assert!(dump(&out).unwrap_err().contains("no está vacío"));
    }

    #[test]
    fn today_is_a_plausible_iso_date() {
        let t = today();
        assert!(t.len() == 10 && t.starts_with("20"), "{t}");
    }
}
