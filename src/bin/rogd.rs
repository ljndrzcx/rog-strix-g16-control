use std::ffi::CString;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use rogd::config::{Config, Rule};
use rogd::hid::aura::{set_aura_effect, set_kbd_brightness, AuraMode, AuraSpeed, AuraZone, Rgb};
use rogd::input::evdev::{
    discover_asus_inputs, grab_device, read_event, VirtualKeyboard, EV_KEY, EV_SYN, SYN_REPORT,
};
use rogd::input::mapper::CopilotMapper;
use rogd::procs::scan_comms;
use rogd::protocol::{Command, PersistSlot};
use rogd::sysfs::{battery, fans, profile, set_process_root, sys_path, take_opt};

/// Plazo total para recibir la línea (no por lectura): un goteo de bytes no puede retener el accept secuencial.
const CLIENT_TIMEOUT: Duration = Duration::from_secs(2);
/// Tope de la línea de petición, `\n` incluido; la más larga legítima (`fan set`) ronda los 100 bytes.
const MAX_LINE: usize = 4096;

extern "C" {
    fn chown(path: *const i8, owner: u32, group: u32) -> i32;
    fn getsockopt(fd: i32, level: i32, optname: i32, optval: *mut u8, optlen: *mut u32) -> i32;
}

/// `struct ucred` de Linux (`SO_PEERCRED`).
#[repr(C)]
#[derive(Default)]
struct UCred {
    pid: i32,
    uid: u32,
    gid: u32,
}

/// `(pid, uid)` del proceso al otro lado del socket, según el kernel (no falsificable por el cliente).
fn peer_cred(stream: &UnixStream) -> Option<(i32, u32)> {
    const SOL_SOCKET: i32 = 1;
    const SO_PEERCRED: i32 = 17;
    let mut cred = UCred::default();
    let mut len = std::mem::size_of::<UCred>() as u32;
    let rc = unsafe {
        getsockopt(stream.as_raw_fd(), SOL_SOCKET, SO_PEERCRED, &mut cred as *mut UCred as *mut u8, &mut len)
    };
    (rc == 0).then_some((cred.pid, cred.uid))
}

/// Estado RGB/brillo persistido entre reinicios y suspensiones (`/var/lib/rogd/state.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PersistedState {
    last_brightness_cmd: Option<String>,
    last_aura_cmd: Option<String>,
    /// Último `battery limit N` pedido por un cliente; manda sobre `charge_limit` de la config al restaurar.
    /// `default`: los state.json anteriores no tienen este campo.
    #[serde(default)]
    charge_limit: Option<u8>,
    /// `fan auto` pedido: mientras siga así no se reactivan las curvas propias (`pwmN_enable=1`).
    #[serde(default)]
    fans_auto: bool,
}

/// Un solo escritor de hardware a la vez. Lo comparten el socket, el sondeo (cargador, reglas, restore)
/// y los hilos de teclas M4/M5: un cambio de Aura son 3-4 reportes HID y `cycle_profile` lee y luego
/// escribe, así que dos hilos a la vez mezclaban secuencias o perdían un cambio. Se toma en los puntos
/// de entrada (nunca anidado) y no se sostiene mientras se espera otro candado del daemon.
static HW: Mutex<()> = Mutex::new(());

fn hw_lock() -> std::sync::MutexGuard<'static, ()> {
    // Un pánico con el candado tomado no deja datos rotos (protege `()`): se sigue.
    HW.lock().unwrap_or_else(|e| e.into_inner())
}

/// Reactiva las curvas propias tras un cambio de perfil o cargador, salvo que la usuaria eligiera `fan auto`.
fn reenable_curves(persisted: &Mutex<PersistedState>) {
    if !fans_auto(persisted) {
        let _ = fans::enable_custom_curves();
    }
}

fn fans_auto(persisted: &Mutex<PersistedState>) -> bool {
    persisted.lock().map(|g| g.fans_auto).unwrap_or(false)
}

impl PersistedState {
    fn load(path: &Path) -> Self {
        let text = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Self::default(),
            Err(e) => {
                eprintln!("[rogd] Aviso: no se pudo leer {}: {e}; se parte de un estado vacío", path.display());
                return Self::default();
            }
        };
        serde_json::from_str(&text).unwrap_or_else(|e| {
            eprintln!("[rogd] Aviso: {} inválido ({e}); se parte de un estado vacío", path.display());
            Self::default()
        })
    }

    /// Escritura atómica (temporal + `rename`): un corte a mitad deja el archivo viejo, no uno vacío.
    /// Si el contenido no cambió no se toca el disco.
    fn save(&self, path: &Path) {
        let Ok(json) = serde_json::to_string_pretty(self) else { return };
        if fs::read_to_string(path).is_ok_and(|old| old == json) {
            return;
        }
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = Path::new(&tmp);
        let written = File::create(tmp).and_then(|mut f| {
            f.write_all(json.as_bytes())?;
            f.sync_all()
        });
        if let Err(e) = written.and_then(|()| fs::rename(tmp, path)) {
            let _ = fs::remove_file(tmp);
            eprintln!("[rogd] Aviso: no se pudo guardar {}: {e}", path.display());
        }
    }
}

/// Quita `--sys-root <dir>` de `args` y fija la raíz del proceso.
fn sys_root_arg(args: &mut Vec<String>) -> Result<Option<String>, String> {
    let root = take_opt(args, "--sys-root")?;
    if let Some(r) = &root {
        set_process_root(r)?;
    }
    Ok(root)
}

