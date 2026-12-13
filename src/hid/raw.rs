use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::io::AsRawFd;
use std::path::PathBuf;

use crate::sysfs::sys_path;

const IOC_WRITE: u64 = 1;
const IOC_READ: u64 = 2;

const fn ioc(dir: u64, ty: u8, nr: u8, size: usize) -> u64 {
    (dir << 30) | ((size as u64) << 16) | ((ty as u64) << 8) | (nr as u64)
}

const fn hidiocsfeature(len: usize) -> u64 {
    ioc(IOC_WRITE | IOC_READ, b'H', 0x06, len)
}

const fn hidiocgfeature(len: usize) -> u64 {
    ioc(IOC_WRITE | IOC_READ, b'H', 0x07, len)
}

extern "C" {
    fn ioctl(fd: i32, request: u64, ...) -> i32;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AsusHidRole {
    /// Interfaz 0001: teclado + hotkeys + Aura (0x5a / 0x5d).
    AuraNKey,
    /// Interfaz 0002: Microsoft HID LampArray (Usage Page 0x59).
    LampArray,
}

#[derive(Debug, Clone)]
pub struct AsusHidDevice {
    pub sysfs_id: String,
    pub hidraw_path: PathBuf,
    pub role: AsusHidRole,
    pub descriptor_len: usize,
}

/// Vendor USB de ASUSTeK.
pub const ASUS_VENDOR: u16 = 0x0b05;

/// PIDs de teclados internos ROG/TUF (N-KEY) y lightbar, tomados de los alias de `hid_asus`.
/// Se excluyen periféricos externos (ratones, teclados Claymore) para no tocarlos ni capturarlos.
pub const NKEY_PIDS: &[u16] = &[0x1822, 0x1837, 0x1854, 0x1866, 0x1869, 0x18c6, 0x19b6, 0x1a30];

/// `true` si `vendor`/`product` (hex, sin `0x`, cualquier caja) es un N-KEY ASUS conocido.
pub fn is_nkey(vendor: &str, product: &str) -> bool {
    u16::from_str_radix(vendor, 16) == Ok(ASUS_VENDOR)
        && u16::from_str_radix(product, 16).is_ok_and(|p| NKEY_PIDS.contains(&p))
}

/// Descubre las interfaces HID de los N-KEY ASUS (`NKEY_PIDS`); el rol sale del descriptor.
pub fn discover_asus_hid() -> Vec<AsusHidDevice> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(sys_path("/sys/bus/hid/devices")) else {
        return found;
    };

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        // Nombre sysfs: `BUS:VVVV:PPPP.N`.
        let mut ids = name.split(['.', ':']).skip(1);
        if !matches!((ids.next(), ids.next()), (Some(v), Some(p)) if is_nkey(v, p)) {
            continue;
        }
        let dev_path = entry.path();
        let Ok(desc) = fs::read(dev_path.join("report_descriptor")) else {
            continue;
        };
        let role = if desc.starts_with(&[0x05, 0x59, 0x09, 0x01]) {
            AsusHidRole::LampArray
        } else if desc.windows(2).any(|w| w == [0x85, 0x5d]) {
            AsusHidRole::AuraNKey
        } else {
            continue;
        };

        let hidraw_dir = dev_path.join("hidraw");
        let Ok(raw_entries) = fs::read_dir(&hidraw_dir) else {
            continue;
        };
        for raw in raw_entries.flatten() {
            let raw_name = raw.file_name().to_string_lossy().to_string();
            if raw_name.starts_with("hidraw") {
                found.push(AsusHidDevice {
                    sysfs_id: name.clone(),
                    hidraw_path: sys_path("/dev").join(raw_name),
                    role,
                    descriptor_len: desc.len(),
                });
                break;
            }
        }
    }
    found
}

/// Abre el primer hidraw ASUS con el rol pedido.
pub fn open_role(role: AsusHidRole) -> io::Result<HidRawHandle> {
    let dev = discover_asus_hid()
        .into_iter()
        .find(|d| d.role == role)
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, format!("Interfaz HID {role:?} de ASUS no encontrada"))
        })?;
    HidRawHandle::open(&dev.hidraw_path)
}

pub struct HidRawHandle {
    file: File,
}

impl HidRawHandle {
    pub fn open(path: &PathBuf) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        Ok(Self { file })
    }

    pub fn write_output(&mut self, report: &[u8]) -> io::Result<()> {
        self.file.write_all(report)
    }
}

/// Feature reports HID. El trait deja verificar secuencias y parseo de paquetes sin /dev/hidraw.
pub trait FeatureIo {
    fn send_feature(&self, report: &[u8]) -> io::Result<usize>;
    fn get_feature(&self, report_id: u8, buf: &mut [u8]) -> io::Result<usize>;
}

