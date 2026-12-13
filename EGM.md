# rogd Blueprint

## System Overview
`rogd` is one Rust crate (`Cargo.toml`, package `rogd`) that builds a library and three executables for ASUS ROG/TUF laptops on Linux. The `rogd` daemon is the normal writer of hardware state; when no daemon answers, `rogctl` runs the same `Command::execute` locally (direct mode) [src/bin/rogctl.rs:main]. It listens on a Unix socket, parses one text command per connection, applies it through the kernel's sysfs attributes and the keyboard's `hidraw` nodes, and answers `OK` or `ERR`. It also runs automatic rules, the Copilot-key remapper and the M4/M5 hotkey listener. `rogctl` (CLI) and `rog-tui` (terminal UI) are clients of that socket. Dependencies: `crossterm` 0.28, `ratatui` 0.29, `serde` 1 and `serde_json` 1; the release profile uses `opt-level = "z"`, LTO, `codegen-units = 1` and `strip` [Cargo.toml:[dependencies]] [Cargo.toml:[profile.release]]. Every path under `/sys`, `/dev` and `/proc` goes through one relocatable root, so the whole system can run against a fake hardware tree (`--sys-root`).

```text
 rogctl ──┐                     ┌── sysfs: armoury, platform_profile, power_supply, hwmon, DMI
          │  Unix socket        │
 rog-tui ─┼─ "<command>\n" ──► rogd ──┼── /dev/hidrawN: Aura / LampArray feature reports
          │  "OK\n…" | "ERR\n…" │
 rogd-resume (NixOS only) ──────┘   ├── /dev/input/event* (grab, read) + /dev/uinput (virtual keyboard)
                                └── state.json (last brightness / Aura command, charge limit, fan auto)
```

## Subdirectories & System Boundaries
- [src](./src/EGM.md) - library crate root (`lib.rs`) plus `caps`, `config`, `doctor`, `migrate`, `probe` and `procs`; links to every module contract below.
- [src/bin](./src/bin/EGM.md) - the executables: `rogd` (socket server, rules engine, persistence, Copilot remap, hotkeys), `rogctl` (CLI client, `doctor`, `migrate-asusctl`, `probe --dump`) and `rog-tui` (launches the TUI).
- [src/protocol](./src/protocol/EGM.md) - the typed `Command` enum, its one-line wire form, command execution against hardware, `status` text and the socket client.
- [src/sysfs](./src/sysfs/EGM.md) - sysfs access (armoury attributes, battery and charge limit, fans and fan curves, platform profile) and the relocatable root `sys_path`.
- [src/hid](./src/hid/EGM.md) - N-KEY `hidraw` discovery and the Aura / HID LampArray report packets.
- [src/input](./src/input/EGM.md) - evdev discovery and reading, the uinput virtual keyboard and the Copilot chord mapper.
- [src/tui](./src/tui/EGM.md) - the ratatui front end; reads telemetry directly and sends every hardware change to the daemon.
- `dist/`, `nix/`, `docs/` - packaging (systemd unit, Arch/deb/RPM, NixOS module), the Colab notebook, ADRs and images. No Rust code, so no contract.
  - Only the NixOS module installs `rogd-resume`, a oneshot that runs `rogctl restore` after each sleep target and retries on failure [nix/module.nix:rogd-resume]. `dist/` has no resume unit, so Arch, deb and RPM installs get no restore after suspend.
  - `flake.nix` defines the package, `apps.default` and `apps.tui`, a devShell and `nixosModules.default` [flake.nix:nixosModules].
  - `config.example.toml` is embedded by `migrate` (`include_str!`) and installed as `/etc/rogd/config.toml` by the deb, Arch and RPM packages; the deb package conflicts with `asusctl` [Cargo.toml:conflicts].
  - CI (`.github/workflows/ci.yml`): on a `v*` tag the `release` job builds the release binaries, writes `SHA256SUMS` and creates a GitHub Release [.github/workflows/ci.yml:release].

## Global Invariants
- All filesystem access to hardware resolves through `sysfs::sys_path`; the root is set once per process from `--sys-root` [src/sysfs/mod.rs:set_process_root] [src/bin/rogd.rs:--sys-root] [src/bin/rogctl.rs:--sys-root].
- With `--sys-root`, the daemon refuses the production socket and state paths [src/bin/rogd.rs:production_paths_in_sim].
- Wire protocol: one command line ending in `\n`, at most 4096 bytes, 2 s client timeout on the server, 5 s timeouts in the client; replies start with `OK\n` or `ERR\n` [src/bin/rogd.rs:read_line_capped] [src/protocol/client.rs:TIMEOUT] [src/protocol/client.rs:parse_reply].
- `Command::parse` and `Display` round-trip; only `Status`, `Caps`, `Rules`, `ProfileGet` and `MuxGet` are queries, every other command mutates hardware [src/protocol/command.rs:Command::is_query].
- The socket is mode `0660`, group from config (default `wheel`); peer credentials are logged, not used for authorization [src/bin/rogd.rs:configure_socket_permissions] [src/bin/rogd.rs:peer_cred] [src/config.rs:Config::default].
- The daemon exits if `asusd` is running and warns if `supergfxd` is running [src/bin/rogd.rs:rival_check].
- `Command::execute` does not check capabilities: missing hardware shows up as a `NotFound` error, reported as `not supported on this machine`. `Capabilities` is used only by `caps`, `doctor` and the TUI to decide what to show [src/caps.rs:Capabilities::detect] [src/protocol/command.rs:Command::execute_with].
- Hardware writes inside the daemon are serialized by one lock; only one `rogd` can own the socket [src/bin/rogd.rs:hw_lock] [src/bin/rogd.rs:clear_stale_socket].
- Write-side validation: charge limit 40..=100, fan curves of 8 points with temperatures 20..=110 °C, armoury values checked against `min`/`max`/`possible` and read-only flags [src/sysfs/battery.rs:set_charge_limit] [src/sysfs/fans.rs:parse_curve_spec] [src/sysfs/armoury.rs:validate_attr_value].

## Global Side Effects
- Writes kernel attributes: armoury `current_value`, `platform_profile`, `charge_control_end_threshold`, `pwmN_*` fan-curve files [src/sysfs/armoury.rs:write_attr] [src/sysfs/profile.rs:set_profile] [src/sysfs/battery.rs:set_charge_limit] [src/sysfs/fans.rs:write_fan_curve].
- Sends HID feature reports to `/dev/hidrawN` and grabs `/dev/input/event*`; creates a uinput virtual keyboard [src/hid/raw.rs:FeatureIo] [src/input/evdev.rs:grab_device] [src/input/evdev.rs:VirtualKeyboard::create].
- Creates, chowns and chmods the Unix socket (default `/run/rogd.sock`) and writes `state.json` (default `/var/lib/rogd/state.json`) [src/protocol.rs:DEFAULT_SOCKET] [src/bin/rogd.rs:PersistedState].
- Spawns `sh -c` for custom M4/M5 actions and scans `/proc/*/comm` for rules and rival daemons [src/bin/rogd.rs:run_action] [src/procs.rs:scan_comms].
- `rogctl migrate-asusctl --write` rewrites the config file after making a `.bak` (or `.bak.N`) copy [src/migrate.rs:run]; `rog-tui` writes `~/.config/rogd/rgb_presets.json` [src/tui/state.rs:save_presets].

## System Verification
- Run: `cargo test --locked`
- Run: `cargo clippy --locked --all-targets`
