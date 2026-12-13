use std::fs::File;
use std::path::Path;
use std::sync::mpsc;
use std::thread;

use rog_g614::hid::aura::{probe_lamparray, probe_lamparray_leds};
use rog_g614::hid::raw::discover_asus_hid;
use rog_g614::input::evdev::{discover_asus_inputs, read_event, EV_KEY};
use rog_g614::config::Config;
use rog_g614::protocol::{client, format_status, Command, DEFAULT_SOCKET};
use rog_g614::sysfs::{set_process_root, sys_path, take_opt};
use rog_g614::{doctor, migrate};

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // Globales de prueba: `--sys-root` redirige /sys, /dev, /proc y /etc; `--socket` evita el socket de producción.
    let (sys_root, socket_opt) = match (take_opt(&mut args, "--sys-root"), take_opt(&mut args, "--socket")) {
        (Ok(r), Ok(s)) => (r, s),
        (Err(e), _) | (_, Err(e)) => {
            eprintln!("Error: {e}");
            std::process::exit(2);
        }
    };
    if let Some(r) = &sys_root {
        if let Err(e) = set_process_root(r) {
            eprintln!("Error: {e}");
            std::process::exit(2);
        }
    }
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" || args[0] == "help" {
        print_help();
        return;
    }

    match args[0].as_str() {
        "tui" => {
            if let Err(e) = rog_g614::tui::run_tui() {
                eprintln!("Error en TUI: {e}");
                std::process::exit(1);
            }
            return;
        }
        "status" => {
            print!("{}", format_status());
            return;
        }
        // Solo lectura de sysfs: no necesita daemon ni root.
        "caps" => {
            print!("{}", rog_g614::caps::Capabilities::detect().to_text());
            return;
        }
        "doctor" => {
            let cfg = config_arg(&args[1..]);
            let socket = socket_opt.clone().unwrap_or_else(|| {
                Config::load(sys_path(&cfg)).map_or_else(|_| DEFAULT_SOCKET.to_string(), |c| c.socket_path)
            });
            let (text, code) = doctor::report(&doctor::run(&socket));
            print!("{text}");
            std::process::exit(code);
        }
        "migrate-asusctl" => {
            let write = args[1..].iter().any(|a| a == "--write");
            match migrate::run(&config_arg(&args[1..]), write) {
                Ok(rep) => print!("{rep}"),
                Err(e) => {
                    eprintln!("Error: {e}");
                    std::process::exit(1);
                }
            }
            return;
        }
        "probe" => {
            match take_opt(&mut args, "--dump") {
                Ok(Some(dir)) => run_dump(&dir),
                Ok(None) => run_probe(),
                Err(e) => {
                    eprintln!("Error: {e}");
                    std::process::exit(2);
                }
            }
            return;
        }
        "keys-debug" => {
            run_keys_debug();
            return;
        }
        _ => {}
    }

    let cmd = Command::parse(&args.join(" ")).unwrap_or_else(|err| {
        eprintln!("Error: {err}");
        std::process::exit(1);
    });

    // Intentar primero hablar con el daemon `rog-g614d` por Unix socket.
    // Con `--socket` se usa tal cual; con solo `--sys-root` el socket por defecto cae bajo la raíz falsa, nunca el real.
    let conn = socket_opt.as_deref().map_or_else(client::connect, |p| client::connect_to(Path::new(p)));
    if let Ok(stream) = conn {
        // Ya conectado, un fallo de transporte no se reintenta en directo: el daemon pudo haberlo aplicado
        // (p. ej. `profile next` ciclaría dos veces).
        match client::request(stream, &cmd) {
            Ok(Ok(body)) => println!("{body}"),
            Ok(Err(body)) => {
                eprintln!("Error: {body}");
                std::process::exit(1);
            }
            Err(e) => {
                eprintln!("Error hablando con el daemon: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    // Fallback directo (útil al probar con `sudo rogctl ...` sin daemon corriendo).
    match cmd.execute() {
        Ok(out) => println!("{out}"),
        Err(err) => {
            eprintln!("Error: {err}");
            eprintln!("(Si recibes 'Permission denied', inicia el servicio rog-g614d o ejecuta con sudo)");
            std::process::exit(1);
        }
    }
}

/// Valor de `--config <ruta>` o la ruta por defecto del daemon.
fn config_arg(args: &[String]) -> String {
    args.windows(2).find(|w| w[0] == "--config").map_or_else(|| migrate::DEFAULT_CONFIG.to_string(), |w| w[1].clone())
}

fn run_dump(dir: &str) {
    match rog_g614::probe::dump(Path::new(dir)) {
        Ok(r) => println!("Volcado en {dir}: {} archivos copiados, {} omitidos (ilegibles, grandes o no texto).", r.copied, r.skipped),
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
    }
}

fn run_probe() {
    println!("=== Diagnóstico HID ASUS N-KEY ===");
    let hids = discover_asus_hid();
    for h in &hids {
        println!(
            "  {:?} -> {} (sysfs={}, desc={} bytes)",
            h.role,
            h.hidraw_path.display(),
            h.sysfs_id,
            h.descriptor_len
        );
    }
    match probe_lamparray() {
        Ok(info) => {
            println!("  LampArray OK: {} LEDs físicos detectados", info.lamp_count);
            let hex: Vec<String> = info.raw_prefix.iter().map(|b| format!("{b:02x}")).collect();
            println!("  LampArrayAttributesReport: {}", hex.join(" "));
            if let Ok(leds) = probe_lamparray_leds(info.lamp_count) {
                for l in leds {
                    println!(
                        "    LED #{}: pos=({:.1}, {:.1}, {:.1}) mm  purpose=0x{:x}",
                        l.id, l.x_mm, l.y_mm, l.z_mm, l.purpose
                    );
                }
            }
        }
        Err(e) => {
            println!("  LampArray probe falló: {e} (requiere root/sudo para abrir /dev/hidraw*)");
        }
    }

    println!("\n=== Dispositivos de entrada ASUS (evdev) ===");
    for dev in discover_asus_inputs() {
        println!(
            "  {} | kbd={} | {}:{} | {}",
            dev.event_path.display(),
            dev.is_keyboard,
            dev.vendor,
            dev.product,
            dev.name
        );
    }
}

fn run_keys_debug() {
    let devs = discover_asus_inputs();
    if devs.is_empty() {
        eprintln!("No se encontraron dispositivos de entrada ASUS.");
        std::process::exit(1);
    }
    println!("Escuchando eventos EV_KEY en {} dispositivos ASUS.", devs.len());
    println!("Pulsa M4, M5, tecla ROG y Copilot (Ctrl+C para salir):\n");

    let (tx, rx) = mpsc::channel::<String>();
    let mut opened = 0;
    for dev in devs {
        let tx_c = tx.clone();
        match File::open(&dev.event_path) {
            Ok(mut file) => {
                opened += 1;
                let label = format!("{} ({})", dev.event_path.display(), dev.name);
                thread::spawn(move || loop {
                    match read_event(&mut file) {
                        Ok(ev) if ev.type_ == EV_KEY => {
                            let state = match ev.value {
                                0 => "UP",
                                1 => "DOWN",
                                2 => "REPEAT",
                                _ => "?",
                            };
                            let _ = tx_c.send(format!(
                                "[{label}] code={:<4} ({state})",
                                ev.code
                            ));
                        }
                        Ok(_) => {}
                        Err(_) => break,
                    }
                });
            }
            Err(e) => {
                eprintln!("No se pudo abrir {}: {e}", dev.event_path.display());
            }
        }
    }

    if opened == 0 {
        eprintln!("Ningún dispositivo abierto. Ejecuta con: sudo rogctl keys-debug");
        std::process::exit(1);
    }
    drop(tx);
    for msg in rx {
        println!("{msg}");
    }
}

fn print_help() {
    println!(
        "rogctl — Control de portátiles ASUS ROG/TUF (referencia: ROG Strix G16 G614PR)

USO:
  rogctl status                              Muestra estado completo (fans, temps, PPT/TGP, batería, HID)
  rogctl caps                                Lista qué controla este equipo (perfiles, ventiladores, Aura…)
  rogctl doctor [--config <ruta>]            Diagnóstico local (kernel, asus-armoury, uinput, asusd, socket); sale 1 si hay FALLO
  rogctl migrate-asusctl [--write] [--config <ruta>]
                                             Propone tu config desde /etc/asusd/*.ron y muestra el diff (--write guarda con .bak)
  rogctl probe                               Inspecciona interfaces HID (Aura + LampArray) y nodos evdev
  rogctl probe --dump <dir>                  Copia a <dir> un volcado sin seriales, usable como --sys-root (dir nuevo o vacío)
  rogctl keys-debug                          Captura en vivo keycodes de M4, M5, ROG y Copilot (requiere sudo)

  rogctl profile [get|next|set <quiet|balanced|performance>]
  rogctl battery limit <40..100>
  rogctl power set <atributo> <valor>        Atributos de asus-armoury que liste `rogctl caps` (ppt_pl1_spl, nv_tgp…)
  rogctl mux [status|set <dedicated|hybrid>]
  rogctl fan auto
  rogctl fan set <cpu|gpu|mid> <t1:p1,...,t8:p8>

  rogctl aura brightness <0..3>              Brillo teclado directo por HID 0x5a
  rogctl aura color <RRGGBB> [static|breathe|cycle|wave|pulse] [low|med|high] [all|key1..key4|lightbar]
  rogctl aura lamparray <RRGGBB> [0..255]    Color sólido vía HID LampArray (0x59)
  rogctl aura leds <id:RRGGBB,...>           Color por LED (hasta 8) vía HID LampArray
  rogctl aura autonomous <on|off>            Cambia LampArray AutonomousMode (on=Aura 0x5d, off=host)

  rogctl restore                             Reaplica límite de carga, curvas y RGB guardados (requiere el daemon)
  rogctl rules                               Regla automática activa y lista de reglas (requiere el daemon)

OPCIONES GLOBALES (solo para pruebas, antes o después del subcomando):
  --sys-root <dir>                           Usa <dir> como raíz de /sys, /dev, /proc y /etc (hardware simulado)
  --socket <ruta>                            Habla con el daemon en ese socket (sin esto y con --sys-root: <dir>/run/rog-g614d.sock)"
    );
}
