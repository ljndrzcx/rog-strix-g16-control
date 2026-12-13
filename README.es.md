# rog-strix-g16-control

> [English](README.md) | **Español**

Daemon, CLI y TUI ligeros en Rust para controlar portátiles ASUS ROG/TUF en Linux sin depender de `asusd` ni `asusctl`. En lugar de mantener una lista fija por modelo, detecta en tiempo de ejecución las capacidades que expone el equipo (`rogctl caps`) en `sysfs`, `hidraw` y `evdev`: perfiles de energía, límites de potencia (`PPT`/`TGP`), límite de carga de batería, curvas de ventilador, MUX de GPU, iluminación Aura/LampArray y remapeo de teclas dedicadas.

![rog-tui: pestaña Aura y 8 LEDs](docs/img/rog-aura.png)

## Componentes

- **`rogd`**: daemon que corre como root y escucha en `/run/rogd.sock` (permisos `0660`, grupo `wheel` por defecto). Cambia de perfil al conectar o desconectar el cargador, mantiene el límite de carga, aplica curvas de ventilador y límites de potencia (`PPT`/`TGP`), controla la iluminación Aura/LampArray por `hidraw` y remapea las teclas M4, M5 y Copilot con `evdev`/`uinput`.
- **`rogctl`**: cliente de línea de comandos. Habla con el daemon por socket Unix y, si no está activo, puede ejecutarse de forma directa con `sudo`.
- **`rog-tui`**: interfaz en terminal construida con `ratatui` (estilo Neo-Win98, claro u oscuro según Plasma 6) para telemetría en vivo, control RGB, potencia/GPU y curvas de ventilador.

![rog-tui: curva de ventilador](docs/img/rog-fans.png)

## Alcance y requisitos

- **Soporte ROG/TUF por detección de capacidades**: el daemon consulta al kernel qué expone cada equipo y solo habilita eso (`rogctl caps`). Ver [ADR 0005](docs/adr/0005-capability-based-rog-tuf-support.md).
- **Hardware probado**: el ASUS ROG Strix G16 (`G614PR`) es actualmente el **único equipo probado**. El resto de portátiles ROG/TUF figuran sin datos hasta que alguien los verifique. Los periféricos externos ASUS (ratones, teclados externos, Ally) se ignoran de forma intencional.
- **Kernel ≥ 6.19**: necesario para límites de potencia (`PPT`/`TGP`) y MUX de GPU mediante el driver `asus-armoury` en mainline.
- **No convive con `asusd`**: ambos usan las mismas interfaces de hardware; detén y deshabilita `asusd` antes de iniciar `rogd`.
- **Módulo `uinput`**: necesario para inyectar eventos de teclas remapeadas (M4/M5/Copilot).

## Matriz de modelos

Estados:

- **probado**: verificado directamente en hardware físico por el mantenedor.
- **comunidad**: confirmado por un usuario aportando la salida de `rogctl caps` y `sudo rogctl probe`.
- **sin datos**: depende de la detección dinámica del kernel; aún no verificado en hardware real.

| Modelo | `board_name` | Estado | Notas |
| :--- | :--- | :--- | :--- |
| ASUS ROG Strix G16 (2025) | `G614PR` | **probado** | Equipo de referencia: perfiles, límite de carga, `asus-armoury` (Linux ≥ 6.19), 3 curvas de ventilador, Aura + LampArray de 8 LEDs, M4/M5/Copilot |
| Otros ASUS ROG (Strix / Zephyrus / Flow) | — | **sin datos** | Detección dinámica con `rogctl caps`; se agradecen reportes |
| Serie ASUS TUF Gaming | — | **sin datos** | Detección dinámica con `rogctl caps`; se agradecen reportes |

*(Todavía no hay modelos confirmados en estado **comunidad**.)*

### Cómo aportar un modelo

