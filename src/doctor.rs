//! `rogctl doctor`: diagnóstico local de solo lectura (sin daemon, root ni subprocesos).

use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;

use crate::caps::Capabilities;
use crate::procs::scan_comms;
use crate::sysfs::sys_path;

pub const MIN_KERNEL: (u32, u32) = (6, 19);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Ok,
    Warn,
    Fail,
}

#[derive(Debug, Clone)]
pub struct Check {
    pub level: Level,
    pub text: String,
    /// Solución en una línea; vacía si es `Ok`.
    pub fix: String,
}

impl Check {
    fn ok(text: impl Into<String>) -> Self {
        Self { level: Level::Ok, text: text.into(), fix: String::new() }
    }
    fn new(level: Level, text: impl Into<String>, fix: impl Into<String>) -> Self {
        Self { level, text: text.into(), fix: fix.into() }
    }
    pub fn line(&self) -> String {
        let tag = match self.level {
            Level::Ok => "OK    ",
            Level::Warn => "AVISO ",
            Level::Fail => "FALLO ",
        };
        if self.fix.is_empty() {
            format!("{tag} {}", self.text)
        } else {
            format!("{tag} {} -> {}", self.text, self.fix)
        }
    }
}

/// `6.19.0-foo` / `7.3.8` / `6.8` → `(mayor, menor)`; tolera sufijos pegados (`6.19rc1`).
pub fn parse_kernel(s: &str) -> Option<(u32, u32)> {
    let mut it = s.trim().split('.');
    let num = |p: &str| p.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u32>().ok();
    let major = num(it.next()?)?;
    let minor = num(it.next()?)?;
    Some((major, minor))
}

fn check_kernel() -> Check {
    let raw = fs::read_to_string(sys_path("/proc/sys/kernel/osrelease")).unwrap_or_default();
    let rel = raw.trim();
    match parse_kernel(rel) {
        Some(v) if v >= MIN_KERNEL => Check::ok(format!("kernel {rel} (>= {}.{})", MIN_KERNEL.0, MIN_KERNEL.1)),
        Some(_) => Check::new(Level::Fail, format!("kernel {rel} es anterior a {}.{}", MIN_KERNEL.0, MIN_KERNEL.1), "actualiza el kernel (asus-armoury llegó en 6.19)"),
        None => Check::new(Level::Warn, "no se pudo leer la versión del kernel", "comprueba `uname -r` a mano (se necesita >= 6.19)"),
    }
}

fn check_armoury() -> Check {
    if sys_path("/sys/class/firmware-attributes/asus-armoury/attributes").is_dir() {
        Check::ok("asus-armoury presente")
    } else {
        Check::new(Level::Fail, "asus-armoury ausente", "usa un kernel >= 6.19 con asus-wmi en un portátil ASUS ROG/TUF")
    }
}

fn check_uinput() -> Check {
    if sys_path("/dev/uinput").exists() {
        Check::ok("/dev/uinput disponible")
    } else {
        Check::new(Level::Warn, "/dev/uinput no existe (el remapeo de Copilot no funcionará)", "ejecuta `modprobe uinput` y añádelo a /etc/modules-load.d/")
    }
}

fn check_rivals(comms: &HashSet<String>) -> Vec<Check> {
    let mut v = Vec::new();
    for (name, level) in [("asusd", Level::Fail), ("supergfxd", Level::Warn)] {
        v.push(if comms.contains(name) {
            Check::new(level, format!("{name} está en ejecución"), format!("`systemctl disable --now {name}` (o `rogctl migrate-asusctl` para traer su config)"))
        } else {
            Check::ok(format!("{name} no está en ejecución"))
        });
    }
    v
}

/// Nombre del grupo con ese gid en el contenido de `/etc/group`; líneas malformadas se saltan.
pub fn group_name(content: &str, gid: u32) -> Option<String> {
    content.lines().find_map(|l| {
        let mut p = l.split(':');
        let name = p.next()?;
        p.next()?;
        (p.next()?.parse::<u32>().ok()? == gid).then(|| name.to_string())
    })
}

fn check_socket(socket: &str) -> Check {
    let path = sys_path(socket);
    match UnixStream::connect(&path) {
        Ok(_) => Check::ok(format!("daemon accesible en {socket}")),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            Check::new(Level::Warn, format!("no existe {socket} (el daemon no corre; rogctl actuará en directo, solo como root)"), "`systemctl enable --now rog-g614d`")
        }
        Err(e) if e.kind() == ErrorKind::PermissionDenied => {
            let gid = fs::metadata(&path).map(|m| m.gid()).ok();
            let group = gid.map(|g| {
                let name = fs::read_to_string(sys_path("/etc/group")).ok().and_then(|c| group_name(&c, g));
                name.unwrap_or_else(|| format!("gid {g}"))
            });
            match group {
                Some(g) => Check::new(Level::Fail, format!("sin permiso en {socket}: tu usuaria no está en el grupo '{g}'"), format!("`sudo usermod -aG {g} $USER` y vuelve a iniciar sesión")),
                None => Check::new(Level::Fail, format!("sin permiso en {socket}"), "comprueba el grupo y modo del socket con `ls -l`"),
            }
        }
        Err(e) => Check::new(Level::Warn, format!("{socket} existe pero no responde ({e})"), "reinicia el daemon: `systemctl restart rog-g614d`"),
    }
}

