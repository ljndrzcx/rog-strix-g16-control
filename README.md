# rog-strix-g16-control

> **English** | [Español](README.es.md)

Lightweight Rust daemon, CLI, and TUI for controlling ASUS ROG/TUF laptops on Linux without depending on `asusd` or `asusctl`. Instead of maintaining a hardcoded per-model database, it detects available hardware capabilities at runtime (`rogctl caps`) across `sysfs`, `hidraw`, and `evdev`: power profiles, power limits (`PPT`/`TGP`), battery charge limits, fan curves, GPU MUX, Aura/LampArray RGB lighting, and dedicated hotkey remapping.

![rog-tui: Aura tab and 8 LEDs](docs/img/rog-aura.png)

## Components

- **`rogd`**: root daemon listening on `/run/rogd.sock` (`0660`, group `wheel` by default). Switches power profiles on AC/battery changes, maintains the battery charge limit, applies custom fan curves and power limits (`PPT`/`TGP`), drives Aura/LampArray LEDs over `hidraw`, and remaps M4, M5, and Copilot keys via `evdev`/`uinput`.
- **`rogctl`**: command-line client. Talks to the daemon over the Unix socket and can also run directly with `sudo` when the daemon is stopped.
- **`rog-tui`**: terminal interface built with `ratatui` (Neo-Win98 style, light or dark following Plasma 6) for live telemetry, RGB control, power/GPU settings, and fan curves.

![rog-tui: fan curve editor](docs/img/rog-fans.png)

## Scope and Requirements

- **Capability-based ROG/TUF support**: the daemon inspects what the kernel exposes on each laptop and enables only those features (`rogctl caps`). See [ADR 0005](docs/adr/0005-soporte-rog-tuf-por-capacidades.md).
- **Tested hardware**: the ASUS ROG Strix G16 (`G614PR`) is currently the **only tested** model. Other ROG/TUF laptops are untested until reported by users. External ASUS peripherals (mice, external keyboards, Ally) are intentionally ignored.
- **Kernel ≥ 6.19**: required for power limits (`PPT`/`TGP`) and GPU MUX via the mainline `asus-armoury` driver.
- **Mutual exclusion with `asusd`**: do not run `asusd` alongside `rogd`, as both access the same hardware interfaces. Stop and disable `asusd` first.
- **`uinput` module**: required to inject remapped key events (M4/M5/Copilot).

## Model Compatibility Matrix

Status definitions:

- **tested**: verified directly on physical hardware by the maintainer.
- **community**: confirmed by a user with `rogctl caps` and `sudo rogctl probe` output.
- **no data**: relies on dynamic kernel detection; not yet verified on real hardware.

| Model | `board_name` | Status | Notes |
| :--- | :--- | :--- | :--- |
| ASUS ROG Strix G16 (2025) | `G614PR` | **tested** | Reference unit: profiles, charge limit, `asus-armoury` (Linux ≥ 6.19), 3 fan curves, Aura + 8-LED LampArray, M4/M5/Copilot |
| Other ASUS ROG (Strix / Zephyrus / Flow) | — | **no data** | Dynamic detection via `rogctl caps`; reports welcome |
| ASUS TUF Gaming series | — | **no data** | Dynamic detection via `rogctl caps`; reports welcome |

*(No community-verified models have been submitted yet.)*

### Contributing a Model