Si pruebas `rogd` en otro portátil ASUS ROG o TUF, abre un [issue](https://github.com/shwk1/rog-strix-g16-control/issues/new) pegando la salida de:

```bash
uname -r
rogctl caps
sudo rogctl probe
```

Indica brevemente qué funciona y qué falla (perfiles, límite de carga, curvas de ventilador, Aura/LampArray, teclas) para pasar el modelo al estado **comunidad**.

## Instalación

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

El `PKGBUILD` está en [`dist/arch/PKGBUILD`](dist/arch/PKGBUILD) (declara `conflicts=('asusctl')`):

```bash
cd dist/arch
makepkg -si
sudo systemctl enable --now rogd.service
```

### Debian / Ubuntu (`.deb`)

La plantilla de metadatos para `cargo-deb` y los scripts del mantenedor están en [`dist/deb/`](dist/deb/) (declara `conflicts = "asusctl"`):

```bash
# Tras añadir [package.metadata.deb] de dist/deb/cargo-deb.toml a Cargo.toml:
cargo install cargo-deb
cargo deb --locked
sudo apt install ./target/debian/rogd_*.deb
# Debian/Ubuntu no tienen grupo `wheel`: pon socket_group = "sudo" en /etc/rogd/config.toml
sudo systemctl enable --now rogd.service
```

### Fedora / RHEL / openSUSE (`.rpm`)

El archivo spec RPM está en [`dist/rpm/rogd.spec`](dist/rpm/rogd.spec) (declara `Conflicts: asusctl`):

```bash
rpmbuild -bb dist/rpm/rogd.spec
sudo dnf install ~/rpmbuild/RPMS/x86_64/rogd-*.rpm
sudo systemctl enable --now rogd.service
```

### Compilación manual

```bash
cargo build --release
sudo systemctl stop asusd
sudo modprobe uinput
sudo ./target/release/rogd --config ./config.example.toml
```

En otra terminal (sin `sudo`, perteneciendo al grupo configurado en el socket, `wheel` por defecto):

```bash
./target/release/rog-tui
./target/release/rogctl status
```

La configuración de referencia está en [`config.example.toml`](config.example.toml) (instalada en `/etc/rogd/config.toml` por los paquetes).

## Comandos frecuentes de `rogctl`

```bash
rogctl status                                  # telemetría, perfil, batería e interfaces HID
rogctl caps                                    # qué puede controlar este equipo
rogctl doctor                                  # comprueba kernel, asus-armoury, uinput, asusd y socket
rogctl migrate-asusctl                         # previsualiza migración desde /etc/asusd/*.ron (sin escribir)
rogctl rules                                   # muestra la regla [[rule]] activa
rogctl profile set balanced                    # quiet | balanced | performance | next
rogctl battery limit 80                        # límite de carga (40–100 %)
rogctl fan auto                                # devuelve el control al EC
rogctl aura color FF5500 static med all        # color sólido vía HID Aura
rogctl aura leds 0:FF0000,1:00FF00             # control individual por LED (LampArray)
sudo rogctl probe                              # inspecciona interfaces HID y nodos evdev
```

Ejecuta `rogctl --help` para ver el listado completo (`power`, `mux`, `fan set`, `keys-debug`, `restore`).

### Diagnóstico y migración (`doctor`, `migrate-asusctl`)

- `rogctl doctor [--config <ruta>]` comprueba el entorno (kernel ≥ 6.19, `asus-armoury`, `uinput`, procesos rivales `asusd`/`supergfxd`, permisos/grupo del socket y resumen de capacidades) y sale con `1` si hay algún fallo.
- `rogctl migrate-asusctl [--write] [--config <ruta>]` lee `/etc/asusd/*.ron` (best effort) y muestra la configuración propuesta y un diff. Por defecto **no escribe** nada; con `--write` guarda los cambios y deja una copia `.bak`. En NixOS (si la config apunta a `/nix/store`) no escribe y sugiere las opciones `services.rogd.*`.

### Reglas automáticas (`[[rule]]`)

Puedes definir bloques `[[rule]]` al final de `/etc/rogd/config.toml` (ver [`config.example.toml`](config.example.toml)) según cargador (`ac`), procesos en ejecución (`process`, sobre `/proc/<pid>/comm`) o temperatura de CPU (`cpu_temp_above` con `hysteresis`). Las condiciones se combinan con AND y gana la **última** regla del archivo que coincide; puedes consultar la activa con `rogctl rules`.

- Las acciones (`actions`) son **comandos de `rogctl`**, nunca comandos de shell, y `mux set` no se permite.
- Al dejar de coincidir la regla vuelven el perfil AC/batería, el límite de carga fijado en la config y la luz guardada. **No** se revierten `power set`, `battery limit` (si la config no fija `charge_limit`) ni los puntos de `fan set`.

## Atajos de `rog-tui`

| Tecla | Acción |
| :--- | :--- |
| `Tab`, `F1`–`F4` | Cambiar de pestaña (Aura y LEDs · Potencia y GPU · Curvas de ventilador · Monitor: gráficas de temperatura, ventiladores y batería) |
| `1` `2` `3` | Perfil silencioso, balanceado o turbo |
| Flechas (`Shift` = paso grande) | Navegar y ajustar valores |
| `Enter` | Aplicar o cargar |
| `s` | Guardar preset RGB en el slot seleccionado |
| `m` | Aplicar los 8 LEDs |
| `f` | Cambiar de ventilador |
| `r` | Volver al control automático del EC |
| `q` | Salir |

La TUI necesita una terminal de al menos **110×30**; si es más pequeña muestra un aviso para agrandarla.

## Probar sin hardware ASUS

Tanto `rogd` como `rogctl` aceptan `--sys-root <dir>` (solo para pruebas; se rechaza `/`) para leer `/sys`, `/dev`, `/proc` y `/etc` desde un directorio de fixture sin tocar hardware real. En modo simulado, `rogd` exige una `--config` propia con `socket_path` y `state_path` fuera de `/run` y `/var/lib`, y `rogctl --socket <ruta>` habla con ese socket.

```bash
cargo test --test sim                          # ejecuta la suite de simulación daemon/CLI
rogctl probe --dump ./volcado-mi-equipo        # vuelca el árbol sysfs del equipo sin seriales
```

Si tienes otro portátil ASUS ROG o TUF, puedes aportar el volcado de tu modelo con `rogctl probe --dump <dir>`: **revisa los archivos generados antes de subirlos** para confirmar que no hay datos personales y adjúntalo en un issue.

## Documentación técnica

- [`GLOSSARY.md`](GLOSSARY.md): terminología de hardware, HID y dominio del proyecto.
- [`docs/adr/`](docs/adr/): decisiones de arquitectura (detección por capacidades, uso directo de `hidraw`, protocolo de texto sobre socket Unix y persistencia de estado).

## Ecosistema relacionado

Forma parte del entorno de trabajo en NixOS junto a [`nixos-config`](https://github.com/shwk1/nixos-config) y [`Helm`](https://github.com/shwk1/Helm), que consume directamente `rogd` para exponer el control del equipo desde la terminal.

---

## Licencia

[GPL-3.0](LICENSE) © 2026 shwk1