fn main() {
    let mut args: Vec<String> = std::env::args().collect();
    // Modo simulado: todo acceso a /sys, /dev y /proc cae bajo esa raíz (debe fijarse antes de crear hilos).
    let simulated = match sys_root_arg(&mut args) {
        Ok(Some(root)) => {
            eprintln!("[rogd] MODO SIMULADO (--sys-root {root}): no se toca el hardware real");
            true
        }
        Ok(None) => false,
        Err(e) => {
            eprintln!("[rogd] {e}");
            std::process::exit(2);
        }
    };
    let explicit_cfg = args.windows(2).find(|w| w[0] == "--config").map(|w| w[1].clone());
    let cfg_path = explicit_cfg.as_deref().unwrap_or("/etc/rogd/config.toml");

    // An explicit --config must exist; only the default path may be missing (then: defaults, logged).
    let loaded = match &explicit_cfg {
        Some(_) => Config::load_required(cfg_path),
        None => Config::load_opt(cfg_path).map(|c| {
            c.unwrap_or_else(|| {
                eprintln!("[rogd] {cfg_path} no existe: se usan los valores por defecto");
                Config::default()
            })
        }),
    };
    let cfg = Arc::new(loaded.unwrap_or_else(|e| {
        eprintln!("[rogd] Error fatal en la configuración {cfg_path}: {e}");
        std::process::exit(1);
    }));
    // El socket y el estado no pasan por --sys-root: con los de producción, la simulación borraría el socket real.
    if simulated {
        if let Some(msg) = production_paths_in_sim(&cfg) {
            eprintln!("[rogd] {msg}");
            std::process::exit(2);
        }
    }
    let (fatal, warn) = rival_check(&scan_comms());
    if let Some(msg) = warn {
        eprintln!("[rogd] Aviso: {msg}");
    }
    if let Some(msg) = fatal {
        eprintln!("[rogd] Error fatal: {msg}");
        std::process::exit(1);
    }
    eprintln!("[rogd] Iniciando daemon (config: {cfg_path})");

    let persisted = Arc::new(Mutex::new(PersistedState::load(Path::new(&cfg.state_path))));
    let last_profile = Arc::new(Mutex::new(profile::read_profile().ok()));
    let kbd_brightness = Arc::new(AtomicU8::new(cfg.initial_kbd_brightness.unwrap_or(2).min(3)));
    let active_rule = Arc::new(AtomicUsize::new(NO_RULE));

    // 1. Aplicar ajustes iniciales + restaurar último estado RGB/brillo guardado.
    apply_power_profile(&cfg, battery::is_ac_online(), &last_profile, &persisted);
    restore_hardware_state(&cfg, &persisted, &kbd_brightness);

    // 2. Hilo de sondeo: cargador (AC/batería) y luego reglas automáticas.
    {
        let cfg_ac = Arc::clone(&cfg);
        let lp_ac = Arc::clone(&last_profile);
        let st_ac = Arc::clone(&persisted);
        let br_ac = Arc::clone(&kbd_brightness);
        let mut engine = RuleEngine::new(cfg.rules.len(), Arc::clone(&active_rule));
        thread::spawn(move || {
            let mut last = battery::is_ac_online();
            loop {
                thread::sleep(Duration::from_secs(3));
                let now = battery::is_ac_online();
                let changed = now != last;
                last = now;
                engine.step(&cfg_ac, now, changed, &lp_ac, &st_ac, &br_ac);
            }
        });
    }

    // 3. Supervisor de remapeo Copilot -> RightCtrl (reconecta solo tras suspensión/re-enumeración USB).
    if cfg.remap_copilot_to_rctrl {
        thread::spawn(move || loop {
            if let Some(kbd) = discover_asus_inputs().into_iter().find(|d| d.is_keyboard) {
                if let Err(e) = run_copilot_remapper(&kbd.event_path) {
                    eprintln!(
                        "[rogd] Remapper Copilot desconectado en {}: {e} (reintentando en 2s)",
                        kbd.event_path.display()
                    );
                }
            }
            thread::sleep(Duration::from_secs(2));
        });
    }

    // 4. Supervisor de hotkeys M4/M5 (reconecta cada nodo si se desconecta al suspender).
    {
        let cfg_hk = Arc::clone(&cfg);
        let br_hk = Arc::clone(&kbd_brightness);
        let lp_hk = Arc::clone(&last_profile);
        let st_hk = Arc::clone(&persisted);
        let active_paths: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        thread::spawn(move || loop {
            for dev in discover_asus_inputs().into_iter().filter(|d| !d.is_keyboard) {
                let p_str = dev.event_path.to_string_lossy().to_string();
                let should_spawn = {
                    // Un envenenamiento del mutex no debe tumbar el supervisor: la lista sigue siendo válida.
                    let mut guard = active_paths.lock().unwrap_or_else(|e| e.into_inner());
                    if guard.contains(&p_str) {
                        false
                    } else {
                        guard.push(p_str.clone());
                        true
                    }
                };
                if should_spawn {
                    let path = dev.event_path.clone();
                    let cfg_c = Arc::clone(&cfg_hk);
                    let br_c = Arc::clone(&br_hk);
                    let lp_c = Arc::clone(&lp_hk);
                    let st_c = Arc::clone(&st_hk);
                    let act_c = Arc::clone(&active_paths);
                    thread::spawn(move || {
                        if let Err(e) = run_hotkey_listener(&path, &cfg_c, &br_c, &lp_c, &st_c) {
                            eprintln!("[rogd] Hotkey listener desconectado en {}: {e}", path.display());
                        }
                        // Como arriba: con el mutex envenenado igual hay que sacarlo, o nunca se vuelve a vigilar.
                        act_c.lock().unwrap_or_else(|e| e.into_inner()).retain(|x| x != &p_str);
                    });
                }
            }
            thread::sleep(Duration::from_secs(3));
        });
    }

    // 5. Servidor Unix socket seguro (0660 root:<socket_group>).
    let sock_path = Path::new(&cfg.socket_path);
    if let Err(msg) = clear_stale_socket(sock_path) {
        eprintln!("[rogd] Error fatal: {msg}");
        std::process::exit(1);
    }
    let listener = UnixListener::bind(sock_path).unwrap_or_else(|e| {
        eprintln!("[rogd] Error fatal al crear socket {}: {e}", sock_path.display());
        std::process::exit(1);
    });
    configure_socket_permissions(sock_path, &cfg.socket_group);
    eprintln!("[rogd] Escuchando en {}", sock_path.display());

    for stream in listener.incoming() {
        match stream {
            Ok(s) => handle_client(s, &cfg, &last_profile, &persisted, &kbd_brightness, &active_rule),
            Err(e) => eprintln!("[rogd] Error aceptando conexión: {e}"),
        }
    }
}

fn configure_socket_permissions(path: &Path, group_name: &str) {
    if let Some(gid) = lookup_group_gid(group_name) {
        if let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) {
            // u32::MAX (-1) conserva el owner actual (root) y cambia solo el grupo.
            let rc = unsafe { chown(c_path.as_ptr(), u32::MAX, gid) };
            if rc == 0 {
                let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o660));
                eprintln!("[rogd] Socket asegurado: 0660 grupo '{group_name}' (gid={gid})");
                return;
            }
        }
    }
    eprintln!("[rogd] Aviso: grupo '{group_name}' no encontrado, usando 0660 root:root");
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o660));
}

fn lookup_group_gid(group_name: &str) -> Option<u32> {
    parse_group_gid(&fs::read_to_string(sys_path("/etc/group")).ok()?, group_name)
}

/// `name:pw:gid:...`; una línea vacía o malformada se salta (antes `?` abortaba toda la búsqueda).
fn parse_group_gid(content: &str, group_name: &str) -> Option<u32> {
    content.lines().find_map(|line| {
        let mut parts = line.split(':');
        if parts.next()? != group_name {
            return None;
        }
        parts.nth(1)?.parse().ok()
    })
}

/// Anota un paso de `restore` que falló; un nodo ausente (`NotFound`) no cuenta.
fn restore_step(failed: &mut Vec<String>, what: String, r: io::Result<()>) {
    if let Err(e) = r {
        if e.kind() != io::ErrorKind::NotFound {
            eprintln!("[rogd] Aviso: restore: {what}: {e}");
            failed.push(format!("{what}: {e}"));
        }
    }
}

/// Reaplica el estado guardado. Devuelve los pasos que fallaron (vacío = todo bien), para que
/// `restore` conteste `ERR` y la unidad de reanudación reintente.
/// - Lo que viene de la config (límite, curvas, color y brillo iniciales) no cuenta como fallo si el
///   nodo no existe (`NotFound`): ese modelo no lo tiene.
/// - Un comando guardado sí cuenta siempre: ya funcionó una vez, así que un nodo ausente suele ser el
///   HID que aún no reapareció tras la suspensión.
fn restore_hardware_state(
    cfg: &Config,
    persisted: &Mutex<PersistedState>,
    kbd_brightness: &AtomicU8,
) -> Vec<String> {
    let _hw = hw_lock();
    let state = persisted.lock().map(|g| g.clone()).unwrap_or_default();
    let mut failed = Vec::new();

    // El límite que el usuario puso con el daemon en marcha gana al de la config.
    if let Some(limit) = state.charge_limit.or(cfg.charge_limit) {
        restore_step(&mut failed, format!("charge_limit={limit}"), battery::set_charge_limit(limit));
    }
    if state.fans_auto {
        restore_step(&mut failed, "fan auto".into(), fans::reset_fans_auto());
    } else {
        restore_step(&mut failed, "fan curves".into(), fans::enable_custom_curves());
    }

    if let Some(cmd) = state.last_brightness_cmd.as_deref().and_then(saved_command) {
        match cmd.execute() {
            Ok(_) => {
                if let Command::AuraBrightness(lvl) = cmd {
                    kbd_brightness.store(lvl, Ordering::Relaxed);
                }
            }
            Err(e) => failed.push(format!("{cmd}: {e}")),
        }
    } else if let Some(lvl) = cfg.initial_kbd_brightness {
        restore_step(&mut failed, format!("initial_kbd_brightness={lvl}"), set_kbd_brightness(lvl));
    }

    if let Some(cmd) = state.last_aura_cmd.as_deref().and_then(saved_command) {
        if let Err(e) = cmd.execute() {
            failed.push(format!("{cmd}: {e}"));
        }
    } else if let Some(ref hex) = cfg.initial_aura_color {
        if let Ok(rgb) = Rgb::from_hex(hex) {
            let mode = AuraMode::from_str(&cfg.initial_aura_mode).unwrap_or(AuraMode::Static);
            let r = set_aura_effect(AuraZone::All, mode, rgb, Rgb { r: 0, g: 0, b: 0 }, AuraSpeed::Med);
            restore_step(&mut failed, format!("initial_aura_color={hex}"), r);
        }
    }
    failed
}

/// Comando guardado en `state.json`. Las versiones previas al parser estricto guardaban la línea
/// tal como llegó, así que si no parsea se lee como lo hacía el parser antiguo; si ni así, se avisa y se ignora.
fn saved_command(line: &str) -> Option<Command> {
    Command::parse(line)
        .or_else(|e| legacy_saved_command(line).ok_or(e))
        .map_err(|e| eprintln!("[rogd] Aviso: estado guardado inválido '{line}': {e}"))
        .ok()
}

