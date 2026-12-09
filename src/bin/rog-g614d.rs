use std::ffi::CString;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use rog_g614::config::Config;
use rog_g614::hid::aura::{set_aura_effect, set_kbd_brightness, AuraMode, AuraSpeed, AuraZone, Rgb};
use rog_g614::input::evdev::{
    discover_asus_inputs, grab_device, read_event, VirtualKeyboard, EV_KEY, EV_SYN, SYN_REPORT,
};
use rog_g614::input::mapper::CopilotMapper;
use rog_g614::protocol::execute_command;
use rog_g614::sysfs::{battery, fans, profile};

const CLIENT_TIMEOUT: Duration = Duration::from_secs(2);

extern "C" {
    fn chown(path: *const i8, owner: u32, group: u32) -> i32;
}

/// Estado RGB/brillo persistido entre reinicios y suspensiones (`/var/lib/rog-g614/state.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PersistedState {
    last_brightness_cmd: Option<String>,
    last_aura_cmd: Option<String>,
}

impl PersistedState {
    fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn save(&self, path: &Path) {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cfg_path = args
        .windows(2)
        .find(|w| w[0] == "--config")
        .map(|w| w[1].as_str())
        .unwrap_or("/etc/rog-g614/config.toml");

    let cfg = Arc::new(Config::load(cfg_path));
    eprintln!("[rog-g614d] Iniciando daemon (config: {cfg_path})");

    let persisted = Arc::new(Mutex::new(PersistedState::load(Path::new(&cfg.state_path))));
    let last_profile = Arc::new(Mutex::new(profile::read_profile().ok()));
    let kbd_brightness = Arc::new(AtomicU8::new(cfg.initial_kbd_brightness.unwrap_or(2)));

    // 1. Aplicar ajustes iniciales + restaurar último estado RGB/brillo guardado.
    apply_power_profile(&cfg, battery::is_ac_online(), &last_profile);
    restore_hardware_state(&cfg, &persisted, &kbd_brightness);

    // 2. Hilo watcher AC/Batería (solo escribe cuando cambia el estado real).
    {
        let cfg_ac = Arc::clone(&cfg);
        let lp_ac = Arc::clone(&last_profile);
        thread::spawn(move || {
            let mut last = battery::is_ac_online();
            loop {
                thread::sleep(Duration::from_secs(3));
                let now = battery::is_ac_online();
                if now != last {
                    last = now;
                    apply_power_profile(&cfg_ac, now, &lp_ac);
                }
            }
        });
    }

    // 3. Supervisor de remapeo Copilot -> RightCtrl (reconecta solo tras suspensión/re-enumeración USB).
    if cfg.remap_copilot_to_rctrl {
        thread::spawn(move || loop {
            if let Some(kbd) = discover_asus_inputs().into_iter().find(|d| d.is_keyboard) {
                if let Err(e) = run_copilot_remapper(&kbd.event_path) {
                    eprintln!(
                        "[rog-g614d] Remapper Copilot desconectado en {}: {e} (reintentando en 2s)",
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
                    let mut guard = active_paths.lock().unwrap();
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
                            eprintln!("[rog-g614d] Hotkey listener desconectado en {}: {e}", path.display());
                        }
                        if let Ok(mut guard) = act_c.lock() {
                            guard.retain(|x| x != &p_str);
                        }
                    });
                }
            }
            thread::sleep(Duration::from_secs(3));
        });
    }

    // 5. Servidor Unix socket seguro (0660 root:<socket_group>).
    let sock_path = Path::new(&cfg.socket_path);
    if sock_path.exists() {
        let _ = fs::remove_file(sock_path);
    }
    let listener = UnixListener::bind(sock_path).unwrap_or_else(|e| {
        eprintln!("[rog-g614d] Error fatal al crear socket {}: {e}", sock_path.display());
        std::process::exit(1);
    });
    configure_socket_permissions(sock_path, &cfg.socket_group);
    eprintln!("[rog-g614d] Escuchando en {}", sock_path.display());

    for stream in listener.incoming() {
        match stream {
            Ok(s) => handle_client(s, &cfg, &last_profile, &persisted, &kbd_brightness),
            Err(e) => eprintln!("[rog-g614d] Error aceptando conexión: {e}"),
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
                eprintln!("[rog-g614d] Socket asegurado: 0660 grupo '{group_name}' (gid={gid})");
                return;
            }
        }
    }
    eprintln!("[rog-g614d] Aviso: grupo '{group_name}' no encontrado, usando 0660 root:root");
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o660));
}