impl FeatureIo for HidRawHandle {
    fn send_feature(&self, report: &[u8]) -> io::Result<usize> {
        let req = hidiocsfeature(report.len());
        let ret = unsafe { ioctl(self.file.as_raw_fd(), req, report.as_ptr()) };
        if ret < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(ret as usize)
        }
    }

    fn get_feature(&self, report_id: u8, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "buffer vacío"));
        }
        buf[0] = report_id;
        let req = hidiocgfeature(buf.len());
        let ret = unsafe { ioctl(self.file.as_raw_fd(), req, buf.as_mut_ptr()) };
        if ret < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(ret as usize)
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::sysfs::fake::FakeRoot;

    pub(crate) const AURA_DESC: &[u8] = &[0x06, 0x31, 0xff, 0x85, 0x5d, 0x09];
    pub(crate) const LAMP_DESC: &[u8] = &[0x05, 0x59, 0x09, 0x01, 0xa1];

    /// Registra un dispositivo HID falso y su nodo /dev/hidrawN (archivo regular).
    pub(crate) fn hid(r: &FakeRoot, id: &str, desc: &[u8], hidraw: Option<&str>) {
        let dir = r.path(&format!("/sys/bus/hid/devices/{id}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("report_descriptor"), desc).unwrap();
        if let Some(h) = hidraw {
            r.mkdir(&format!("/sys/bus/hid/devices/{id}/hidraw/{h}"));
            r.write(&format!("/dev/{h}"), "");
        }
    }

    #[test]
    fn ioctl_numbers_match_linux_headers() {
        // HIDIOCSFEATURE(len) = _IOC(_IOC_WRITE|_IOC_READ, 'H', 0x06, len)
        assert_eq!(hidiocsfeature(64), 0xC040_4806);
        assert_eq!(hidiocgfeature(23), 0xC017_4807);
        assert_eq!(ioc(1, b'E', 0x90, 4), 0x4004_4590);
    }

    #[test]
    fn discovers_roles_by_descriptor() {
        let r = FakeRoot::new();
        assert!(discover_asus_hid().is_empty());
        hid(&r, "0003:0B05:19B6.0001", AURA_DESC, Some("hidraw3"));
        hid(&r, "0003:0b05:19b6.0002", LAMP_DESC, Some("hidraw4"));
        hid(&r, "0003:0B05:19B6.0003", &[0x05, 0x01], Some("hidraw5"));
        hid(&r, "0003:0B05:19B6.0004", AURA_DESC, None);
        hid(&r, "0003:046D:C52B.0005", AURA_DESC, Some("hidraw6"));
        hid(&r, "0003:0B05:196B.0007", AURA_DESC, Some("hidraw7")); // teclado externo: fuera
        hid(&r, "0003:0B05:1A30.0008", LAMP_DESC, Some("hidraw8")); // otro N-KEY: dentro
        r.mkdir("/sys/bus/hid/devices/0003:0B05:19B6.0006");
        r.mkdir("/sys/bus/hid/devices/0003:0B05:19B6.0001/hidraw/other");
        let mut found = discover_asus_hid();
        found.sort_by(|a, b| a.sysfs_id.cmp(&b.sysfs_id));
        assert_eq!(found.len(), 3);
        // Orden por id sysfs: 0B05:19B6.0001, 0B05:1A30.0008, 0b05:19b6.0002.
        assert_eq!(found[1].hidraw_path, r.path("/dev/hidraw8"));
        found.remove(1);
        assert_eq!(found[0].role, AsusHidRole::AuraNKey);
        assert_eq!(found[0].hidraw_path, r.path("/dev/hidraw3"));
        assert_eq!(found[0].descriptor_len, AURA_DESC.len());
        assert_eq!(found[0].sysfs_id, "0003:0B05:19B6.0001");
        assert_eq!(found[1].role, AsusHidRole::LampArray);
        assert_eq!(found[1].hidraw_path, r.path("/dev/hidraw4"));
    }

    #[test]
    fn nkey_ids_parse_hex_any_case() {
        assert!(is_nkey("0B05", "19B6") && is_nkey("0b05", "1866"));
        assert!(!is_nkey("0b05", "196b") && !is_nkey("046d", "19b6") && !is_nkey("zz", "19b6") && !is_nkey("0b05", ""));
    }

    #[test]
    fn open_role_finds_and_opens_node() {
        let r = FakeRoot::new();
        assert_eq!(open_role(AsusHidRole::LampArray).err().unwrap().kind(), io::ErrorKind::NotFound);
        hid(&r, "0003:0B05:19B6.0002", LAMP_DESC, Some("hidraw4"));
        let mut h = open_role(AsusHidRole::LampArray).unwrap();
        h.write_output(&[1, 2, 3]).unwrap();
        assert_eq!(std::fs::read(r.path("/dev/hidraw4")).unwrap(), [1, 2, 3]);
        assert!(open_role(AsusHidRole::AuraNKey).is_err());
    }
}
