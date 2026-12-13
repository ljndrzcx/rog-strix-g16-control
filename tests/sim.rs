//! Hardware simulado: daemon y `rogctl` contra un árbol falso (`--sys-root`), sin tocar el equipo real.
//! Cada prueba copia el fixture a un directorio temporal propio: las escrituras no ensucian `tests/fixtures`.

use std::fs;
use std::io::Read;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const DAEMON: &str = env!("CARGO_BIN_EXE_rog-g614d");
const CTL: &str = env!("CARGO_BIN_EXE_rogctl");
static SEQ: AtomicUsize = AtomicUsize::new(0);

/// Directorio temporal único que se borra al soltarse (solo bajo `temp_dir`, nunca fuera).
struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Self {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("rog_sim_{}_{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn join(&self, p: &str) -> PathBuf {
        self.0.join(p)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap().flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            copy_tree(&src, &dst);
        } else {
            fs::copy(&src, &dst).unwrap();
        }
    }
}

/// Raíz falsa copiada del fixture `name` (o vacía si `name` es `None`).
fn fake_root(tmp: &Tmp, name: Option<&str>) -> PathBuf {
    let root = tmp.join("root");
    match name {
        Some(n) => copy_tree(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(n), &root),
        None => fs::create_dir_all(&root).unwrap(),
    }
    root
}

// El archivo manda: gana la ÚLTIMA regla que cumple, así que "juego" va después de "bateria".
const RULES: &str = "\n[[rule]]\nname = \"bateria\"\nac = false\nactions = [\"fan auto\"]\n\n[[rule]]\nname = \"juego\"\nprocess = \"steam\"\nactions = [\"profile set performance\"]\n";

struct Daemon {
    child: Child,
    socket: PathBuf,
    root: PathBuf,
    log: PathBuf,
}

impl Daemon {
    fn start(tmp: &Tmp, root: &Path) -> Self {
        let (socket, log) = (tmp.join("d.sock"), tmp.join("daemon.log"));
        let cfg = format!(
            "socket_path = \"{}\"\nstate_path = \"{}\"\nac_profile = \"balanced\"\nbat_profile = \"quiet\"\nremap_copilot_to_rctrl = false\n{RULES}",
            socket.display(),
            tmp.join("state.json").display()
        );
        fs::write(tmp.join("config.toml"), cfg).unwrap();
        let log_file = fs::File::create(&log).unwrap();
        let child = Command::new(DAEMON)
            .arg("--config")
            .arg(tmp.join("config.toml"))
            .arg("--sys-root")
            .arg(root)
            .stdout(Stdio::null())
            .stderr(log_file)
            .spawn()
            .unwrap();
        let mut d = Self { child, socket, root: root.to_path_buf(), log };
        let t = Instant::now();
        while UnixStream::connect(&d.socket).is_err() {
            assert!(d.child.try_wait().unwrap().is_none(), "el daemon murió al arrancar:\n{}", d.log_text());
            assert!(t.elapsed() < Duration::from_secs(10), "el daemon no abrió el socket:\n{}", d.log_text());
            std::thread::sleep(Duration::from_millis(50));
        }
        d
    }