/// Semántica del parser anterior para los comandos que se guardan: un opcional inválido toma su
/// valor por defecto y lo que sobra se ignora (incluidos los LEDs tras un espacio en `aura leds`).
fn legacy_saved_command(line: &str) -> Option<Command> {
    let t: Vec<&str> = line.split_whitespace().collect();
    let tok = |i: usize| t.get(i).copied();
    match (tok(0)?, tok(1)?) {
        ("aura", "brightness") => Some(Command::AuraBrightness(tok(2)?.parse::<u8>().ok()?.min(3))),
        ("aura", "color") => Some(Command::AuraColor {
            color: Rgb::from_hex(tok(2)?).ok()?,
            mode: tok(3).and_then(AuraMode::from_str).unwrap_or(AuraMode::Static),
            speed: tok(4).and_then(AuraSpeed::from_str).unwrap_or(AuraSpeed::Med),
            zone: tok(5).and_then(AuraZone::from_str).unwrap_or(AuraZone::All),
        }),
        ("aura", "lamparray") => Some(Command::AuraLampArray {
            color: Rgb::from_hex(tok(2)?).ok()?,
            intensity: tok(3).and_then(|s| s.parse().ok()).unwrap_or(255),
        }),
        ("aura", "leds") => Command::parse(&format!("aura leds {}", tok(2)?)).ok(),
        _ => None,
    }
}

fn apply_power_profile(
    cfg: &Config,
    ac_online: Option<bool>,
    last_profile: &Mutex<Option<profile::PlatformProfile>>,
    persisted: &Mutex<PersistedState>,
) {
    let _hw = hw_lock();
    let target = match ac_online {
        Some(true) => cfg.ac_profile,
        Some(false) => cfg.bat_profile,
        None => None,
    };
    if let Some(p) = target {
        if let Err(e) = profile::set_profile(p) {
            eprintln!("[rogd] Aviso: no se pudo aplicar perfil {}: {e}", p.as_str());
        } else {
            reenable_curves(persisted);
            if let Ok(mut guard) = last_profile.lock() {
                *guard = Some(p);
            }
            eprintln!("[rogd] Perfil automático aplicado: {}", p.as_str());
        }
    }
}

/// Borra un socket que quedó de una ejecución anterior. Si alguien todavía acepta conexiones en él,
/// otro rogd está vivo: borrarlo lo dejaría sin socket pero con reglas y teclas activas (doble acción).
fn clear_stale_socket(path: &Path) -> Result<(), String> {
    if fs::symlink_metadata(path).is_err() {
        return Ok(());
    }
    if UnixStream::connect(path).is_ok() {
        return Err(format!("rogd is already running ({} accepts connections)", path.display()));
    }
    fs::remove_file(path).map_err(|e| format!("could not remove stale socket {}: {e}", path.display()))
}

/// En modo simulado, error si la config usa el socket o el estado de producción.
fn production_paths_in_sim(cfg: &Config) -> Option<String> {
    let d = Config::default();
    (cfg.socket_path == d.socket_path || cfg.state_path == d.state_path).then(|| {
        format!("--sys-root necesita una --config con socket_path y state_path propios (no {} ni {})", d.socket_path, d.state_path)
    })
}

/// Daemons rivales entre los `comm` vivos: (error fatal si corre `asusd`, aviso si corre `supergfxd`).
fn rival_check(comms: &HashSet<String>) -> (Option<String>, Option<String>) {
    let fatal = comms.contains("asusd").then(|| {
        "asusd está activo: detenlo con `systemctl disable --now asusd` o usa `rogctl migrate-asusctl`".to_string()
    });
    let warn = comms
        .contains("supergfxd")
        .then(|| "supergfxd está activo y puede chocar con el cambio de MUX/GPU; considera `systemctl disable --now supergfxd`".to_string());
    (fatal, warn)
}

/// Valor de `active_rule` cuando ninguna regla gana.
const NO_RULE: usize = usize::MAX;

/// Respuesta de `rules`: la regla activa y cada regla con sus condiciones y acciones.
fn rules_report(cfg: &Config, active: usize) -> String {
    let mut out = format!("activa: {}", cfg.rules.get(active).map_or("ninguna", |r| r.name.as_str()));
    for r in &cfg.rules {
        let actions: Vec<String> = r.actions.iter().map(|a| a.to_string()).collect();
        out.push_str(&format!("\n{}: {} -> {}", r.name, r.conditions(), actions.join("; ")));
    }
    out
}

/// Estado de las reglas automáticas: la activa y el pestillo de histéresis de cada una.
struct RuleEngine {
    hot: Vec<bool>,
    active: Option<usize>,
    /// Copia para `handle_client` (`rules`); `NO_RULE` si no hay activa.
    shared: Arc<AtomicUsize>,
}

impl RuleEngine {
    fn new(n: usize, shared: Arc<AtomicUsize>) -> Self {
        Self { hot: vec![false; n], active: None, shared }
    }

    /// Gana la última regla del archivo cuyas condiciones se cumplen todas.
    fn winner(&mut self, rules: &[Rule], ac: Option<bool>) -> Option<usize> {
        let procs = if rules.iter().any(|r| !r.process.is_empty()) { scan_comms() } else { HashSet::new() };
        let temp = if rules.iter().any(|r| r.cpu_temp_above.is_some()) { fans::read_cpu_temp_c() } else { None };
        let mut win = None;
        for (i, r) in rules.iter().enumerate() {
            if let Some(n) = r.cpu_temp_above {
                // Sin lectura, la regla se apaga: es más seguro que quedarse en un perfil de emergencia.
                self.hot[i] = match temp {
                    Some(t) if t >= f32::from(n) => true,
                    Some(t) if t < f32::from(n) - f32::from(r.hysteresis) => false,
                    Some(_) => self.hot[i],
                    None => false,
                };
            }
            let ok = r.ac.is_none_or(|w| ac == Some(w))
                && (r.process.is_empty() || r.process.iter().any(|p| procs.contains(p)))
                && (r.cpu_temp_above.is_none() || self.hot[i]);
            if ok {
                win = Some(i);
            }
        }
        win
    }

    /// Un ciclo del sondeo. Orden fijo: primero el cargador, después la regla, que tiene la última palabra.
    fn step(
        &mut self,
        cfg: &Config,
        ac: Option<bool>,
        ac_changed: bool,
        last_profile: &Mutex<Option<profile::PlatformProfile>>,
        persisted: &Mutex<PersistedState>,
        kbd_brightness: &AtomicU8,
    ) {
        if ac_changed {
            apply_power_profile(cfg, ac, last_profile, persisted);
        }
        let win = self.winner(&cfg.rules, ac);
        let prev = std::mem::replace(&mut self.active, win);
        self.shared.store(win.unwrap_or(NO_RULE), Ordering::Relaxed);
        let name = |i: Option<usize>| i.and_then(|i| cfg.rules.get(i)).map_or("ninguna", |r| r.name.as_str());
        if prev != win {
            if prev.is_some() {
                eprintln!("[rogd] Regla '{}' desactivada", name(prev));
            }
            if win.is_some() {
                eprintln!("[rogd] Regla '{}' activada", name(win));
            }
        }
        match win {
            // Por flanco: solo al pasar a ganar. Tras un cambio de cargador se reaplica porque el perfil AC/batería la pisó.
            Some(i) if prev != win || ac_changed => {
                if let Some(rule) = cfg.rules.get(i) {
                    apply_rule(rule, last_profile, persisted);
                }
            }
            None if prev.is_some() => {
                // Si el cargador cambió en este mismo ciclo, el perfil AC/batería ya se aplicó arriba.
                if !ac_changed {
                    apply_power_profile(cfg, ac, last_profile, persisted);
                }
                restore_hardware_state(cfg, persisted, kbd_brightness);
            }
            _ => {}
        }
    }
}

/// Ejecuta las acciones de una regla; un fallo se registra y no corta las demás. No se persisten:
/// al desactivarse, `restore_hardware_state` devuelve el RGB guardado por la usuaria.
fn apply_rule(rule: &Rule, last_profile: &Mutex<Option<profile::PlatformProfile>>, persisted: &Mutex<PersistedState>) {
    let _hw = hw_lock();
    let curves = !fans_auto(persisted);
    for cmd in &rule.actions {
        if let Err(e) = cmd.execute_with(curves) {
            eprintln!("[rogd] Aviso: regla '{}': falló '{cmd}': {e}", rule.name);
        }
    }
    if rule.actions.iter().any(|c| matches!(c, Command::ProfileNext | Command::ProfileSet(_))) {
        if let Ok(mut guard) = last_profile.lock() {
            *guard = profile::read_profile().ok();
        }
    }
}

