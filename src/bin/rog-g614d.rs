use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use rog_g614::config::Config;
use rog_g614::hid::aura::{set_aura_effect, set_kbd_brightness, AuraMode, AuraSpeed, AuraZone, Rgb};
use rog_g614::input::evdev::{
    discover_asus_inputs, grab_device, read_event, VirtualKeyboard, EV_KEY, EV_SYN, SYN_REPORT,
};
use rog_g614::input::mapper::CopilotMapper;
use rog_g614::protocol::execute_command;
use rog_g614::sysfs::{battery, fans, profile};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cfg_path = args
        .windows(2)
        .find(|w| w[0] == "--config")
        .map(|w| w[1].as_str())
        .unwrap_or("/etc/rog-g614/config.toml");

    let cfg = Arc::new(Config::load(cfg_path));
    eprintln!("[rog-g614d] Iniciando daemon (config: {cfg_path})");

    // 1. Aplicar ajustes iniciales de forma segura (sin abortar si algún nodo falla).
    if let Some(limit) = cfg.charge_limit {
        if let Err(e) = battery::set_charge_limit(limit) {
            eprintln!("[rog-g614d] Aviso: no se pudo aplicar charge_limit={limit}: {e}");
        }
    }
    let last_profile = Arc::new(Mutex::new(profile::read_profile().ok()));
    apply_power_profile(&cfg, battery::is_ac_online(), &last_profile);

    let kbd_brightness = Arc::new(AtomicU8::new(cfg.initial_kbd_brightness.unwrap_or(2)));
    if let Some(lvl) = cfg.initial_kbd_brightness {
        if let Err(e) = set_kbd_brightness(lvl) {
            eprintln!("[rog-g614d] Aviso: brillo teclado inicial falló: {e}");
        }
    }
    if let Some(ref hex) = cfg.initial_aura_color {
        if let Ok(rgb) = Rgb::from_hex(hex) {
            let mode = AuraMode::from_str(&cfg.initial_aura_mode).unwrap_or(AuraMode::Static);
            if let Err(e) = set_aura_effect(
                AuraZone::All,
                mode,
                rgb,
                Rgb { r: 0, g: 0, b: 0 },
                AuraSpeed::Med,
            ) {
                eprintln!("[rog-g614d] Aviso: Aura inicial falló: {e}");
            }
        }
    }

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

    // 3. Hilos evdev: remapeo Copilot -> RCtrl y listener de teclas M4/M5.
    let inputs = discover_asus_inputs();
    for dev in inputs {
        if dev.is_keyboard && cfg.remap_copilot_to_rctrl {
            let path = dev.event_path.clone();
            thread::spawn(move || {
                if let Err(e) = run_copilot_remapper(&path) {
                    eprintln!("[rog-g614d] Remapper Copilot detenido en {}: {e}", path.display());
                }
            });
        } else if !dev.is_keyboard {
            let path = dev.event_path.clone();
            let cfg_hk = Arc::clone(&cfg);
            let br = Arc::clone(&kbd_brightness);
            let lp_hk = Arc::clone(&last_profile);
            thread::spawn(move || {
                if let Err(e) = run_hotkey_listener(&path, &cfg_hk, &br, &lp_hk) {
                    eprintln!("[rog-g614d] Hotkey listener detenido en {}: {e}", path.display());
                }
            });
        }
    }

    // 4. Servidor Unix socket para `rogctl`.
    let sock_path = Path::new(&cfg.socket_path);
    if sock_path.exists() {
        let _ = fs::remove_file(sock_path);
    }
    let listener = UnixListener::bind(sock_path).unwrap_or_else(|e| {
        eprintln!("[rog-g614d] Error fatal al crear socket {}: {e}", sock_path.display());
        std::process::exit(1);
    });
    // Permitir que el usuario local use `rogctl` sin sudo.
    let _ = fs::set_permissions(sock_path, fs::Permissions::from_mode(0o666));
    eprintln!("[rog-g614d] Escuchando en {}", sock_path.display());

    for stream in listener.incoming() {
        match stream {
            Ok(s) => handle_client(s, &last_profile),
            Err(e) => eprintln!("[rog-g614d] Error aceptando conexión: {e}"),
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
    // Esperar brevemente para que udev registre el teclado virtual antes de hacer grab.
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
) -> std::io::Result<()> {
    let mut file = File::open(path)?;
    loop {
        let ev = read_event(&mut file)?;
        if ev.type_ != EV_KEY || ev.value != 1 {
            continue;
        }
        if cfg.m4_keycodes.contains(&ev.code) {
            eprintln!("[rog-g614d] Tecla M4 detectada (code={}) -> {}", ev.code, cfg.m4_action);
            run_action(&cfg.m4_action, brightness, last_profile);
        } else if cfg.m5_keycodes.contains(&ev.code) {
            eprintln!("[rog-g614d] Tecla M5 detectada (code={}) -> {}", ev.code, cfg.m5_action);
            run_action(&cfg.m5_action, brightness, last_profile);
        }
    }
}

fn run_action(
    action: &str,
    brightness: &AtomicU8,
    last_profile: &Mutex<Option<profile::PlatformProfile>>,
) {
    match action {
        "cycle_profile" => {
            // Breve pausa para comprobar si el firmware/asus-nb-wmi ya cicló el perfil por su cuenta.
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
                eprintln!("[rog-g614d] Brillo teclado ciclado a {next}/3");
            }
        }
        "" | "none" => {}
        cmd => {
            let _ = std::process::Command::new("sh").arg("-c").arg(cmd).spawn();
        }
    }
}

fn handle_client(mut stream: UnixStream, last_profile: &Mutex<Option<profile::PlatformProfile>>) {
    let mut line = String::new();
    let mut reader = BufReader::new(&stream);
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let tokens: Vec<String> = line.split_whitespace().map(String::from).collect();
    let reply = match execute_command(&tokens) {
        Ok(out) => {
            if tokens.first().map(String::as_str) == Some("profile") {
                if let Ok(mut guard) = last_profile.lock() {
                    *guard = profile::read_profile().ok();
                }
            }
            format!("OK\n{out}\n")
        }
        Err(err) => format!("ERR\n{err}\n"),
    };
    let _ = stream.write_all(reply.as_bytes());
}
