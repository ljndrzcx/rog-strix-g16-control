pub mod armoury;
pub mod battery;
pub mod fans;
pub mod profile;

use std::cell::RefCell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

thread_local! {
    static SYS_ROOT: RefCell<PathBuf> = RefCell::new(PathBuf::from("/"));
}

/// Resuelve una ruta absoluta del sistema (`/sys`, `/dev`, `/etc`) bajo la raíz del hilo.
/// En producción la raíz es `/`; los tests la apuntan a un árbol falso en un tmpdir.
pub fn sys_path(abs: &str) -> PathBuf {
    SYS_ROOT.with(|r| r.borrow().join(abs.trim_start_matches('/')))
}

/// Cambia la raíz del hilo actual (solo para tests).
pub fn set_sys_root(root: impl Into<PathBuf>) {
    SYS_ROOT.with(|r| *r.borrow_mut() = root.into());
}

/// Lee un archivo de sysfs y recorta espacios/saltos de línea.
pub fn read_trimmed(path: impl AsRef<Path>) -> io::Result<String> {
    Ok(fs::read_to_string(path)?.trim().to_string())
}

/// Escribe un valor en sysfs con salto de línea final.
pub fn write_value(path: impl AsRef<Path>, value: &str) -> io::Result<()> {
    fs::write(path, format!("{value}\n"))
}

/// Lee información DMI del equipo (modelo, placa, BIOS).
pub struct BoardInfo {
    pub product_name: String,
    pub board_name: String,
    pub bios_version: String,
}

impl BoardInfo {
    pub fn read() -> Self {
        Self {
            product_name: read_trimmed(sys_path("/sys/class/dmi/id/product_name"))
                .unwrap_or_else(|_| "unknown".into()),
            board_name: read_trimmed(sys_path("/sys/class/dmi/id/board_name"))
                .unwrap_or_else(|_| "unknown".into()),
            bios_version: read_trimmed(sys_path("/sys/class/dmi/id/bios_version"))
                .unwrap_or_else(|_| "unknown".into()),
        }
    }
}

/// Árbol `/sys`, `/dev`, `/etc` falso en un tmpdir; fija la raíz del hilo y la limpia al soltarse.
#[cfg(test)]
pub(crate) mod fake {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    pub struct FakeRoot(pub PathBuf);

    impl FakeRoot {
        pub fn new() -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("rog_fake_{}_{n}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            super::set_sys_root(&dir);
            Self(dir)
        }

        pub fn path(&self, abs: &str) -> PathBuf {
            self.0.join(abs.trim_start_matches('/'))
        }

        pub fn write(&self, abs: &str, content: &str) -> &Self {
            let p = self.path(abs);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, content).unwrap();
            self
        }

        pub fn read(&self, abs: &str) -> String {
            fs::read_to_string(self.path(abs)).unwrap()
        }

        pub fn mkdir(&self, abs: &str) -> &Self {
            fs::create_dir_all(self.path(abs)).unwrap();
            self
        }
    }

    /// PRNG xorshift64 de semilla fija: fuzz reproducible y sin dependencias.
    pub struct XorShift(pub u64);

    impl XorShift {
        pub fn next_u64(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        /// Entero en `0..n` (`n > 0`).
        pub fn below(&mut self, n: usize) -> usize {
            (self.next_u64() % n as u64) as usize
        }
    }

    impl Drop for FakeRoot {
        fn drop(&mut self) {
            super::set_sys_root("/");
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::FakeRoot;
    use super::*;

    #[test]
    fn sys_path_joins_under_thread_root() {
        let r = FakeRoot::new();
        assert_eq!(sys_path("/sys/x"), r.0.join("sys/x"));
        drop(r);
        assert_eq!(sys_path("/sys/x"), PathBuf::from("/sys/x"));
    }

    #[test]
    fn read_trimmed_and_write_value_roundtrip() {
        let r = FakeRoot::new();
        r.write("/sys/a", "  42 \n");
        assert_eq!(read_trimmed(sys_path("/sys/a")).unwrap(), "42");
        write_value(sys_path("/sys/a"), "7").unwrap();
        assert_eq!(r.read("/sys/a"), "7\n");
        assert!(read_trimmed(sys_path("/sys/nope")).is_err());
    }

    #[test]
    fn board_info_reads_dmi_or_unknown() {
        let r = FakeRoot::new();
        r.write("/sys/class/dmi/id/product_name", "ROG Strix G16\n")
            .write("/sys/class/dmi/id/board_name", "G614PR\n");
        let b = BoardInfo::read();
        assert_eq!(b.product_name, "ROG Strix G16");
        assert_eq!(b.board_name, "G614PR");
        assert_eq!(b.bios_version, "unknown");
    }
}
