# rog-strix-g16-control

Controlador ligero, CLI y TUI **100% en Rust (`ratatui`)** hecho a medida para el **ASUS ROG Strix G16 (`G614PR`)** en Linux/NixOS, como reemplazo de `asusd`/`asusctl`.

- `rog-g614d`: daemon (perfiles AC/batería, ventiladores, límites de potencia, Aura RGB `0x5a/0x5d`, LampArray `0x59` de 8 LEDs, teclas M4/M5 y Copilot → `Right Ctrl`).
- `rogctl`: CLI que habla con el daemon por `/run/rog-g614d.sock` (también acepta `rogctl tui`).
- `rog-tui`: interfaz terminal `ratatui` con telemetría en vivo, RGB en tiempo real (Aura + 8 LEDs TrueColor + 3 presets en `~/.config/rog-g614/rgb_presets.json`), sliders de potencia/batería/MUX y gráfica Braille de curvas de ventilador.

## Uso rápido

```bash
cargo build --release
sudo systemctl stop asusd
sudo modprobe uinput
sudo ./target/release/rog-g614d --config ./config.example.toml

# En otra terminal (sin sudo):
./target/release/rog-tui
# o:
./target/release/rogctl status
```

## Atajos en `rog-tui`

- `Tab` / `F1`–`F3`: cambiar pestaña (*Aura & 8 LEDs* · *Potencia & GPU* · *Curvas Fan*)
- `1` / `2` / `3`: perfil Silencioso / Balanceado / Turbo
- `↑` `↓` `←` `→` (`Shift` paso rápido): navegar y ajustar sliders (RGB en tiempo real)
- `s`: guardar preset RGB en el slot seleccionado (`1–3`) · `Enter`: aplicar / cargar · `m`: aplicar 8 LEDs · `f`: cambiar ventilador · `r`: restaurar Auto (EC) · `q`: salir

---

## Licencia

[MIT](LICENSE) © 2026 shwk1
