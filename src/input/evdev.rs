use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::io::AsRawFd;
use std::path::PathBuf;

use crate::sysfs::sys_path;

pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const SYN_REPORT: u16 = 0x00;

pub const KEY_LEFTSHIFT: u16 = 42;
pub const KEY_RIGHTCTRL: u16 = 97;
pub const KEY_LEFTMETA: u16 = 125;
pub const KEY_PROG1: u16 = 148;
pub const KEY_F16: u16 = 186;
pub const KEY_F23: u16 = 193;
pub const KEY_PROG3: u16 = 202;
pub const KEY_PROG4: u16 = 203;

/// Estructura `struct input_event` de Linux x86_64 (24 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct InputEvent {
    pub tv_sec: i64,
    pub tv_usec: i64,
    pub type_: u16,
    pub code: u16,
    pub value: i32,
}

const IOC_WRITE: u64 = 1;
const fn ioc(dir: u64, ty: u8, nr: u8, size: usize) -> u64 {
    (dir << 30) | ((size as u64) << 16) | ((ty as u64) << 8) | (nr as u64)
}

const EVIOCGRAB: u64 = ioc(IOC_WRITE, b'E', 0x90, 4);
const UI_SET_EVBIT: u64 = ioc(IOC_WRITE, b'U', 100, 4);
const UI_SET_KEYBIT: u64 = ioc(IOC_WRITE, b'U', 101, 4);
const UI_DEV_CREATE: u64 = ioc(0, b'U', 1, 0);
const UI_DEV_DESTROY: u64 = ioc(0, b'U', 2, 0);

#[repr(C)]
struct UinputSetup {
    id_bustype: u16,
    id_vendor: u16,
    id_product: u16,
    id_version: u16,
    name: [u8; 80],
    ff_effects_max: u32,
}

const UI_DEV_SETUP: u64 = ioc(IOC_WRITE, b'U', 3, std::mem::size_of::<UinputSetup>());

extern "C" {
    fn ioctl(fd: i32, request: u64, ...) -> i32;
}

#[derive(Debug, Clone)]
pub struct InputDeviceInfo {
    pub event_path: PathBuf,
    pub name: String,
    pub vendor: String,
    pub product: String,
    pub is_keyboard: bool,
}

/// Descubre los nodos `/dev/input/event*` pertenecientes a un N-KEY ASUS (`hid::raw::NKEY_PIDS`) o `Asus WMI hotkeys`.
pub fn discover_asus_inputs() -> Vec<InputDeviceInfo> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(sys_path("/sys/class/input")) else {
        return out;
    };
    for entry in entries.flatten() {
        let fname = entry.file_name().to_string_lossy().to_string();
        if !fname.starts_with("event") {
            continue;
        }
        let dev_dir = entry.path().join("device");
        let name = fs::read_to_string(dev_dir.join("name"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let vendor = fs::read_to_string(dev_dir.join("id/vendor"))
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let product = fs::read_to_string(dev_dir.join("id/product"))
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();

        let is_asus_nkey = crate::hid::raw::is_nkey(&vendor, &product);
        let is_asus_wmi = name.contains("Asus WMI hotkeys");
        if !is_asus_nkey && !is_asus_wmi {
            continue;
        }
        // El teclado principal del N-KEY expone LEDs (capslock/numlock) o KEY_A en capabilities.
        let is_keyboard = is_asus_nkey && dev_dir.join("capabilities/led").exists()
            && fs::read_to_string(dev_dir.join("capabilities/led"))
                .map(|s| s.trim() != "0")
                .unwrap_or(false);

        out.push(InputDeviceInfo {
            event_path: sys_path("/dev/input").join(fname),
            name,
            vendor,
            product,
            is_keyboard,
        });
    }
    out.sort_by(|a, b| a.event_path.cmp(&b.event_path));
    out
}

pub fn grab_device(file: &File, grab: bool) -> io::Result<()> {
    let arg: i32 = if grab { 1 } else { 0 };
    let ret = unsafe { ioctl(file.as_raw_fd(), EVIOCGRAB, arg) };
    if ret < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub fn read_event(file: &mut File) -> io::Result<InputEvent> {
    let mut buf = [0u8; std::mem::size_of::<InputEvent>()];
    file.read_exact(&mut buf)?;
    Ok(unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const InputEvent) })
}

/// Teclado virtual `uinput` para reemitir teclas con Copilot remapeada a `KEY_RIGHTCTRL`.
pub struct VirtualKeyboard {
    file: File,
}