If you test `rogd` on another ASUS ROG or TUF laptop, open an [issue](https://github.com/shwk1/rog-strix-g16-control/issues/new) and paste the output of:

```bash
uname -r
rogctl caps
sudo rogctl probe
```

Include a brief note on what works or fails (profiles, charge limit, fan curves, Aura/LampArray, hotkeys) so the model can be added to the matrix with **community** status.

## Installation

### NixOS (flake)

```nix
# flake.nix
inputs.rogd.url = "github:shwk1/rog-strix-g16-control";

# configuration.nix
imports = [ inputs.rogd.nixosModules.default ];

services.rogd = {
  enable = true;
  acProfile = "balanced";
  batteryProfile = "quiet";
  chargeLimit = 80;
};
```

### Arch Linux (AUR / PKGBUILD)

A `PKGBUILD` is provided in [`dist/arch/PKGBUILD`](dist/arch/PKGBUILD) (declares `conflicts=('asusctl')`):

```bash
cd dist/arch
makepkg -si
sudo systemctl enable --now rogd.service
```

### Debian / Ubuntu (`.deb`)

A `cargo-deb` metadata template and maintainer scripts are in [`dist/deb/`](dist/deb/) (declares `conflicts = "asusctl"`):

```bash
# After adding [package.metadata.deb] from dist/deb/cargo-deb.toml to Cargo.toml:
cargo install cargo-deb
cargo deb --locked
sudo apt install ./target/debian/rogd_*.deb
# Debian/Ubuntu have no `wheel` group: set socket_group = "sudo" in /etc/rogd/config.toml
sudo systemctl enable --now rogd.service
```

### Fedora / RHEL / openSUSE (`.rpm`)

An RPM spec file is provided in [`dist/rpm/rogd.spec`](dist/rpm/rogd.spec) (declares `Conflicts: asusctl`):

```bash
rpmbuild -bb dist/rpm/rogd.spec
sudo dnf install ~/rpmbuild/RPMS/x86_64/rogd-*.rpm
sudo systemctl enable --now rogd.service
```

### Manual Build

```bash
cargo build --release
sudo systemctl stop asusd
sudo modprobe uinput
sudo ./target/release/rogd --config ./config.example.toml
```

In another terminal (without `sudo`, as a member of the socket group, `wheel` by default):

```bash
./target/release/rog-tui
./target/release/rogctl status
```

Reference configuration: [`config.example.toml`](config.example.toml) (packaged as `/etc/rogd/config.toml`).

## Common `rogctl` Commands

```bash
rogctl status                                  # telemetry, profile, battery, and HID interfaces
rogctl caps                                    # detected capabilities on this machine
rogctl doctor                                  # check kernel, asus-armoury, uinput, asusd, and socket
rogctl migrate-asusctl                         # preview migration from /etc/asusd/*.ron (dry-run)
rogctl rules                                   # show the currently active [[rule]]
rogctl profile set balanced                    # quiet | balanced | performance | next
rogctl battery limit 80                        # battery charge limit (40–100 %)
rogctl fan auto                                # return fan control to the EC
rogctl aura color FF5500 static med all        # solid color via HID Aura
rogctl aura leds 0:FF0000,1:00FF00             # per-LED control (LampArray)
sudo rogctl probe                              # inspect HID interfaces and evdev nodes
```

Run `rogctl --help` for the full command list (`power`, `mux`, `fan set`, `keys-debug`, `restore`).

### Diagnostics & Migration (`doctor`, `migrate-asusctl`)

- `rogctl doctor [--config <path>]` verifies the environment (kernel ≥ 6.19, `asus-armoury`, `uinput`, conflicting `asusd`/`supergfxd` processes, socket permissions/group, and detected capabilities) and exits `1` if any check fails.
- `rogctl migrate-asusctl [--write] [--config <path>]` reads `/etc/asusd/*.ron` (best-effort) and prints a proposed config and diff. By default it does **not** write anything; `--write` updates the config and leaves a `.bak` backup. On NixOS (when the target config is in `/nix/store`), it never writes and instead suggests the equivalent `services.rogd.*` options.

### Automatic Rules (`[[rule]]`)

You can define `[[rule]]` blocks at the end of `/etc/rogd/config.toml` (see [`config.example.toml`](config.example.toml)) matching AC state (`ac`), running processes (`process`, matching `/proc/<pid>/comm`), or CPU temperature (`cpu_temp_above` with `hysteresis`). Conditions combine with AND, and the **last** matching rule in the file wins; check the active one with `rogctl rules`.

- Rule `actions` are **`rogctl` protocol commands**, never shell commands, and `mux set` is not allowed.
- When a rule stops matching, the daemon restores the AC/battery profile, the configured `charge_limit`, and the saved lighting state. It does **not** revert `power set`, `battery limit` (if `charge_limit` is not set in the config), or `fan set` curve points.

## `rog-tui` Keybindings

| Key | Action |
| :--- | :--- |
| `Tab`, `F1`–`F4` | Switch tab (Aura & LEDs · Power & GPU · Fan curves · Monitor: temperature, fan, and battery graphs) |
| `1` `2` `3` | Quiet, balanced, or performance profile |
| Arrow keys (`Shift` = large step) | Navigate and adjust values |
| `Enter` | Apply or load |
| `s` | Save RGB preset to the selected slot |
| `m` | Apply all 8 LEDs |
| `f` | Switch fan channel |
| `r` | Return to automatic EC fan control |
| `q` | Quit |

The TUI needs a terminal of at least **110×30**; smaller windows show a message asking you to enlarge it.

## Testing Without ASUS Hardware

Both `rogd` and `rogctl` accept `--sys-root <dir>` (testing only; `/` is rejected) to read `/sys`, `/dev`, `/proc`, and `/etc` from a fixture directory without touching real hardware. In simulated mode, `rogd` requires its own `--config` with `socket_path` and `state_path` outside `/run` and `/var/lib`, and `rogctl --socket <path>` talks to that socket.

```bash
cargo test --test sim                          # runs the simulated daemon/CLI integration suite
rogctl probe --dump ./my-board-dump            # dumps hardware sysfs tree without serials
```

If you own another ASUS ROG/TUF laptop, you can help expand test coverage by generating a dump with `rogctl probe --dump <dir>` — **review the dumped files before uploading** to make sure no personal data is present, and attach it to an issue.

## Technical Documentation

- [`GLOSSARY.md`](GLOSSARY.md): hardware, HID, and domain terminology.
- [`docs/adr/`](docs/adr/): architecture decision records (capability-based detection, direct `hidraw`, Unix socket text protocol, and command-based state persistence).

## Related Ecosystem

Part of a NixOS workstation setup alongside [`nixos-config`](https://github.com/shwk1/nixos-config) and [`Helm`](https://github.com/shwk1/Helm), which talks directly to `rogd` to expose hardware controls from the terminal.

---

## License

[MIT](LICENSE) © 2026 shwk1
