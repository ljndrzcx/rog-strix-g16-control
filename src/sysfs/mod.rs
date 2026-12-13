pub mod armoury;
pub mod battery;
pub mod fans;
pub mod profile;

use std::cell::RefCell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

thread_local! {
    // Raíz propia del hilo (tests con `FakeRoot`); si es `None` manda la raíz del proceso.
    static SYS_ROOT: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

// Raíz de proceso (`--sys-root`): la ven también los hilos que lanza el daemon.
static PROCESS_ROOT: OnceLock<PathBuf> = OnceLock::new();

/// Resuelve una ruta absoluta del sistema (`/sys`, `/dev`, `/etc`) bajo la raíz del hilo, la del proceso o `/`.
/// En producción la raíz es `/`; los tests y `--sys-root` la apuntan a un árbol falso.
pub fn sys_path(abs: &str) -> PathBuf {
    let rel = abs.trim_start_matches('/');
    SYS_ROOT.with(|r| match &*r.borrow() {
        Some(root) => root.join(rel),
        None => PROCESS_ROOT.get().map_or_else(|| Path::new("/").join(rel), |p| p.join(rel)),
    })
}

/// Cambia la raíz del hilo actual (solo para tests).
pub fn set_sys_root(root: impl Into<PathBuf>) {
    SYS_ROOT.with(|r| *r.borrow_mut() = Some(root.into()));
}

/// Quita la raíz propia del hilo (vuelve a la del proceso).
pub fn clear_sys_root() {
    SYS_ROOT.with(|r| *r.borrow_mut() = None);
}

/// Fija la raíz de todo el proceso (`--sys-root`, solo pruebas). Una sola vez, antes de crear hilos.
/// Se rechaza `/` para que el modo simulado nunca pueda apuntar al hardware real.
pub fn set_process_root(dir: &str) -> Result<(), String> {
    let root = fs::canonicalize(dir).map_err(|e| format!("--sys-root {dir}: {e}"))?;
    if !root.is_dir() || root == Path::new("/") {
        return Err(format!("--sys-root {dir}: debe ser un directorio distinto de /"));
    }
    PROCESS_ROOT.set(root).map_err(|_| "--sys-root ya estaba fijada".to_string())
}

/// Extrae `--nombre valor` / `--nombre=valor` de `args` (en cualquier posición) y lo quita.
pub fn take_opt(args: &mut Vec<String>, name: &str) -> Result<Option<String>, String> {
    let eq = format!("{name}=");
    let Some(i) = args.iter().position(|a| a == name || a.starts_with(&eq)) else {
        return Ok(None);
    };
    let arg = args.remove(i);
    if let Some(v) = arg.strip_prefix(&eq) {
        return Ok(Some(v.to_string()));
    }
    if i < args.len() {
        Ok(Some(args.remove(i)))
    } else {
        Err(format!("{name} requiere un valor"))
    }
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
            super::clear_sys_root();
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
    fn take_opt_handles_both_forms_and_missing_value() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut a = v(&["status", "--sys-root", "/x", "--socket=/s"]);
        assert_eq!(take_opt(&mut a, "--sys-root").unwrap().as_deref(), Some("/x"));
        assert_eq!(take_opt(&mut a, "--socket").unwrap().as_deref(), Some("/s"));
        assert_eq!(a, ["status"]);
        assert_eq!(take_opt(&mut a, "--socket").unwrap(), None);
        let mut b = v(&["--sys-root"]);
        assert!(take_opt(&mut b, "--sys-root").is_err());
    }

    #[test]
    fn process_root_rejects_slash_and_missing_dirs() {
        assert!(set_process_root("/").is_err());
        assert!(set_process_root("/no/existe/rog").is_err());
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
