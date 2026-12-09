use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use rog_g614::hid::aura::{probe_lamparray, probe_lamparray_leds};
use rog_g614::hid::raw::discover_asus_hid;
use rog_g614::input::evdev::{discover_asus_inputs, read_event, EV_KEY};
use rog_g614::protocol::{execute_command, format_status, DEFAULT_SOCKET};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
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
        "probe" => {
            run_probe();
            return;
        }
        "keys-debug" => {
            run_keys_debug();
            return;
        }
        _ => {}
    }

    // Intentar primero hablar con el daemon `rog-g614d` por Unix socket.
    if let Ok(mut stream) = UnixStream::connect(DEFAULT_SOCKET) {
        // Sin timeout, un daemon ocupado o colgado dejaba a rogctl (y al hook de resume) esperando para siempre.
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let cmd_line = format!("{}\n", args.join(" "));
        if stream.write_all(cmd_line.as_bytes()).is_ok() {
            let mut resp = String::new();
            if stream.read_to_string(&mut resp).is_ok() {
                if let Some(body) = resp.strip_prefix("OK\n") {
                    print!("{body}");
                    return;
                }
                if let Some(body) = resp.strip_prefix("ERR\n") {
                    eprint!("Error: {body}");
                    std::process::exit(1);
                }
            }
        }
    }

    // Fallback directo (útil al probar con `sudo rogctl ...` sin daemon corriendo).
    match execute_command(&args) {
        Ok(out) => println!("{out}"),
        Err(err) => {
            eprintln!("Error: {err}");
            eprintln!("(Si recibes 'Permission denied', inicia el servicio rog-g614d o ejecuta con sudo)");
            std::process::exit(1);
        }
    }
}

fn run_probe() {
    println!("=== Diagnóstico HID 0b05:19b6 ===");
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
        "rogctl — Controlador propio para ASUS ROG Strix G16 (G614PR)

USO:
  rogctl status                              Muestra estado completo (fans, temps, PPT/TGP, batería, HID)
  rogctl probe                               Inspecciona interfaces HID (Aura + LampArray) y nodos evdev
  rogctl keys-debug                          Captura en vivo keycodes de M4, M5, ROG y Copilot (requiere sudo)

  rogctl profile [get|next|set <quiet|balanced|performance>]
  rogctl battery limit <40..100>
  rogctl power set <atributo> <valor>        (ppt_pl1_spl, ppt_pl2_sppt, ppt_pl3_fppt, nv_tgp, nv_dynamic_boost, nv_temp_target, panel_overdrive, boot_sound)
  rogctl mux [status|set <dedicated|hybrid>]
  rogctl fan auto
  rogctl fan set <cpu|gpu|mid> <t1:p1,...,t8:p8>

  rogctl aura brightness <0..3>              Brillo teclado directo por HID 0x5a
  rogctl aura color <RRGGBB> [static|breathe|cycle|wave|pulse] [low|med|high] [all|key1..key4|lightbar]
  rogctl aura lamparray <RRGGBB> [0..255]    Color sólido vía HID LampArray (0x59)
  rogctl aura autonomous <on|off>            Cambia LampArray AutonomousMode (on=Aura 0x5d, off=host)"
    );
}
