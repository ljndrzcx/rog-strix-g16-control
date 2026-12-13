# rog-strix-g16-control

Daemon, CLI y TUI en Rust para controlar un ASUS ROG Strix G16 (`G614PR`) en Linux. Lo escribí como reemplazo de `asusd`/`asusctl` para mi propio equipo con NixOS.

![rog-tui: pestaña Aura y 8 LEDs](docs/img/rog-aura.png)

## Qué incluye

- **`rog-g614d`**: daemon que corre como root. Maneja perfiles de energía (cambia solo al conectar o desconectar el cargador), límite de carga, ventiladores, límites de potencia, Aura RGB, los 8 LEDs del teclado y la barra de luz, y las teclas M4, M5 y Copilot.
- **`rogctl`**: CLI que habla con el daemon por `/run/rog-g614d.sock`.
- **`rog-tui`**: interfaz de terminal (`ratatui`) con telemetría, control RGB, potencia/GPU y curvas de ventilador.

![rog-tui: curva de ventilador](docs/img/rog-fans.png)

## Requisitos y limitaciones

- Probado solo en un `G614PR`. Otros modelos ROG pueden usar códigos HID distintos.
- No puede convivir con `asusd`: hay que detenerlo antes de iniciar el daemon.
- Necesita el módulo `uinput` para remapear teclas.
- El socket tiene permisos `0660` y solo pueden usarlo root y el grupo configurado (por defecto `wheel`).

## Uso

### Con NixOS (flake)

```nix
# flake.nix
inputs.rog-g614.url = "github:shwk1/rog-strix-g16-control";

# configuration.nix
imports = [ inputs.rog-g614.nixosModules.default ];
services.rog-g614 = {
  enable = true;
  acProfile = "balanced";
  batteryProfile = "quiet";
  chargeLimit = 80;
};
```

### Manual

```bash
cargo build --release
sudo systemctl stop asusd
sudo modprobe uinput
sudo ./target/release/rog-g614d --config ./config.example.toml

# en otra terminal, sin sudo
./target/release/rog-tui
./target/release/rogctl status
```

La configuración de ejemplo está en [`config.example.toml`](config.example.toml).

## Atajos de `rog-tui`

| Tecla | Acción |
| :--- | :--- |
| `Tab`, `F1`–`F3` | Cambiar de pestaña (Aura y LEDs · Potencia y GPU · Curvas de ventilador) |
| `1` `2` `3` | Perfil silencioso, balanceado o turbo |
| Flechas (`Shift` = paso grande) | Navegar y ajustar valores |
| `Enter` | Aplicar o cargar |
| `s` | Guardar preset RGB en el slot seleccionado |
| `m` | Aplicar los 8 LEDs |
| `f` | Cambiar de ventilador |
| `r` | Volver al control automático del EC |
| `q` | Salir |

---

## Licencia

[MIT](LICENSE) © 2026 shwk1
