//! `rogctl doctor`: read-only local diagnostics (no daemon, root or subprocesses).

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
    /// One-line fix; empty when `Ok`.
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
            Level::Warn => "WARN  ",
            Level::Fail => "FAIL  ",
        };
        if self.fix.is_empty() {
            format!("{tag} {}", self.text)
        } else {
            format!("{tag} {} -> {}", self.text, self.fix)
        }
    }
}

/// `6.19.0-foo` / `7.3.8` / `6.8` → `(major, minor)`; tolerates attached suffixes (`6.19rc1`).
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
        Some(_) => Check::new(Level::Fail, format!("kernel {rel} is older than {}.{}", MIN_KERNEL.0, MIN_KERNEL.1), "update the kernel (asus-armoury landed in 6.19)"),
        None => Check::new(Level::Warn, "could not read the kernel version", "check `uname -r` by hand (>= 6.19 is required)"),
    }
}

fn check_armoury() -> Check {
    if sys_path("/sys/class/firmware-attributes/asus-armoury/attributes").is_dir() {
        Check::ok("asus-armoury present")
    } else {
        Check::new(Level::Fail, "asus-armoury missing", "use a kernel >= 6.19 with asus-wmi on an ASUS ROG/TUF laptop")
    }
}

fn check_uinput() -> Check {
    if sys_path("/dev/uinput").exists() {
        Check::ok("/dev/uinput available")
    } else {
        Check::new(Level::Warn, "/dev/uinput does not exist (Copilot remapping will not work)", "run `modprobe uinput` and add it to /etc/modules-load.d/")
    }
}

fn check_rivals(comms: &HashSet<String>) -> Vec<Check> {
    let mut v = Vec::new();
    for (name, level) in [("asusd", Level::Fail), ("supergfxd", Level::Warn)] {
        v.push(if comms.contains(name) {
            Check::new(level, format!("{name} is running"), format!("`systemctl disable --now {name}` (or `rogctl migrate-asusctl` to bring over its config)"))
        } else {
            Check::ok(format!("{name} is not running"))
        });
    }
    v
}

/// Name of the group with that gid in the contents of `/etc/group`; malformed lines are skipped.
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
        Ok(_) => Check::ok(format!("daemon reachable at {socket}")),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            Check::new(Level::Warn, format!("{socket} does not exist (the daemon is not running; rogctl will act directly, as root only)"), "`systemctl enable --now rogd`")
        }
        Err(e) if e.kind() == ErrorKind::PermissionDenied => {
            let gid = fs::metadata(&path).map(|m| m.gid()).ok();
            let group = gid.map(|g| {
                let name = fs::read_to_string(sys_path("/etc/group")).ok().and_then(|c| group_name(&c, g));
                name.unwrap_or_else(|| format!("gid {g}"))
            });
            match group {
                Some(g) => Check::new(Level::Fail, format!("no permission on {socket}: your user is not in group '{g}'"), format!("`sudo usermod -aG {g} $USER` and log in again")),
                None => Check::new(Level::Fail, format!("no permission on {socket}"), "check the socket's group and mode with `ls -l`"),
            }
        }
        Err(e) => Check::new(Level::Warn, format!("{socket} exists but does not respond ({e})"), "restart the daemon: `systemctl restart rogd`"),
    }
}

fn check_caps(c: &Capabilities) -> Check {
    let have = |b: bool| if b { "yes" } else { "no" };
    Check::ok(format!(
        "machine {}: profiles {}, charge limit {}, armoury {}, curves {}, Aura {}, keys {}",
        c.board,
        if c.profiles.is_empty() { "no".to_string() } else { c.profiles.join("/") },
        have(c.charge_limit),
        c.armoury.len(),
        if c.fan_curves.is_empty() { "no".to_string() } else { c.fan_curves.join("/") },
        have(c.aura || c.lamparray),
        have(c.hotkeys),
    ))
}

/// Runs all checks; `socket` is the socket path (`socket_path` from the config).
pub fn run(socket: &str) -> Vec<Check> {
    let mut v = vec![check_kernel(), check_armoury(), check_uinput()];
    v.extend(check_rivals(&scan_comms()));
    v.push(check_socket(socket));
    v.push(check_caps(&Capabilities::detect()));
    v
}

/// Text to print and exit code (1 if any FAIL).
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
        assert_eq!(parse_kernel("garbage"), None);
        assert_eq!(parse_kernel(""), None);
        assert_eq!(parse_kernel("6"), None);
    }

    #[test]
    fn full_machine_has_no_failures() {
        let r = laptop();
        r.write("/proc/sys/kernel/osrelease", "6.19.2-arch1\n").write("/dev/uinput", "").write("/proc/5/comm", "bash\n");
        r.mkdir("/run");
        let l = UnixListener::bind(r.path("/run/rogd.sock")).unwrap();
        let checks = run("/run/rogd.sock");
        assert!(levels(&checks).iter().all(|l| *l == Level::Ok), "{}", report(&checks).0);
        let (text, code) = report(&checks);
        assert_eq!(code, 0);
        assert!(text.contains("machine G614PR") && text.contains("OK     kernel 6.19.2-arch1"), "{text}");
        drop(l);
    }

    #[test]
    fn empty_machine_fails_with_fixes() {
        let _r = FakeRoot::new();
        let checks = run("/run/rogd.sock");
        let (text, code) = report(&checks);
        assert_eq!(code, 1);
        assert!(text.contains("WARN   could not read the kernel version"), "{text}");
        assert!(text.contains("FAIL   asus-armoury missing ->") && text.contains("WARN   /dev/uinput"), "{text}");
        assert!(text.contains("WARN   /run/rogd.sock does not exist"), "{text}");
    }

    #[test]
    fn old_kernel_fails() {
        let r = FakeRoot::new();
        r.write("/proc/sys/kernel/osrelease", "6.18.9\n");
        let c = check_kernel();
        assert_eq!(c.level, Level::Fail);
        assert!(c.line().starts_with("FAIL ") && c.line().contains("->"));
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
        drop(l); // the file stays with no listener: connection refused
        assert_eq!(check_socket("/run/s.sock").level, Level::Warn);
        // No permission: the group comes from /etc/group via the socket's gid.
        let gid = fs::metadata(&sock).unwrap().gid();
        r.write("/etc/group", &format!("malformed\nrogqa:x:{gid}:\n"));
        fs::set_permissions(&sock, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(1) != 0 {
            let c = check_socket("/run/s.sock");
            assert_eq!(c.level, Level::Fail);
            assert!(c.line().contains("group 'rogqa'") && c.line().contains("usermod -aG rogqa"), "{}", c.line());
        }
    }

    #[test]
    fn group_name_lookup() {
        assert_eq!(group_name("\nroot:x:0:\nx\nwheel:x:10:a\n", 10).as_deref(), Some("wheel"));
        assert_eq!(group_name("a:x:nope:\n", 1), None);
    }
}