fn lookup_group_gid(group_name: &str) -> Option<u32> {
    parse_group_gid(&fs::read_to_string("/etc/group").ok()?, group_name)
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

fn restore_hardware_state(
    cfg: &Config,
    persisted: &Mutex<PersistedState>,
    kbd_brightness: &AtomicU8,
) {
    if let Some(limit) = cfg.charge_limit {
        if let Err(e) = battery::set_charge_limit(limit) {
            eprintln!("[rog-g614d] Aviso: no se pudo aplicar charge_limit={limit}: {e}");
        }
    }
    let _ = fans::enable_custom_curves();

    let state = persisted.lock().map(|g| g.clone()).unwrap_or_default();

    if let Some(ref br_cmd) = state.last_brightness_cmd {
        let tokens: Vec<String> = br_cmd.split_whitespace().map(String::from).collect();
        if let Ok(_) = execute_command(&tokens) {
            if let Some(lvl) = tokens.get(2).and_then(|s| s.parse::<u8>().ok()) {
                kbd_brightness.store(lvl.min(3), Ordering::Relaxed);
            }
        }
    } else if let Some(lvl) = cfg.initial_kbd_brightness {
        let _ = set_kbd_brightness(lvl);
    }

    if let Some(ref aura_cmd) = state.last_aura_cmd {
        let tokens: Vec<String> = aura_cmd.split_whitespace().map(String::from).collect();
        let _ = execute_command(&tokens);
    } else if let Some(ref hex) = cfg.initial_aura_color {
        if let Ok(rgb) = Rgb::from_hex(hex) {
            let mode = AuraMode::from_str(&cfg.initial_aura_mode).unwrap_or(AuraMode::Static);
            let _ = set_aura_effect(
                AuraZone::All,
                mode,
                rgb,
                Rgb { r: 0, g: 0, b: 0 },
                AuraSpeed::Med,
            );
        }
    }
}

fn apply_power_profile(
    cfg: &Config,
    ac_online: Option<bool>,
    last_profile: &Mutex<Option<profile::PlatformProfile>>,
) {
    let target = match ac_online {
        Some(true) => cfg.ac_profile,
        Some(false) => cfg.bat_profile,
        None => None,
    };
    if let Some(p) = target {
        if let Err(e) = profile::set_profile(p) {
            eprintln!("[rog-g614d] Aviso: no se pudo aplicar perfil {}: {e}", p.as_str());
        } else {
            let _ = fans::enable_custom_curves();
            if let Ok(mut guard) = last_profile.lock() {
                *guard = Some(p);
            }
            eprintln!("[rog-g614d] Perfil automático aplicado: {}", p.as_str());
        }
    }
}

fn run_copilot_remapper(path: &Path) -> std::io::Result<()> {
    let mut file = File::open(path)?;
    let mut vkbd = VirtualKeyboard::create("ROG G614PR Virtual Keyboard")?;
    thread::sleep(Duration::from_millis(150));
    grab_device(&file, true)?;
    eprintln!("[rog-g614d] Remapeo Copilot -> RightCtrl activo en {}", path.display());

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
            eprintln!("[rog-g614d] Tecla M4 detectada (code={}) -> {}", ev.code, cfg.m4_action);
            run_action(&cfg.m4_action, cfg, brightness, last_profile, persisted);
        } else if cfg.m5_keycodes.contains(&ev.code) {
            eprintln!("[rog-g614d] Tecla M5 detectada (code={}) -> {}", ev.code, cfg.m5_action);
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
    match action {
        "cycle_profile" => {
            let before = last_profile.lock().ok().and_then(|g| *g);
            thread::sleep(Duration::from_millis(80));
            let current = profile::read_profile().ok();
            if before.is_some() && current != before {
                let _ = fans::enable_custom_curves();
                if let Ok(mut guard) = last_profile.lock() {
                    *guard = current;
                }
                if let Some(p) = current {
                    eprintln!("[rog-g614d] Perfil ya ciclado por firmware a {}", p.as_str());
                }
                return;
            }
            match profile::cycle_profile() {
                Ok(p) => {
                    let _ = fans::enable_custom_curves();
                    if let Ok(mut guard) = last_profile.lock() {
                        *guard = Some(p);
                    }
                    eprintln!("[rog-g614d] Perfil ciclado a {}", p.as_str());
                }
                Err(e) => eprintln!("[rog-g614d] Error ciclando perfil: {e}"),
            }
        }
        "cycle_brightness" => {
            let cur = brightness.load(Ordering::Relaxed);
            let next = (cur + 1) % 4;
            brightness.store(next, Ordering::Relaxed);
            if let Err(e) = set_kbd_brightness(next) {
                eprintln!("[rog-g614d] Error ajustando brillo teclado: {e}");
            } else {
                if let Ok(mut st) = persisted.lock() {
                    st.last_brightness_cmd = Some(format!("aura brightness {next}"));
                    st.save(Path::new(&cfg.state_path));
                }
                eprintln!("[rog-g614d] Brillo teclado ciclado a {next}/3");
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

fn handle_client(
    mut stream: UnixStream,
    cfg: &Config,
    last_profile: &Mutex<Option<profile::PlatformProfile>>,
    persisted: &Mutex<PersistedState>,
    kbd_brightness: &AtomicU8,
) {
    // El accept es secuencial: un cliente que no envía `\n` congelaría el socket para todos.
    let _ = stream.set_read_timeout(Some(CLIENT_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CLIENT_TIMEOUT));
    let mut line = String::new();
    let mut reader = BufReader::new(&stream);
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let trimmed = line.trim();
    let tokens: Vec<String> = trimmed.split_whitespace().map(String::from).collect();

    if tokens.first().map(String::as_str) == Some("restore") {
        restore_hardware_state(cfg, persisted, kbd_brightness);
        let _ = stream.write_all(b"OK\nEstado restaurado (bater\xc3\xada, curvas y RGB)\n");
        return;
    }

    let reply = match execute_command(&tokens) {
        Ok(out) => {
            match tokens.first().map(String::as_str) {
                Some("profile") => {
                    if let Ok(mut guard) = last_profile.lock() {
                        *guard = profile::read_profile().ok();
                    }
                }
                Some("aura") => {
                    if let Ok(mut st) = persisted.lock() {
                        match tokens.get(1).map(String::as_str) {
                            Some("brightness") => {
                                st.last_brightness_cmd = Some(trimmed.to_string());
                                if let Some(lvl) = tokens.get(2).and_then(|s| s.parse::<u8>().ok()) {
                                    kbd_brightness.store(lvl.min(3), Ordering::Relaxed);
                                }
                                st.save(Path::new(&cfg.state_path));
                            }
                            Some("color" | "lamparray" | "leds") => {
                                st.last_aura_cmd = Some(trimmed.to_string());
                                st.save(Path::new(&cfg.state_path));
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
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
            );
            tx.send(()).unwrap();
        });
        assert!(rx.recv_timeout(CLIENT_TIMEOUT * 3).is_ok(), "handle_client sigue bloqueado");
    }

    #[test]
    fn custom_action_child_is_reaped() {
        let cfg = Config::default();
        run_action("true", &cfg, &AtomicU8::new(0), &Mutex::new(None), &Mutex::new(PersistedState::default()));
        thread::sleep(Duration::from_millis(500));
        assert_eq!(zombie_children(), 0);
    }
}