impl VirtualKeyboard {
    pub fn create(device_name: &str) -> io::Result<Self> {
        let file = OpenOptions::new().write(true).open(sys_path("/dev/uinput"))?;
        let fd = file.as_raw_fd();

        unsafe {
            if ioctl(fd, UI_SET_EVBIT, EV_KEY as i32) < 0 {
                return Err(io::Error::last_os_error());
            }
            if ioctl(fd, UI_SET_EVBIT, EV_SYN as i32) < 0 {
                return Err(io::Error::last_os_error());
            }
            // Habilitar rango estándar de teclas Linux (1..=255)
            for code in 1..=255i32 {
                if ioctl(fd, UI_SET_KEYBIT, code) < 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            let mut setup = UinputSetup {
                id_bustype: 0x03, // BUS_USB
                id_vendor: 0x0b05,
                id_product: 0x9999,
                id_version: 1,
                name: [0u8; 80],
                ff_effects_max: 0,
            };
            let bytes = device_name.as_bytes();
            let n = bytes.len().min(79);
            setup.name[..n].copy_from_slice(&bytes[..n]);

            if ioctl(fd, UI_DEV_SETUP, &setup as *const UinputSetup) < 0 {
                return Err(io::Error::last_os_error());
            }
            if ioctl(fd, UI_DEV_CREATE) < 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(Self { file })
    }

    pub fn emit(&mut self, type_: u16, code: u16, value: i32) -> io::Result<()> {
        let ev = InputEvent {
            tv_sec: 0,
            tv_usec: 0,
            type_,
            code,
            value,
        };
        let bytes = unsafe {
            std::slice::from_raw_parts(
                (&ev as *const InputEvent) as *const u8,
                std::mem::size_of::<InputEvent>(),
            )
        };
        self.file.write_all(bytes)
    }

    pub fn emit_key(&mut self, code: u16, value: i32) -> io::Result<()> {
        self.emit(EV_KEY, code, value)?;
        self.emit(EV_SYN, SYN_REPORT, 0)
    }
}

impl Drop for VirtualKeyboard {
    fn drop(&mut self) {
        unsafe {
            let _ = ioctl(self.file.as_raw_fd(), UI_DEV_DESTROY);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sysfs::fake::FakeRoot;

    fn input(r: &FakeRoot, ev: &str, name: &str, vendor: &str, product: &str, led: Option<&str>) {
        let d = format!("/sys/class/input/{ev}/device");
        r.write(&format!("{d}/name"), &format!("{name}\n"))
            .write(&format!("{d}/id/vendor"), &format!("{vendor}\n"))
            .write(&format!("{d}/id/product"), &format!("{product}\n"));
        if let Some(l) = led {
            r.write(&format!("{d}/capabilities/led"), l);
        }
    }

    #[test]
    fn discovers_nkey_and_wmi_nodes() {
        let r = FakeRoot::new();
        assert!(discover_asus_inputs().is_empty());
        input(&r, "event7", "Asus Keyboard", "0B05", "19B6", Some("7\n"));
        input(&r, "event3", "Asus Keyboard", "0b05", "19b6", Some("0\n"));
        input(&r, "event5", "Asus Keyboard", "0b05", "19b6", None);
        input(&r, "event4", "Asus WMI hotkeys", "0000", "0000", Some("1\n"));
        input(&r, "event9", "Logitech", "046d", "19b6", Some("1\n"));
        input(&r, "event8", "ROG mouse", "0b05", "1a9a", Some("1\n"));
        input(&r, "event6", "Asus Keyboard", "0b05", "1a30", None);
        input(&r, "input7", "Asus Keyboard", "0b05", "19b6", Some("1\n"));
        let d = discover_asus_inputs();
        let paths: Vec<_> = d.iter().map(|x| x.event_path.clone()).collect();
        let want: Vec<_> = ["event3", "event4", "event5", "event6", "event7"].iter().map(|e| r.path(&format!("/dev/input/{e}"))).collect();
        assert_eq!(paths, want);
        let kbd: Vec<bool> = d.iter().map(|x| x.is_keyboard).collect();
        assert_eq!(kbd, [false, false, false, false, true]);
        assert_eq!((d[4].vendor.as_str(), d[4].product.as_str(), d[4].name.as_str()), ("0b05", "19b6", "Asus Keyboard"));
    }

    #[test]
    fn uinput_goes_through_sys_path_never_the_real_device() {
        let _r = FakeRoot::new();
        let kind = VirtualKeyboard::create("t").err().map(|e| e.kind());
        assert_eq!(kind, Some(io::ErrorKind::NotFound));
    }

    #[test]
    fn read_event_decodes_struct_and_eof() {
        let r = FakeRoot::new();
        let mut raw = Vec::new();
        for (t, c, v) in [(EV_KEY, KEY_PROG4, 1i32), (EV_SYN, SYN_REPORT, 0)] {
            raw.extend_from_slice(&5i64.to_ne_bytes());
            raw.extend_from_slice(&6i64.to_ne_bytes());
            raw.extend_from_slice(&t.to_ne_bytes());
            raw.extend_from_slice(&c.to_ne_bytes());
            raw.extend_from_slice(&v.to_ne_bytes());
        }
        raw.extend_from_slice(&[0u8; 10]);
        std::fs::write(r.path("/ev"), raw).unwrap();
        let mut f = File::open(r.path("/ev")).unwrap();
        let e = read_event(&mut f).unwrap();
        assert_eq!((e.tv_sec, e.tv_usec, e.type_, e.code, e.value), (5, 6, EV_KEY, KEY_PROG4, 1));
        let s = read_event(&mut f).unwrap();
        assert_eq!((s.type_, s.code, s.value), (EV_SYN, SYN_REPORT, 0));
        assert_eq!(read_event(&mut f).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    }
}
