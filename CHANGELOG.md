# Changelog

## 1.0.0 "Karane" — 2026-12-13

First stable release. The project is no longer tied to the G614PR: it detects what each ASUS ROG/TUF laptop supports (the G614PR remains the reference model).

### Highlights
- **Capability detection** (`rogctl caps`): power limits, fans, profiles, Aura/LampArray LEDs, M4/M5/Copilot keys and charge limit are discovered instead of assumed. Missing features answer `ERR no soportado en este equipo`.
- **Automatic profiles**: `[[rule]]` blocks switch profile, limits or lighting by AC state, running process or CPU temperature (with hysteresis). `rogctl rules` shows the active rule.
- **TUI**: Monitor tab with 5-minute graphs (CPU temperature, fans, battery), tabs and controls hidden when the hardware lacks them, simpler labels with shortcuts in the bottom bar. Terminals smaller than 110×30 show a message asking to enlarge the window.
- **Security**: hardened socket (peer credentials, line-size limit, timeouts) and systemd unit (`ProtectSystem=strict`, syscall filter, restricted address families). Read-only firmware attributes are reported and never written. Read-only queries are no longer logged.
- **Resume**: lighting, keyboard brightness and the configured charge limit are restored after suspend/hibernate.
- **Installation**: `rogctl doctor`, `rogctl migrate-asusctl`, refusal to start while `asusd` is active, packages for Arch (PKGBUILD), Debian (`cargo-deb`) and Fedora (RPM spec), NixOS module, CI with release binaries.
- **Testing without hardware**: `--sys-root` fake sysfs trees, `rogctl probe --dump` to contribute fixtures, Google Colab notebook.

### Breaking changes: everything is now named `rogd`
| Before | Now |
| :--- | :--- |
| `rog-g614d` (binary, `rog-g614d.service`) | `rogd`, `rogd.service` |
| `/run/rog-g614d.sock` | `/run/rogd.sock` |
| `/etc/rog-g614/config.toml` | `/etc/rogd/config.toml` |
| `/var/lib/rog-g614/state.json` | `/var/lib/rogd/state.json` |
| `~/.config/rog-g614/rgb_presets.json` | `~/.config/rogd/rgb_presets.json` |
| NixOS `services.rog-g614`, `rog-g614-resume.service` | `services.rogd`, `rogd-resume.service` |
| Package / crate `rog-g614` | `rogd` |

No compatibility aliases are kept. To keep your settings when upgrading:

```bash
sudo mv /etc/rog-g614 /etc/rogd                # packages only; NixOS generates the config
sudo mv /var/lib/rog-g614 /var/lib/rogd        # saved lighting and brightness
mv ~/.config/rog-g614 ~/.config/rogd           # TUI RGB presets
```
