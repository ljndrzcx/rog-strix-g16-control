# rog-strix-g16-control

Controlador ligero hecho a medida para el **ASUS ROG Strix G16 (G614PR)** en Linux/NixOS, como reemplazo de `asusd`/`asusctl`.

- `rog-g614d`: daemon (perfiles AC/batería, ventiladores, límites de potencia, Aura RGB, LampArray de 8 LEDs, teclas M4/M5 y Copilot → Ctrl derecho).
- `rogctl`: CLI que habla con el daemon por `/run/rog-g614d.sock`.
- `gui/rog_gui.py`: interfaz Qt6 estilo G-Helper (RGB en vivo, 3 presets, curvas de ventilador).

## Uso rápido

```bash
cargo build --release
sudo systemctl stop asusd
sudo modprobe uinput
sudo ./target/release/rog-g614d --config ./config.example.toml
./target/release/rogctl status      # en otra terminal
./run-gui.sh                        # GUI
```

## Estado

Probado en hardware real (BIOS `G614PR.316`, kernel 7.3.6). El módulo NixOS (`nix/module.nix`) y `nix build` todavía no están verificados.