fn run_copilot_remapper(path: &Path) -> std::io::Result<()> {
    let mut file = File::open(path)?;
    let mut vkbd = VirtualKeyboard::create("ROG G614PR Virtual Keyboard")?;
    thread::sleep(Duration::from_millis(150));
    grab_device(&file, true)?;
    eprintln!("[rogd] Remapeo Copilot -> RightCtrl activo en {}", path.display());

    let mut mapper = CopilotMapper::new();
    let mut frame: Vec<(u16, i32)> = Vec::with_capacity(8);
    loop {
        let ev = read_event(&mut file)?;
        if ev.type_ == EV_KEY {
            frame.push((ev.code, ev.value));
        } else if ev.type_ == EV_SYN && ev.code == SYN_REPORT && !frame.is_empty() {
            let outs = mapper.process_frame(&frame);
            frame.clear();
            if !outs.is_empty() {
                for k in outs {
                    vkbd.emit(EV_KEY, k.code, k.value)?;
                }
                vkbd.emit(EV_SYN, SYN_REPORT, 0)?;
            }
        }
    }
}

fn run_hotkey_listener(
    path: &Path,
    cfg: &Config,
    brightness: &AtomicU8,
    last_profile: &Mutex<Option<profile::PlatformProfile>>,
    persisted: &Mutex<PersistedState>,
) -> std::io::Result<()> {
    let mut file = File::open(path)?;
    loop {
        let ev = read_event(&mut file)?;
        if ev.type_ != EV_KEY || ev.value != 1 {
            continue;
        }
        if cfg.m4_keycodes.contains(&ev.code) {
            eprintln!("[rogd] Tecla M4 detectada (code={}) -> {}", ev.code, cfg.m4_action);
            run_action(&cfg.m4_action, cfg, brightness, last_profile, persisted);
        } else if cfg.m5_keycodes.contains(&ev.code) {
            eprintln!("[rogd] Tecla M5 detectada (code={}) -> {}", ev.code, cfg.m5_action);
            run_action(&cfg.m5_action, cfg, brightness, last_profile, persisted);
        }
    }
}

fn run_action(
    action: &str,
    cfg: &Config,
    brightness: &AtomicU8,
    last_profile: &Mutex<Option<profile::PlatformProfile>>,
    persisted: &Mutex<PersistedState>,
) {
    let _hw = hw_lock();
    match action {
        "cycle_profile" => {
            let before = last_profile.lock().ok().and_then(|g| *g);
            thread::sleep(Duration::from_millis(80));
            let current = profile::read_profile().ok();
            if before.is_some() && current != before {
                reenable_curves(persisted);
                if let Ok(mut guard) = last_profile.lock() {
                    *guard = current;
                }
                if let Some(p) = current {
                    eprintln!("[rogd] Perfil ya ciclado por firmware a {}", p.as_str());
                }
                return;
            }
            match profile::cycle_profile() {
                Ok(p) => {
                    reenable_curves(persisted);
                    if let Ok(mut guard) = last_profile.lock() {
                        *guard = Some(p);
                    }
                    eprintln!("[rogd] Perfil ciclado a {}", p.as_str());
                }
                Err(e) => eprintln!("[rogd] Error ciclando perfil: {e}"),
            }
        }
        "cycle_brightness" => {
            let cur = brightness.load(Ordering::Relaxed);
            let next = (cur.min(3) + 1) % 4; // `min`: un valor fuera de 0..=3 desbordaría el +1
            brightness.store(next, Ordering::Relaxed);
            if let Err(e) = set_kbd_brightness(next) {
                eprintln!("[rogd] Error ajustando brillo teclado: {e}");
            } else {
                if let Ok(mut st) = persisted.lock() {
                    st.last_brightness_cmd = Some(Command::AuraBrightness(next).to_string());
                    st.save(Path::new(&cfg.state_path));
                }
                eprintln!("[rogd] Brillo teclado ciclado a {next}/3");
            }
        }
        "" | "none" => {}
        cmd => {
            // Sin wait() cada pulsación deja un zombie colgado del daemon.
            if let Ok(mut child) = std::process::Command::new("sh").arg("-c").arg(cmd).spawn() {
                thread::spawn(move || {
                    let _ = child.wait();
                });
            }
        }
    }
}

/// Lee una línea terminada en `\n` (sin él) con tope `MAX_LINE` y plazo total `CLIENT_TIMEOUT`.
/// `InvalidData` = el cliente envió algo inaceptable (se le contesta `ERR`); otro error = transporte.
fn read_line_capped(stream: &UnixStream) -> io::Result<Vec<u8>> {
    let deadline = Instant::now() + CLIENT_TIMEOUT;
    let mut line = Vec::new();
    let mut chunk = [0u8; 512];
    let mut reader = stream;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        stream.set_read_timeout(Some(left))?;
        let n = reader.read(&mut chunk)?;
        if n == 0 {
            // Sin línea no hay petición; con medio comando, ejecutarlo sería peor que ignorarlo.
            return if line.is_empty() {
                Ok(line)
            } else {
                Err(io::Error::new(io::ErrorKind::InvalidData, "Línea incompleta (falta el salto de línea)"))
            };
        }
        let (part, done) = match chunk[..n].iter().position(|&b| b == b'\n') {
            Some(i) => (&chunk[..i], true),
            None => (&chunk[..n], false),
        };
        line.extend_from_slice(part);
        if line.len() >= MAX_LINE {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("Línea demasiado larga (máx. {MAX_LINE} bytes)")));
        }
        if done {
            return Ok(line);
        }
    }
}

/// Al arrastrar un color la TUI manda ~15 comandos Aura por segundo: se registra uno cada 2 s como mucho.
fn aura_log_throttled(cmd: &Command, now: Instant) -> bool {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    if cmd.persist_slot() != Some(PersistSlot::Aura) {
        return false;
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|t| now.duration_since(t) < Duration::from_secs(2)) {
        return true;
    }
    *last = Some(now);
    false
}

