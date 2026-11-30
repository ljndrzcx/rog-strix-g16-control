use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::io::AsRawFd;
use std::path::PathBuf;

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

/// Descubre las interfaces HID del controlador ASUS N-KEY (`0B05:19B6`).
pub fn discover_asus_hid() -> Vec<AsusHidDevice> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/bus/hid/devices") else {
        return found;
    };

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.to_ascii_uppercase().contains("0B05:19B6") {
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
                    hidraw_path: PathBuf::from("/dev").join(raw_name),
                    role,
                    descriptor_len: desc.len(),
                });
                break;
            }
        }
    }
    found
}

pub struct HidRawHandle {
    file: File,
}

impl HidRawHandle {
    pub fn open(path: &PathBuf) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        Ok(Self { file })
    }

    pub fn send_feature(&self, report: &[u8]) -> io::Result<usize> {
        let req = hidiocsfeature(report.len());
        let ret = unsafe { ioctl(self.file.as_raw_fd(), req, report.as_ptr()) };
        if ret < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(ret as usize)
        }
    }

    pub fn get_feature(&self, report_id: u8, buf: &mut [u8]) -> io::Result<usize> {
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

    pub fn write_output(&mut self, report: &[u8]) -> io::Result<()> {
        self.file.write_all(report)
    }
}