    fn log_text(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// `rogctl --sys-root <raíz> --socket <socket> <args>`; (éxito, stdout, stderr).
    fn ctl(&self, args: &[&str]) -> (bool, String, String) {
        run_ctl(&self.root, Some(&self.socket), args)
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Ejecuta `rogctl` con tope de 10 s: un cuelgue es un fallo, no un test bloqueado.
fn run_ctl(root: &Path, socket: Option<&Path>, args: &[&str]) -> (bool, String, String) {
    let mut cmd = Command::new(CTL);
    cmd.args(args).arg("--sys-root").arg(root);
    if let Some(s) = socket {
        cmd.arg("--socket").arg(s);
    }
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let t = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        if t.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            panic!("rogctl {args:?} se colgó");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let (mut out, mut err) = (String::new(), String::new());
    child.stdout.take().unwrap().read_to_string(&mut out).unwrap();
    child.stderr.take().unwrap().read_to_string(&mut err).unwrap();
    assert!(!err.contains("panicked"), "rogctl {args:?} entró en pánico: {err}");
    (status.success(), out, err)
}

fn wait_for(what: &str, mut cond: impl FnMut() -> bool) {
    let t = Instant::now();
    while !cond() {
        assert!(t.elapsed() < Duration::from_secs(10), "timeout esperando: {what}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn read(root: &Path, rel: &str) -> String {
    fs::read_to_string(root.join(rel)).unwrap().trim().to_string()
}

const PROFILE: &str = "sys/firmware/acpi/platform_profile";

#[test]
fn g614pr_daemon_and_cli_on_fake_hardware() {
    let tmp = Tmp::new();
    let root = fake_root(&tmp, Some("G614PR"));
    let d = Daemon::start(&tmp, &root);

    let (ok, caps, _) = d.ctl(&["caps"]);
    assert!(ok && caps.contains("board=G614PR") && caps.contains("fan_curves=cpu,gpu,mid"), "{caps}");
    let (ok, status, _) = d.ctl(&["status"]);
    assert!(ok && status.contains("G614PR"), "{status}");

    let (ok, _, err) = d.ctl(&["profile", "set", "performance"]);
    assert!(ok, "{err}");
    assert_eq!(read(&root, PROFILE), "performance");

    let (ok, _, err) = d.ctl(&["battery", "limit", "70"]);
    assert!(ok, "{err}");
    assert_eq!(read(&root, "sys/class/power_supply/BAT0/charge_control_end_threshold"), "70");

    // `fan auto` y `rules`: OK o "no soportado", nunca pánico ni cuelgue.
    for args in [&["fan", "auto"][..], &["rules"][..]] {
        let (ok, _, err) = d.ctl(args);
        assert!(ok || err.contains("no soportado"), "{args:?}: {err}");
    }

    // Cargador desenchufado: el sondeo (cada 3 s) aplica el perfil de batería.
    fs::write(root.join("sys/class/power_supply/ADP0/online"), "0\n").unwrap();
    wait_for("perfil de batería", || read(&root, PROFILE) == "quiet");

    // Proceso `steam` falso: la regla "juego" pasa a activa.
    fs::create_dir_all(root.join("proc/4242")).unwrap();
    fs::write(root.join("proc/4242/comm"), "steam\n").unwrap();
    wait_for("regla juego", || d.ctl(&["rules"]).1.contains("activa: juego"));

    // El fixture original sigue intacto.
    let orig = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/G614PR");
    assert_eq!(read(&orig, "sys/class/power_supply/ADP0/online"), "1");
    assert_ne!(read(&orig, PROFILE), "quiet");
}

#[test]
fn empty_root_runs_without_capabilities() {
    let tmp = Tmp::new();
    let root = fake_root(&tmp, None);
    let d = Daemon::start(&tmp, &root);
    let (ok, caps, _) = d.ctl(&["caps"]);
    assert!(ok && caps.contains("board=unknown") && caps.contains("profiles=\n"), "{caps}");
    let (ok, _, err) = d.ctl(&["profile", "set", "quiet"]);
    assert!(!ok && err.contains("no soportado"), "{err}");
}

#[test]
fn sys_root_without_socket_acts_directly_on_the_fake_root() {
    let tmp = Tmp::new();
    let root = fake_root(&tmp, Some("G614PR"));
    let (ok, _, err) = run_ctl(&root, None, &["profile", "set", "quiet"]);
    assert!(ok, "{err}");
    assert_eq!(read(&root, PROFILE), "quiet");
}

#[test]
fn doctor_reads_the_fake_kernel_not_the_real_one() {
    let tmp = Tmp::new();
    let root = fake_root(&tmp, Some("G614PR"));
    fs::write(root.join("proc/sys/kernel/osrelease"), "5.4.0-fake\n").unwrap();
    let (_, out, _) = run_ctl(&root, None, &["doctor"]);
    assert!(out.contains("kernel 5.4.0-fake es anterior"), "{out}");
}

#[test]
fn probe_dump_roundtrips_as_a_sys_root() {
    let tmp = Tmp::new();
    let root = fake_root(&tmp, Some("G614PR"));
    let dump = tmp.join("dump");
    let (ok, out, err) = run_ctl(&root, None, &["probe", "--dump", dump.to_str().unwrap()]);
    assert!(ok && out.contains("archivos copiados"), "{out}{err}");
    let (_, a, _) = run_ctl(&root, None, &["caps"]);
    let (_, b, _) = run_ctl(&dump, None, &["caps"]);
    assert_eq!(a, b);
    // Un destino con contenido se rechaza.
    let (ok, _, err) = run_ctl(&root, None, &["probe", "--dump", dump.to_str().unwrap()]);
    assert!(!ok && err.contains("no está vacío"), "{err}");
}