fn handle_client(
    mut stream: UnixStream,
    cfg: &Config,
    last_profile: &Mutex<Option<profile::PlatformProfile>>,
    persisted: &Mutex<PersistedState>,
    kbd_brightness: &AtomicU8,
    active_rule: &AtomicUsize,
) {
    // El accept es secuencial: un cliente lento o que no lee no puede congelar el socket para todos.
    let _ = stream.set_write_timeout(Some(CLIENT_TIMEOUT));
    let who = match peer_cred(&stream) {
        Some((pid, uid)) => format!("uid={uid} pid={pid}"),
        None => "uid=? pid=?".to_string(),
    };
    let line = match read_line_capped(&stream) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("[rogd] {who} petición descartada: {e}");
            if e.kind() == io::ErrorKind::InvalidData {
                let _ = stream.write_all(format!("ERR\n{e}\n").as_bytes());
            }
            return;
        }
    };
    let cmd = match String::from_utf8(line).map_err(|_| "La petición no es UTF-8 válido".to_string()).and_then(|l| Command::parse(&l)) {
        Ok(cmd) => cmd,
        Err(err) => {
            // El error puede citar texto del cliente: va escapado (`{:?}`) y recortado, como `cmd=` abajo.
            eprintln!("[rogd] {who} petición rechazada: {:?}", err.chars().take(120).collect::<String>());
            let _ = stream.write_all(format!("ERR\n{err}\n").as_bytes());
            return;
        }
    };
    // `aura leds` basta por nombre (puede ser larga); `{:?}` escapa control y el recorte acota `power set <attr>`.
    let label = if matches!(cmd, Command::AuraLeds(_)) { "aura leds".to_string() } else { cmd.to_string() };
    if !cmd.is_query() && !aura_log_throttled(&cmd, Instant::now()) {
        eprintln!("[rogd] {who} cmd={:?}", label.chars().take(120).collect::<String>());
    }

    if cmd == Command::Restore {
        let failed = restore_hardware_state(cfg, persisted, kbd_brightness);
        let reply = if failed.is_empty() {
            "OK\nEstado restaurado (batería, curvas y RGB)\n".to_string()
        } else {
            format!("ERR\nRestauración incompleta: {}\n", failed.join("; "))
        };
        let _ = stream.write_all(reply.as_bytes());
        return;
    }

    if cmd == Command::Rules {
        let _ = stream.write_all(format!("OK\n{}\n", rules_report(cfg, active_rule.load(Ordering::Relaxed))).as_bytes());
        return;
    }

    let result = {
        let _hw = hw_lock();
        cmd.execute_with(!fans_auto(persisted))
    };
    let reply = match result {
        Ok(out) => {
            if matches!(cmd, Command::ProfileGet | Command::ProfileNext | Command::ProfileSet(_)) {
                if let Ok(mut guard) = last_profile.lock() {
                    *guard = profile::read_profile().ok();
                }
            }
            if let Some(slot) = cmd.persist_slot() {
                if let Ok(mut st) = persisted.lock() {
                    match slot {
                        PersistSlot::Brightness => st.last_brightness_cmd = Some(cmd.to_string()),
                        PersistSlot::Aura => st.last_aura_cmd = Some(cmd.to_string()),
                        PersistSlot::ChargeLimit => {
                            if let Command::BatteryLimit(v) = cmd {
                                st.charge_limit = Some(v);
                            }
                        }
                        PersistSlot::Fans => st.fans_auto = cmd == Command::FanAuto,
                    }
                    st.save(Path::new(&cfg.state_path));
                }
                if let Command::AuraBrightness(lvl) = cmd {
                    kbd_brightness.store(lvl, Ordering::Relaxed);
                }
            }
            format!("OK\n{out}\n")
        }
        Err(err) => format!("ERR\n{err}\n"),
    };
    let _ = stream.write_all(reply.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn zombie_children() -> usize {
        let me = std::process::id().to_string();
        fs::read_dir("/proc")
            .unwrap()
            .flatten()
            .filter(|e| {
                let stat = fs::read_to_string(e.path().join("stat")).unwrap_or_default();
                let rest = stat.rsplit_once(')').map(|(_, r)| r).unwrap_or("");
                let mut f = rest.split_whitespace();
                f.next() == Some("Z") && f.next() == Some(me.as_str())
            })
            .count()
    }

    #[test]
    fn sim_mode_refuses_production_socket_and_state() {
        assert!(production_paths_in_sim(&Config::default()).is_some());
        let c = Config { socket_path: "/tmp/x.sock".into(), state_path: "/tmp/s.json".into(), ..Config::default() };
        assert!(production_paths_in_sim(&c).is_none());
        assert!(production_paths_in_sim(&Config { socket_path: "/tmp/x.sock".into(), ..Config::default() }).is_some());
    }

    #[test]
    fn rivals_asusd_is_fatal_supergfxd_only_warns() {
        let set = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<HashSet<_>>();
        assert_eq!(rival_check(&set(&["bash"])), (None, None));
        let (f, w) = rival_check(&set(&["asusd", "supergfxd"]));
        assert!(f.unwrap().contains("systemctl disable --now asusd") && w.is_some());
        let (f, w) = rival_check(&set(&["supergfxd"]));
        assert!(f.is_none() && w.is_some());
    }

    #[test]
    fn group_lookup_skips_blank_and_malformed_lines() {
        let g = "\nroot:x:0:\nroto\nwheel:x:1:alice\nrogqa:x:1001:\n";
        assert_eq!(parse_group_gid(g, "rogqa"), Some(1001));
        assert_eq!(parse_group_gid(g, "wheel"), Some(1));
        assert_eq!(parse_group_gid(g, "nadie"), None);
        assert_eq!(parse_group_gid("bad:x:nope:\n", "bad"), None);
    }

    #[test]
    fn silent_client_does_not_block_daemon() {
        let (server, _client) = UnixStream::pair().unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let cfg = Config::default();
            handle_client(
                server,
                &cfg,
                &Mutex::new(None),
                &Mutex::new(PersistedState::default()),
                &AtomicU8::new(2),
                &AtomicUsize::new(NO_RULE),
            );
            tx.send(()).unwrap();
        });
        assert!(rx.recv_timeout(CLIENT_TIMEOUT * 3).is_ok(), "handle_client sigue bloqueado");
    }

    /// Responde a lo que escribe `send` (en otro hilo, para no bloquear con un cuerpo enorme) y devuelve la respuesta.
    fn serve(send: impl FnOnce(&mut UnixStream) + Send + 'static) -> (String, Duration) {
        let (server, mut client) = UnixStream::pair().unwrap();
        let mut writer = client.try_clone().unwrap();
        let w = thread::spawn(move || send(&mut writer));
        let t = Instant::now();
        let cfg = Config::default();
        handle_client(server, &cfg, &Mutex::new(None), &Mutex::new(PersistedState::default()), &AtomicU8::new(2), &AtomicUsize::new(NO_RULE));
        let took = t.elapsed();
        let mut out = Vec::new();
        let _ = client.read_to_end(&mut out); // el cierre con datos sin leer puede dar ECONNRESET tras la respuesta
        drop(client);
        w.join().unwrap();
        (String::from_utf8_lossy(&out).into_owned(), took)
    }

    #[test]
    fn giant_line_is_rejected_without_reading_it_all() {
        let (reply, took) = serve(|c| {
            let block = [b'a'; 64 * 1024];
            // 256 MiB si nadie parase: el daemon debe cortar mucho antes (el write falla al cerrarse el socket).
            for _ in 0..4096 {
                if c.write_all(&block).is_err() {
                    break;
                }
            }
        });
        assert!(reply.starts_with("ERR\nLínea demasiado larga"), "{reply:?}");
        assert!(took < CLIENT_TIMEOUT, "tardó {took:?}");
    }

    #[test]
    fn line_just_under_the_cap_is_parsed() {
        let (reply, _) = serve(|c| {
            let _ = c.write_all(format!("{}\n", "x".repeat(MAX_LINE - 2)).as_bytes());
        });
        assert!(reply.starts_with("ERR\nComando desconocido"), "{reply:?}");
    }

    #[test]
    fn non_utf8_bytes_get_err_not_panic() {
        let (reply, _) = serve(|c| {
            let _ = c.write_all(b"profile set \xff\xfe\n");
        });
        assert_eq!(reply, "ERR\nLa petición no es UTF-8 válido\n");
    }

    #[test]
    fn client_closing_mid_line_gets_no_command_run() {
        let (reply, _) = serve(|c| {
            let _ = c.write_all(b"profile ne");
            let _ = c.shutdown(std::net::Shutdown::Write);
        });
        assert!(reply.starts_with("ERR\nLínea incompleta"), "{reply:?}");
    }

    #[test]
    fn trickling_client_hits_the_total_deadline() {
        let (_, took) = serve(|c| {
            for _ in 0..40 {
                if c.write_all(b"a").is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(150));
            }
        });
        assert!(took < CLIENT_TIMEOUT * 2, "tardó {took:?}");
    }

    #[test]
    fn peer_cred_reports_our_own_ids() {
        use std::os::unix::fs::MetadataExt;
        let (a, _b) = UnixStream::pair().unwrap();
        let uid = fs::metadata("/proc/self").unwrap().uid();
        assert_eq!(peer_cred(&a), Some((std::process::id() as i32, uid)));
    }

    #[test]
    fn custom_action_child_is_reaped() {
        let cfg = Config::default();
        run_action("true", &cfg, &AtomicU8::new(0), &Mutex::new(None), &Mutex::new(PersistedState::default()));
        thread::sleep(Duration::from_millis(500));
        assert_eq!(zombie_children(), 0);
    }
}

#[cfg(test)]
mod fs_tests {
    use super::*;
    use rogd::input::evdev::KEY_PROG4;
    use rogd::sysfs::set_sys_root;
    use std::os::unix::fs::MetadataExt;
    use std::path::PathBuf;
    use std::sync::atomic::AtomicUsize;

    const PROFILE: &str = "/sys/firmware/acpi/platform_profile";
    const CURVE: &str = "/sys/class/hwmon/hwmon5";
    const LIMIT: &str = "/sys/class/power_supply/BAT0/charge_control_end_threshold";

