# rog-strix-g16-control

Daemon, CLI y TUI en Rust para controlar un ASUS ROG Strix G16 (`G614PR`) en Linux sin depender de `asusd` ni `asusctl`. Gestiona perfiles de energía, límites de potencia y carga, curvas de ventilador, MUX de GPU, iluminación Aura/LampArray por `hidraw` y remapeo de teclas dedicadas.

![rog-tui: pestaña Aura y 8 LEDs](docs/img/rog-aura.png)

## Componentes

- **`rog-g614d`**: daemon que corre como root y escucha en `/run/rog-g614d.sock` (permisos `0660`, grupo `wheel` por defecto). Cambia de perfil al conectar o desconectar el cargador, mantiene el límite de carga y aplica curvas de ventilador y límites de potencia (`PPT`/`TGP`). También controla los 8 LEDs (teclado y barra de luz) y remapea las teclas M4, M5 y Copilot con `evdev`/`uinput`.
- **`rogctl`**: cliente de línea de comandos. Habla con el daemon por socket Unix y, si no está activo, puede ejecutarse de forma directa con `sudo`.
- **`rog-tui`**: interfaz en terminal construida con `ratatui` (estilo Neo-Win98, claro u oscuro según Plasma 6) para telemetría en vivo, control RGB, potencia/GPU y curvas de ventilador.

![rog-tui: curva de ventilador](docs/img/rog-fans.png)

## Requisitos y alcance

- Probado en un ASUS ROG Strix G16 `G614PR`. En otros portátiles ROG/TUF el daemon detecta qué expone el equipo y solo ofrece eso (`rogctl caps`); esos modelos aún no están probados. Ver [ADR 0005](docs/adr/0005-soporte-rog-tuf-por-capacidades.md).
- Para límites de potencia y MUX hace falta Linux 6.19 o posterior (driver `asus-armoury`).
- No puede convivir con `asusd`, porque ambos usan las mismas interfaces de hardware: detén o deshabilita `asusd` antes de iniciar `rog-g614d`.
- Requiere el módulo `uinput` para inyectar eventos de teclas remapeadas.

## Instalación y uso

### En NixOS (flake)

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

### Compilación manual

```bash
cargo build --release
sudo systemctl stop asusd
sudo modprobe uinput
sudo ./target/release/rog-g614d --config ./config.example.toml
```

En otra terminal (sin `sudo`, perteneciendo al grupo configurado en el socket):

```bash
./target/release/rog-tui
./target/release/rogctl status
```

La configuración de referencia está en [`config.example.toml`](config.example.toml).

### Comandos frecuentes de `rogctl`

```bash
rogctl status                                  # telemetría, perfil, batería e interfaces HID
rogctl caps                                    # qué puede controlar este equipo
rogctl profile set balanced                    # quiet | balanced | performance | next
rogctl battery limit 80                        # límite de carga (40–100 %)
rogctl fan auto                                # devuelve el control al EC
rogctl aura color FF5500 static med all        # color sólido vía HID Aura
rogctl aura leds 0:FF0000,1:00FF00             # control individual por LED (LampArray)
sudo rogctl probe                              # inspecciona interfaces HID y nodos evdev
```

Ejecuta `rogctl --help` para ver el listado completo (`power`, `mux`, `fan set`, `keys-debug`, `restore`).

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

## Documentación técnica

- [`GLOSSARY.md`](GLOSSARY.md): terminología de hardware, HID y dominio del proyecto.
- [`docs/adr/`](docs/adr/): decisiones de arquitectura (por qué un daemon exclusivo para `G614PR`, uso directo de `hidraw`, protocolo de texto sobre socket Unix y persistencia de estado).

## Ecosistema relacionado

Forma parte de mi entorno de trabajo en NixOS junto a [`nixos-config`](https://github.com/shwk1/nixos-config) y [`Helm`](https://github.com/shwk1/Helm), que consume directamente `rog-g614d` para exponer el control del equipo desde la terminal.

---

## Licencia

[MIT](LICENSE) © 2026 shwk1