fn check_caps(c: &Capabilities) -> Check {
    let have = |b: bool| if b { "sí" } else { "no" };
    Check::ok(format!(
        "equipo {}: perfiles {}, límite de carga {}, armoury {}, curvas {}, Aura {}, teclas {}",
        c.board,
        if c.profiles.is_empty() { "no".to_string() } else { c.profiles.join("/") },
        have(c.charge_limit),
        c.armoury.len(),
        if c.fan_curves.is_empty() { "no".to_string() } else { c.fan_curves.join("/") },
        have(c.aura || c.lamparray),
        have(c.hotkeys),
    ))
}

/// Ejecuta todas las comprobaciones; `socket` es la ruta del socket (`socket_path` de la config).
pub fn run(socket: &str) -> Vec<Check> {
    let mut v = vec![check_kernel(), check_armoury(), check_uinput()];
    v.extend(check_rivals(&scan_comms()));
    v.push(check_socket(socket));
    v.push(check_caps(&Capabilities::detect()));
    v
}

/// Texto para imprimir y código de salida (1 si hay algún FALLO).
pub fn report(checks: &[Check]) -> (String, i32) {
    let text = checks.iter().map(|c| c.line() + "\n").collect::<String>();
    (text, i32::from(checks.iter().any(|c| c.level == Level::Fail)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::tests::laptop;
    use crate::sysfs::fake::FakeRoot;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;

    fn levels(checks: &[Check]) -> Vec<Level> {
        checks.iter().map(|c| c.level).collect()
    }

    #[test]
    fn kernel_parsing_is_robust() {
        assert_eq!(parse_kernel("6.19.0-foo"), Some((6, 19)));
        assert_eq!(parse_kernel("7.3.8\n"), Some((7, 3)));
        assert_eq!(parse_kernel("6.8"), Some((6, 8)));
        assert_eq!(parse_kernel("6.19rc1"), Some((6, 19)));
        assert_eq!(parse_kernel("basura"), None);
        assert_eq!(parse_kernel(""), None);
        assert_eq!(parse_kernel("6"), None);
    }

    #[test]
    fn full_machine_has_no_failures() {
        let r = laptop();
        r.write("/proc/sys/kernel/osrelease", "6.19.2-arch1\n").write("/dev/uinput", "").write("/proc/5/comm", "bash\n");
        r.mkdir("/run");
        let l = UnixListener::bind(r.path("/run/rog-g614d.sock")).unwrap();
        let checks = run("/run/rog-g614d.sock");
        assert!(levels(&checks).iter().all(|l| *l == Level::Ok), "{}", report(&checks).0);
        let (text, code) = report(&checks);
        assert_eq!(code, 0);
        assert!(text.contains("equipo G614PR") && text.contains("OK     kernel 6.19.2-arch1"), "{text}");
        drop(l);
    }

    #[test]
    fn empty_machine_fails_with_fixes() {
        let _r = FakeRoot::new();
        let checks = run("/run/rog-g614d.sock");
        let (text, code) = report(&checks);
        assert_eq!(code, 1);
        assert!(text.contains("AVISO  no se pudo leer la versión del kernel"), "{text}");
        assert!(text.contains("FALLO  asus-armoury ausente ->") && text.contains("AVISO  /dev/uinput"), "{text}");
        assert!(text.contains("AVISO  no existe /run/rog-g614d.sock"), "{text}");
    }

    #[test]
    fn old_kernel_fails() {
        let r = FakeRoot::new();
        r.write("/proc/sys/kernel/osrelease", "6.18.9\n");
        let c = check_kernel();
        assert_eq!(c.level, Level::Fail);
        assert!(c.line().starts_with("FALLO ") && c.line().contains("->"));
    }

    #[test]
    fn running_asusd_fails_and_supergfxd_warns() {
        let r = FakeRoot::new();
        r.write("/proc/7/comm", "asusd\n").write("/proc/8/comm", "supergfxd\n");
        let v = check_rivals(&scan_comms());
        assert_eq!(levels(&v), [Level::Fail, Level::Warn]);
        assert!(v[0].line().contains("systemctl disable --now asusd"));
    }

    #[test]
    fn socket_states() {
        let r = FakeRoot::new();
        r.mkdir("/run");
        let sock = r.path("/run/s.sock");
        let l = UnixListener::bind(&sock).unwrap();
        assert_eq!(check_socket("/run/s.sock").level, Level::Ok);
        drop(l); // el archivo queda sin escucha: conexión rechazada
        assert_eq!(check_socket("/run/s.sock").level, Level::Warn);
        // Sin permiso: el grupo sale de /etc/group a partir del gid del socket.
        let gid = fs::metadata(&sock).unwrap().gid();
        r.write("/etc/group", &format!("malformada\nrogqa:x:{gid}:\n"));
        fs::set_permissions(&sock, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(1) != 0 {
            let c = check_socket("/run/s.sock");
            assert_eq!(c.level, Level::Fail);
            assert!(c.line().contains("grupo 'rogqa'") && c.line().contains("usermod -aG rogqa"), "{}", c.line());
        }
    }

    #[test]
    fn group_name_lookup() {
        assert_eq!(group_name("\nroot:x:0:\nx\nwheel:x:10:a\n", 10).as_deref(), Some("wheel"));
        assert_eq!(group_name("a:x:nope:\n", 1), None);
    }
}
