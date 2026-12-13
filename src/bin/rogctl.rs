use std::fs::File;
use std::path::Path;
use std::sync::mpsc;
use std::thread;

use rogd::hid::aura::{probe_lamparray, probe_lamparray_leds};
use rogd::hid::raw::discover_asus_hid;
use rogd::input::evdev::{discover_asus_inputs, read_event, EV_KEY};
use rogd::config::Config;
use rogd::protocol::{client, format_status, Command, DEFAULT_SOCKET};
use rogd::sysfs::{set_process_root, sys_path, take_opt};
use rogd::{doctor, migrate};

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // Test globals: `--sys-root` redirects /sys, /dev, /proc and /etc; `--socket` avoids the production socket.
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
            if let Err(e) = rogd::tui::run_tui() {
                eprintln!("TUI error: {e}");
                std::process::exit(1);
            }
            return;
        }
        "status" => {
            print!("{}", format_status());
            return;
        }
        // Read-only sysfs access: needs neither the daemon nor root.
        "caps" => {
            print!("{}", rogd::caps::Capabilities::detect().to_text());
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

    // Try the `rogd` daemon over its Unix socket first.
    // `--socket` is used as given; with only `--sys-root` the default socket falls under the fake root, never the real one.
    let conn = socket_opt.as_deref().map_or_else(client::connect, |p| client::connect_to(Path::new(p)));
    if let Ok(stream) = conn {
        // Once connected, a transport failure is not retried directly: the daemon may have applied it
        // (e.g. `profile next` would cycle twice).
        match client::request(stream, &cmd) {
            Ok(Ok(body)) => println!("{body}"),
            Ok(Err(body)) => {
                eprintln!("Error: {body}");
                std::process::exit(1);
            }
            Err(e) => {
                eprintln!("Error talking to the daemon: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    // Direct fallback (useful when testing with `sudo rogctl ...` without a running daemon).
    match cmd.execute() {
        Ok(out) => println!("{out}"),
        Err(err) => {
            eprintln!("Error: {err}");
            eprintln!("(If you get 'Permission denied', start the rogd service or run with sudo)");
            std::process::exit(1);
        }
    }
}

/// Value of `--config <path>` or the daemon's default path.
fn config_arg(args: &[String]) -> String {
    args.windows(2).find(|w| w[0] == "--config").map_or_else(|| migrate::DEFAULT_CONFIG.to_string(), |w| w[1].clone())
}

fn run_dump(dir: &str) {
    match rogd::probe::dump(Path::new(dir)) {
        Ok(r) => println!("Dump in {dir}: {} files copied, {} skipped (unreadable, large or non-text).", r.copied, r.skipped),
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
    }
}

fn run_probe() {
    println!("=== ASUS N-KEY HID diagnostics ===");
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
            println!("  LampArray OK: {} physical LEDs detected", info.lamp_count);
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
            println!("  LampArray probe failed: {e} (needs root/sudo to open /dev/hidraw*)");
        }
    }

    println!("\n=== ASUS input devices (evdev) ===");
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
        eprintln!("No ASUS input devices found.");
        std::process::exit(1);
    }
    println!("Listening for EV_KEY events on {} ASUS devices.", devs.len());
    println!("Press M4, M5, the ROG key and Copilot (Ctrl+C to quit):\n");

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
                eprintln!("Could not open {}: {e}", dev.event_path.display());
            }
        }
    }

    if opened == 0 {
        eprintln!("No device opened. Run with: sudo rogctl keys-debug");
        std::process::exit(1);
    }
    drop(tx);
    for msg in rx {
        println!("{msg}");
    }
}

fn print_help() {
    println!(
        "rogctl — control for ASUS ROG/TUF laptops (reference: ROG Strix G16 G614PR)

USAGE:
  rogctl status                              Show full status (fans, temps, PPT/TGP, battery, HID)
  rogctl caps                                List what this machine controls (profiles, fans, Aura…)
  rogctl doctor [--config <path>]            Local diagnostics (kernel, asus-armoury, uinput, asusd, socket); exits 1 on FAIL
  rogctl migrate-asusctl [--write] [--config <path>]
                                             Propose your config from /etc/asusd/*.ron and show the diff (--write saves with .bak)
  rogctl probe                               Inspect HID interfaces (Aura + LampArray) and evdev nodes
  rogctl probe --dump <dir>                  Copy a serial-free dump to <dir>, usable as --sys-root (new or empty dir)
  rogctl keys-debug                          Live capture of M4, M5, ROG and Copilot keycodes (needs sudo)

  rogctl profile [get|next|set <quiet|balanced|performance>]
  rogctl battery limit <40..100>
  rogctl power set <attribute> <value>       asus-armoury attributes listed by `rogctl caps` (ppt_pl1_spl, nv_tgp…)
  rogctl mux [status|set <dedicated|hybrid>]
  rogctl fan auto
  rogctl fan set <cpu|gpu|mid> <t1:p1,...,t8:p8>

  rogctl aura brightness <0..3>              Keyboard brightness directly over HID 0x5a
  rogctl aura color <RRGGBB> [static|breathe|cycle|wave|pulse] [low|med|high] [all|key1..key4|lightbar]
  rogctl aura lamparray <RRGGBB> [0..255]    Solid color via HID LampArray (0x59)
  rogctl aura leds <id:RRGGBB,...>           Per-LED color (up to 8) via HID LampArray
  rogctl aura autonomous <on|off>            Toggle LampArray AutonomousMode (on=Aura 0x5d, off=host)

  rogctl restore                             Reapply saved charge limit, curves and RGB (needs the daemon)
  rogctl rules                               Active automatic rule and rule list (needs the daemon)

GLOBAL OPTIONS (for testing only, before or after the subcommand):
  --sys-root <dir>                           Use <dir> as the root of /sys, /dev, /proc and /etc (simulated hardware)
  --socket <path>                            Talk to the daemon on that socket (without it and with --sys-root: <dir>/run/rogd.sock)"
    );
}