    struct Root(PathBuf);
    impl Root {
        fn new() -> Self {
            static N: AtomicUsize = AtomicUsize::new(0);
            let d = std::env::temp_dir().join(format!("rogd_{}_{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            let _ = fs::remove_dir_all(&d);
            fs::create_dir_all(&d).unwrap();
            set_sys_root(&d);
            Root(d)
        }
        fn p(&self, abs: &str) -> PathBuf {
            self.0.join(abs.trim_start_matches('/'))
        }
        fn w(&self, abs: &str, s: &str) -> &Self {
            fs::create_dir_all(self.p(abs).parent().unwrap()).unwrap();
            fs::write(self.p(abs), s).unwrap();
            self
        }
        fn r(&self, abs: &str) -> String {
            fs::read_to_string(self.p(abs)).unwrap_or_default()
        }
        fn curves(&self) -> &Self {
            self.w(&format!("{CURVE}/name"), "asus_custom_fan_curve\n");
            for ch in 1..=3 {
                self.w(&format!("{CURVE}/pwm{ch}_enable"), "2\n");
            }
            self
        }
    }
    impl Drop for Root {
        fn drop(&mut self) {
            set_sys_root("/");
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn cfg(r: &Root) -> Config {
        Config { state_path: r.p("/state/s.json").to_string_lossy().into(), ..Config::default() }
    }

    fn st() -> Mutex<PersistedState> {
        Mutex::new(PersistedState::default())
    }

    #[test]
    fn persisted_state_roundtrip() {
        let r = Root::new();
        let p = r.p("/a/b/state.json");
        assert!(PersistedState::load(&p).last_aura_cmd.is_none());
        let s = PersistedState { last_brightness_cmd: Some("aura brightness 1".into()), last_aura_cmd: Some("aura color ff0000".into()), ..Default::default() };
        s.save(&p);
        let l = PersistedState::load(&p);
        assert_eq!(l.last_brightness_cmd.as_deref(), Some("aura brightness 1"));
        assert_eq!(l.last_aura_cmd.as_deref(), Some("aura color ff0000"));
        // Sin cambios no se reescribe; la escritura no deja el temporal.
        let before = fs::metadata(&p).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        s.save(&p);
        assert_eq!(fs::metadata(&p).unwrap().modified().unwrap(), before);
        assert!(!r.p("/a/b/state.json.tmp").exists());
        // Un state.json de antes de `charge_limit` se sigue leyendo entero.
        fs::write(&p, r#"{"last_brightness_cmd":null,"last_aura_cmd":"aura color 00ff00"}"#).unwrap();
        let old = PersistedState::load(&p);
        assert_eq!((old.last_aura_cmd.as_deref(), old.charge_limit), (Some("aura color 00ff00"), None));
        r.w("/a/b/state.json", "{roto");
        assert!(PersistedState::load(&p).last_brightness_cmd.is_none());
    }

    #[test]
    fn group_lookup_reads_etc_group() {
        let r = Root::new();
        assert_eq!(lookup_group_gid("wheel"), None);
        r.w("/etc/group", "root:x:0:\nwheel:x:10:alice\n");
        assert_eq!(lookup_group_gid("wheel"), Some(10));
        assert_eq!(lookup_group_gid("root"), Some(0));
        assert_eq!(lookup_group_gid("nobody"), None);
    }

    #[test]
    fn socket_permissions_set_group_and_mode() {
        let r = Root::new();
        let my_gid = fs::metadata(&r.0).unwrap().gid();
        r.w("/etc/group", &format!("mine:x:{my_gid}:\n"));
        r.w("/sock", "");
        fs::set_permissions(r.p("/sock"), fs::Permissions::from_mode(0o644)).unwrap();
        configure_socket_permissions(&r.p("/sock"), "mine");
        let m = fs::metadata(r.p("/sock")).unwrap();
        assert_eq!((m.mode() & 0o777, m.gid()), (0o660, my_gid));
        fs::set_permissions(r.p("/sock"), fs::Permissions::from_mode(0o644)).unwrap();
        configure_socket_permissions(&r.p("/sock"), "missing");
        assert_eq!(fs::metadata(r.p("/sock")).unwrap().mode() & 0o777, 0o660);
    }

    #[test]
    fn aura_commands_are_logged_at_most_every_two_seconds() {
        let aura = Command::parse("aura color 112233").unwrap();
        let t0 = Instant::now() + Duration::from_secs(3600); // lejos de otros tests que comparten el estático
        assert!(!aura_log_throttled(&aura, t0));
        assert!(aura_log_throttled(&aura, t0 + Duration::from_millis(500)));
        assert!(!aura_log_throttled(&Command::parse("profile set quiet").unwrap(), t0 + Duration::from_millis(600)));
        assert!(!aura_log_throttled(&aura, t0 + Duration::from_secs(3)));
    }

    #[test]
    fn stale_socket_is_removed_but_a_live_one_is_kept() {
        let r = Root::new();
        let p = r.p("/run/rogd.sock");
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        assert!(clear_stale_socket(&p).is_ok());
        // Vivo: alguien escucha.
        let listener = UnixListener::bind(&p).unwrap();
        let e = clear_stale_socket(&p).unwrap_err();
        assert!(e.contains("already running"), "{e}");
        assert!(p.exists());
        // Muerto: el archivo quedó pero nadie escucha.
        drop(listener);
        assert!(clear_stale_socket(&p).is_ok());
        assert!(!p.exists());
    }

    #[test]
    fn power_profile_follows_ac_state() {
        let r = Root::new();
        r.curves().w(PROFILE, "balanced\n");
        let c = Config { ac_profile: Some(profile::PlatformProfile::Performance), bat_profile: Some(profile::PlatformProfile::Quiet), ..cfg(&r) };
        let last = Mutex::new(None);
        apply_power_profile(&c, None, &last, &st());
        assert_eq!((r.r(PROFILE), *last.lock().unwrap()), ("balanced\n".into(), None));
        apply_power_profile(&c, Some(true), &last, &st());
        assert_eq!((r.r(PROFILE), *last.lock().unwrap()), ("performance\n".into(), Some(profile::PlatformProfile::Performance)));
        assert_eq!(r.r(&format!("{CURVE}/pwm1_enable")), "1\n");
        apply_power_profile(&c, Some(false), &last, &st());
        assert_eq!((r.r(PROFILE), *last.lock().unwrap()), ("quiet\n".into(), Some(profile::PlatformProfile::Quiet)));
        let none = Config { bat_profile: None, ..c.clone() };
        apply_power_profile(&none, Some(false), &last, &st());
        assert_eq!(r.r(PROFILE), "quiet\n");
        // Con `fan auto` elegido, ni un cambio de cargador ni un restore reactivan las curvas propias.
        let br = AtomicU8::new(0);
        let fans_auto = st();
        assert!(talk("fan auto\n", &c, &last, &fans_auto, &br).starts_with("OK\n"));
        assert!(fans_auto.lock().unwrap().fans_auto);
        assert_eq!(r.r(&format!("{CURVE}/pwm1_enable")), "2\n");
        apply_power_profile(&c, Some(true), &last, &fans_auto);
        assert_eq!(r.r(&format!("{CURVE}/pwm1_enable")), "2\n");
        // La reproducción de la auditoría: `profile next` por el socket tampoco las reactiva.
        assert!(talk("profile next\n", &c, &last, &fans_auto, &br).starts_with("OK\n"));
        assert!(talk("profile set quiet\n", &c, &last, &fans_auto, &br).starts_with("OK\n"));
        assert_eq!(r.r(&format!("{CURVE}/pwm1_enable")), "2\n");
        r.w(&format!("{CURVE}/pwm1_enable"), "1\n");
        restore_hardware_state(&c, &fans_auto, &br);
        assert_eq!(r.r(&format!("{CURVE}/pwm1_enable")), "2\n");
        // Una curva nueva vuelve al control propio.
        assert!(talk("fan set cpu 30:0,40:10,50:20,60:30,70:50,80:70,90:90,95:100\n", &c, &last, &fans_auto, &br).starts_with("OK\n"), "fan set");
        assert!(!fans_auto.lock().unwrap().fans_auto);
        apply_power_profile(&c, Some(false), &last, &fans_auto);
        assert_eq!(r.r(&format!("{CURVE}/pwm1_enable")), "1\n");

        fs::remove_dir_all(r.p("/sys/firmware")).unwrap();
        apply_power_profile(&c, Some(true), &last, &st());
        assert_eq!(*last.lock().unwrap(), Some(profile::PlatformProfile::Quiet));
    }

    #[test]
    fn restore_applies_limit_curves_and_persisted_commands() {
        let r = Root::new();
        r.curves().w(LIMIT, "100\n").w(PROFILE, "balanced\n");
        let br = AtomicU8::new(0);
        restore_hardware_state(&Config { charge_limit: Some(70), ..cfg(&r) }, &st(), &br);
        assert_eq!(r.r(LIMIT), "70\n");
        assert_eq!(r.r(&format!("{CURVE}/pwm3_enable")), "1\n");
        assert_eq!(br.load(Ordering::Relaxed), 0);
        restore_hardware_state(&Config { charge_limit: Some(10), ..cfg(&r) }, &st(), &br);
        assert_eq!(r.r(LIMIT), "70\n");

        // Lo guardado se reaplica si parsea; lo inválido se ignora sin abortar el resto.
        let bad = Mutex::new(PersistedState { last_brightness_cmd: Some("profile set 7".into()), last_aura_cmd: Some("profile set quiet".into()), ..Default::default() });
        restore_hardware_state(&Config { charge_limit: None, ..cfg(&r) }, &bad, &br);
        assert_eq!((br.load(Ordering::Relaxed), r.r(PROFILE)), (0, "quiet\n".into()));
        let ok = Mutex::new(PersistedState { last_brightness_cmd: Some("profile set performance".into()), last_aura_cmd: None, ..Default::default() });
        restore_hardware_state(&cfg(&r), &ok, &br);
        assert_eq!(r.r(PROFILE), "performance\n");
        // Solo `aura brightness N` fija el brillo: antes `battery limit 60` lo dejaba en 3 por su tercer token.
        let ok2 = Mutex::new(PersistedState { last_brightness_cmd: Some("battery limit 60".into()), last_aura_cmd: Some("profile set quiet".into()), ..Default::default() });
        restore_hardware_state(&cfg(&r), &ok2, &br);
        assert_eq!((br.load(Ordering::Relaxed), r.r(LIMIT), r.r(PROFILE)), (0, "60\n".into(), "quiet\n".into()));
    }

    #[test]
    fn saved_state_from_the_lenient_parser_still_restores() {
        let c = |l: &str| saved_command(l).map(|c| c.to_string());
        assert_eq!(c("aura color ff0000 breath med lightbar").as_deref(), Some("aura color ff0000 static med lightbar"));
        assert_eq!(c("aura color FF0000 wave high all sobra").as_deref(), Some("aura color ff0000 wave high all"));
        assert_eq!(c("aura lamparray 00ff00 mucho").as_deref(), Some("aura lamparray 00ff00 255"));
        assert_eq!(c("aura lamparray 00ff00 9 x").as_deref(), Some("aura lamparray 00ff00 9"));
        assert_eq!(c("aura leds 0:ff0000, 4:00ff00").as_deref(), Some("aura leds 0:ff0000"));
        assert_eq!(c("aura brightness 7").as_deref(), Some("aura brightness 3"));
        assert_eq!(c("aura brightness 2 x").as_deref(), Some("aura brightness 2"));
        assert_eq!(c("profile set quiet").as_deref(), Some("profile set quiet"));
        for bad in ["aura color zzz", "aura brightness alto", "aura leds", "aura autonomous talvez", "profile set 7", "", "aura"] {
            assert_eq!(c(bad), None, "{bad}");
        }
    }

    #[test]
    fn cycle_profile_action_respects_firmware() {
        let r = Root::new();
        r.curves().w(PROFILE, "quiet\n");
        let c = cfg(&r);
        let br = AtomicU8::new(0);
        let last = Mutex::new(Some(profile::PlatformProfile::Quiet));
        run_action("cycle_profile", &c, &br, &last, &st());
        assert_eq!((r.r(PROFILE), *last.lock().unwrap()), ("balanced\n".into(), Some(profile::PlatformProfile::Balanced)));
        // El firmware ya cicló (sysfs != último conocido): solo sincroniza.
        r.w(PROFILE, "quiet\n").w(&format!("{CURVE}/pwm1_enable"), "2\n");
        run_action("cycle_profile", &c, &br, &last, &st());
        assert_eq!((r.r(PROFILE), *last.lock().unwrap()), ("quiet\n".into(), Some(profile::PlatformProfile::Quiet)));
        assert_eq!(r.r(&format!("{CURVE}/pwm1_enable")), "1\n");
        // Sin perfil previo conocido siempre cicla.
        let unknown = Mutex::new(None);
        run_action("cycle_profile", &c, &br, &unknown, &st());
        assert_eq!((r.r(PROFILE), *unknown.lock().unwrap()), ("balanced\n".into(), Some(profile::PlatformProfile::Balanced)));
        fs::remove_dir_all(r.p("/sys/firmware")).unwrap();
        // Perfil ilegible tras uno conocido: lo trata como cambio de firmware y olvida el último.
        run_action("cycle_profile", &c, &br, &unknown, &st());
        assert_eq!(*unknown.lock().unwrap(), None);
    }

    #[test]
    fn brightness_and_noop_actions() {
        let r = Root::new();
        let c = cfg(&r);
        let last = Mutex::new(None);
        let s = st();
        for (from, to) in [(0, 1), (2, 3), (3, 0), (255, 0)] {
            let br = AtomicU8::new(from);
            run_action("cycle_brightness", &c, &br, &last, &s);
            assert_eq!(br.load(Ordering::Relaxed), to);
        }
        assert!(s.lock().unwrap().last_brightness_cmd.is_none(), "sin HID no se persiste");
        let br = AtomicU8::new(1);
        for a in ["", "none"] {
            run_action(a, &c, &br, &last, &s);
        }
        assert_eq!(br.load(Ordering::Relaxed), 1);
        assert!(!r.p("/state/s.json").exists());
    }

    #[test]
    fn hotkey_listener_dispatches_m4_m5_presses_only() {
        let r = Root::new();
        let mut raw = Vec::new();
        let mut ev = |t: u16, code: u16, v: i32| {
            raw.extend_from_slice(&[0u8; 16]);
            raw.extend_from_slice(&t.to_ne_bytes());
            raw.extend_from_slice(&code.to_ne_bytes());
            raw.extend_from_slice(&v.to_ne_bytes());
        };
        ev(EV_KEY, KEY_PROG4, 1); // M4
        ev(EV_KEY, KEY_PROG4, 0);
        ev(EV_KEY, KEY_PROG4, 0); // releases: con `value == 1` invertido sumarían de más
        ev(EV_SYN, KEY_PROG4, 1);
        ev(EV_KEY, 202, 2); // repeat M5
        ev(EV_KEY, 202, 1); // M5
        ev(EV_KEY, 30, 1);
        r.w("/ev", "");
        fs::write(r.p("/ev"), raw).unwrap();
        let c = Config { m4_action: "cycle_brightness".into(), m5_action: "cycle_brightness".into(), ..cfg(&r) };
        let br = AtomicU8::new(0);
        let e = run_hotkey_listener(&r.p("/ev"), &c, &br, &Mutex::new(None), &st()).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::UnexpectedEof);
        assert_eq!(br.load(Ordering::Relaxed), 2);
        assert!(run_hotkey_listener(&r.p("/nope"), &c, &br, &Mutex::new(None), &st()).is_err());
    }

    const HWMON: &str = "/sys/class/hwmon/hwmon0/temp1_input";

    /// Config con reglas y perfiles distinguibles: AC=balanced, batería=quiet.
    fn rcfg(r: &Root, rules: &str) -> Config {
        let c = Config::parse(rules).unwrap();
        Config { ac_profile: Some(profile::PlatformProfile::Balanced), bat_profile: Some(profile::PlatformProfile::Quiet), charge_limit: Some(70), rules: c.rules, ..cfg(r) }
    }

    fn engine(c: &Config) -> RuleEngine {
        RuleEngine::new(c.rules.len(), Arc::new(AtomicUsize::new(NO_RULE)))
    }

    fn step(e: &mut RuleEngine, c: &Config, ac: Option<bool>, changed: bool) {
        e.step(c, ac, changed, &Mutex::new(None), &st(), &AtomicU8::new(0));
    }

    const RULES: &str = "[[rule]]\nname = \"juego\"\nprocess = \"steam\"\nactions = [\"profile set performance\"]\n\
                         [[rule]]\nname = \"calor\"\ncpu_temp_above = 95\nactions = [\"profile set quiet\"]\n";

    fn temp(r: &Root, c: u32) {
        r.w("/sys/class/hwmon/hwmon0/name", "k10temp\n").w(HWMON, &format!("{}\n", c * 1000));
    }

    #[test]
    fn last_matching_rule_wins_and_applies_once() {
        let r = Root::new();
        r.curves().w(PROFILE, "balanced\n").w(LIMIT, "100\n");
        temp(&r, 60);
        let c = rcfg(&r, RULES);
        let mut e = engine(&c);
        step(&mut e, &c, Some(true), false);
        assert_eq!((e.active, r.r(PROFILE)), (None, "balanced\n".into()));
        // `steam` exacto: `steamwebhelper` y un directorio no numérico no cuentan.
        r.w("/proc/20/comm", "steamwebhelper\n").w("/proc/self/comm", "steam\n");
        step(&mut e, &c, Some(true), false);
        assert_eq!(e.active, None);
        r.w("/proc/21/comm", "steam\n");
        step(&mut e, &c, Some(true), false);
        assert_eq!((e.active, r.r(PROFILE)), (Some(0), "performance\n".into()));
        assert_eq!(e.shared.load(Ordering::Relaxed), 0);
        // Por flanco: un cambio manual no se pisa en el ciclo siguiente.
        r.w(PROFILE, "balanced\n");
        step(&mut e, &c, Some(true), false);
        assert_eq!(r.r(PROFILE), "balanced\n");
        // Coinciden las dos: gana la última del archivo (`calor`).
        temp(&r, 96);
        step(&mut e, &c, Some(true), false);
        assert_eq!((e.active, r.r(PROFILE)), (Some(1), "quiet\n".into()));
        // Al dejar de ganar ninguna, vuelve el perfil AC y se reaplica el estado guardado (límite de carga).
        assert_eq!(r.r(LIMIT), "100\n");
        std::fs::remove_dir_all(r.p("/proc/21")).unwrap();
        temp(&r, 80);
        step(&mut e, &c, Some(true), false);
        assert_eq!((e.active, r.r(PROFILE), r.r(LIMIT)), (None, "balanced\n".into(), "70\n".into()));
        assert_eq!(e.shared.load(Ordering::Relaxed), NO_RULE);
    }

    #[test]
    fn temperature_rule_has_hysteresis() {
        let r = Root::new();
        r.curves().w(PROFILE, "balanced\n");
        let c = rcfg(&r, RULES);
        let mut e = engine(&c);
        for (t, active) in [(94, None), (95, Some(1)), (92, Some(1)), (89, None), (92, None), (95, Some(1))] {
            temp(&r, t);
            step(&mut e, &c, Some(true), false);
            assert_eq!(e.active, active, "{t} °C");
        }
        // Sin lectura del sensor la regla se apaga.
        std::fs::remove_dir_all(r.p("/sys/class/hwmon/hwmon0")).unwrap();
        step(&mut e, &c, Some(true), false);
        assert_eq!(e.active, None);
    }

    #[test]
    fn ac_condition_and_charger_order() {
        let r = Root::new();
        r.curves().w(PROFILE, "balanced\n").w("/proc/5/comm", "steam\n");
        let c = rcfg(&r, &format!("{RULES}[[rule]]\nname = \"red\"\nac = true\nprocess = \"steam\"\nactions = [\"battery limit 50\", \"profile set performance\"]\n"));
        let mut e = engine(&c);
        // El cargador cambia a la vez que la regla se activa: primero perfil de batería, luego la regla, que gana.
        step(&mut e, &c, Some(false), true);
        assert_eq!((e.active, r.r(PROFILE)), (Some(0), "performance\n".into()));
        // Cambia el cargador con la regla activa: el perfil AC/batería la pisaría, así que se reaplica.
        step(&mut e, &c, Some(true), true);
        assert_eq!((e.active, r.r(PROFILE)), (Some(2), "performance\n".into()));
        // Un fallo en una acción (sin batería) no corta la siguiente ni tumba nada.
        r.w(PROFILE, "balanced\n");
        step(&mut e, &c, Some(true), false);
        assert_eq!(r.r(PROFILE), "balanced\n");
        // La regla se desactiva en el mismo ciclo que el cargador: un solo perfil, el del cargador.
        std::fs::remove_dir_all(r.p("/proc/5")).unwrap();
        step(&mut e, &c, Some(false), true);
        assert_eq!((e.active, r.r(PROFILE)), (None, "quiet\n".into()));
    }

    #[test]
    fn failing_action_does_not_stop_the_next_one() {
        let r = Root::new();
        r.curves().w(PROFILE, "balanced\n").w("/proc/5/comm", "steam\n");
        let c = rcfg(&r, "[[rule]]\nname = \"x\"\nprocess = \"steam\"\nactions = [\"battery limit 50\", \"profile set performance\"]\n");
        step(&mut engine(&c), &c, Some(true), false);
        assert_eq!(r.r(PROFILE), "performance\n");
    }

    #[test]
    fn rules_command_reports_active_rule() {
        let r = Root::new();
        let c = rcfg(&r, RULES);
        let (last, s, br) = (Mutex::new(None), st(), AtomicU8::new(0));
        let ask = |a: usize| talk_with("rules\n", &c, &last, &s, &br, &AtomicUsize::new(a));
        let list = "juego: process=steam -> profile set performance\ncalor: cpu_temp_above=95 hysteresis=5 -> profile set quiet\n";
        assert_eq!(ask(NO_RULE), format!("OK\nactiva: ninguna\n{list}"));
        assert_eq!(ask(1), format!("OK\nactiva: calor\n{list}"));
        let none = rcfg(&r, "");
        assert_eq!(talk("rules\n", &none, &last, &s, &br), "OK\nactiva: ninguna\n");
    }

    fn talk(line: &str, c: &Config, last: &Mutex<Option<profile::PlatformProfile>>, s: &Mutex<PersistedState>, br: &AtomicU8) -> String {
        talk_with(line, c, last, s, br, &AtomicUsize::new(NO_RULE))
    }

    fn talk_with(line: &str, c: &Config, last: &Mutex<Option<profile::PlatformProfile>>, s: &Mutex<PersistedState>, br: &AtomicU8, active: &AtomicUsize) -> String {
        let (server, mut client) = UnixStream::pair().unwrap();
        client.write_all(line.as_bytes()).unwrap();
        client.shutdown(std::net::Shutdown::Write).unwrap();
        handle_client(server, c, last, s, br, active);
        let mut out = String::new();
        std::io::Read::read_to_string(&mut client, &mut out).unwrap();
        out
    }

    #[test]
    fn client_protocol_replies_and_side_effects() {
        let r = Root::new();
        r.curves().w(PROFILE, "balanced\n").w(LIMIT, "80\n");
        let c = Config { charge_limit: Some(75), ..cfg(&r) };
        let last = Mutex::new(None);
        let s = st();
        let br = AtomicU8::new(1);
        assert_eq!(talk("restore\n", &c, &last, &s, &br), "OK\nEstado restaurado (batería, curvas y RGB)\n");
        assert_eq!(r.r(LIMIT), "75\n");
        assert_eq!(talk("profile set quiet\n", &c, &last, &s, &br), "OK\nPerfil aplicado: quiet\n");
        assert_eq!(*last.lock().unwrap(), Some(profile::PlatformProfile::Quiet));
        assert_eq!(talk("profile get\n", &c, &last, &s, &br), "OK\nquiet\n");
        assert_eq!(talk("bogus\n", &c, &last, &s, &br), "ERR\nComando desconocido: 'bogus'\n");
        assert!(talk("aura brightness 2\n", &c, &last, &s, &br).starts_with("ERR\n"));
        assert!(talk("aura color ff0000\n", &c, &last, &s, &br).starts_with("ERR\n"));
        assert_eq!(br.load(Ordering::Relaxed), 1);
        assert!(s.lock().unwrap().last_aura_cmd.is_none());
        assert_eq!(talk("battery limit 66\n", &c, &last, &s, &br), "OK\nLímite de carga ajustado a 66%\n");
        assert_eq!(*last.lock().unwrap(), Some(profile::PlatformProfile::Quiet));
        // El límite pedido en caliente se guarda y sobrevive a `restore` (antes volvía al 75 de la config).
        assert_eq!(s.lock().unwrap().charge_limit, Some(66));
        assert_eq!(talk("restore\n", &c, &last, &s, &br), "OK\nEstado restaurado (batería, curvas y RGB)\n");
        assert_eq!(r.r(LIMIT), "66\n");
        // Un comando guardado que ya no se puede aplicar (aquí no hay HID) hace que restore conteste ERR,
        // para que la unidad de reanudación reintente; lo que no existe en la config no cuenta.
        s.lock().unwrap().last_aura_cmd = Some("aura color ff0000".into());
        let rep = talk("restore\n", &c, &last, &s, &br);
        assert!(rep.starts_with("ERR\nRestauración incompleta: aura color ff0000"), "{rep}");
        assert_eq!(r.r(LIMIT), "66\n");
        s.lock().unwrap().last_aura_cmd = None;
        assert_eq!(talk("", &c, &last, &s, &br), "ERR\nComando vacío\n");
        assert_eq!(talk("aura color ff0000 breath\n", &c, &last, &s, &br), "ERR\nModo Aura inválido 'breath'\n");
        assert_eq!(talk("restore ya\n", &c, &last, &s, &br), "ERR\nSobran argumentos: 'ya'\n");
    }
}
