# Auditoría de rogd (2026-12-13)

**INCOMPLETO: de los 29 archivos Rust, leí 6 completos y 9 en parte.** Leí completas todas las funciones de la prioridad pedida: el daemon, el socket y las escrituras sysfs/HID.

Base: código en 50e65a8 (v1.0.1). Lo único que cambió después en `src/` (72d86cc) son dos mensajes de error de `src/protocol/command.rs`, que pasaron al inglés. Los números de línea siguen valiendo.

**Qué hace este repo:** `rogd` es un daemon con permisos de root para portátiles ASUS ROG/TUF en Linux.
- Recibe un comando de texto por conexión en un socket Unix (`/run/rogd.sock`, modo 0660).
- Los aplica escribiendo en archivos del kernel bajo `/sys`, llamados sysfs: perfil de energía, límite de carga, curvas de ventilador y ajustes de energía del firmware.
- También envía reportes HID al teclado, que son comandos directos que cambian su iluminación.
- Sus clientes son `rogctl` (línea de comandos) y `rog-tui` (interfaz de terminal).

**Carga supuesta:** una máquina y un usuario, unos pocos comandos por segundo. Llega a unos 15 por segundo mientras se arrastra un color en la TUI.

**Cómo reproducir:** casi todos los pasos funcionan sin hardware ASUS, en modo simulación:
- `rogd --sys-root <árbol falso> --config <config con su propio socket_path y state_path>`
- luego `rogctl --sys-root <mismo árbol> --socket <mismo socket> …`

La simulación no reproduce los hallazgos de HID (#4, #6 y #8): en ella los dispositivos falsos son archivos comunes y los comandos al teclado fallan. Esos necesitan el portátil real o un test unitario.

## Hay que arreglar

1. **Un límite de carga puesto con el daemon en marcha se pierde al reanudar, al restaurar o cuando una regla se desactiva** (`src/bin/rogd.rs:restore_hardware_state` L268-277, llamada desde `RuleEngine::step` L464-470)
   - **Qué es:** esta función vuelve a aplicar el estado guardado. Corre al arrancar, con `restore` (al reanudar) y cuando una regla automática se desactiva.
   - **Problema:** siempre escribe el `cfg.charge_limit` de la config. El límite que se pone desde la TUI o con `battery limit` no se guarda en ningún lado, así que se pisa.
   - **Reproducir:**
     1. Config con `charge_limit = 80` y una regla `cpu_temp_above = 70` con cualquier acción.
     2. Correr `rogctl battery limit 60`.
     3. Escribir 75000 en el archivo falso de temperatura de CPU y esperar 3 s.
     4. Escribir 50000 y esperar otros 3 s. `charge_control_end_threshold` vuelve a 80.
     - Un `rogctl restore` solo da el mismo resultado.
   - **Arreglo:** guardar `BatteryLimit` en `state.json`, igual que Aura, y restaurar ese valor. La alternativa es no tocar el límite de carga cuando una regla se desactiva.
   - **Si no se arregla:** quien eligió 60% para cuidar la batería vuelve a 80% sin enterarse.

2. **`migrate-asusctl --write` reemplaza la config sin copia de seguridad si el archivo no es UTF-8 válido** (`src/migrate.rs:run` L209, L249-253)
   - **Qué es:** este comando importa los ajustes de asusctl a la config. Debería copiar antes el archivo viejo a `.bak`.
   - **Problema:**
     - `fs::read_to_string(&path).ok()` trata cualquier error de lectura como si el archivo no existiera.
     - Con eso, la propuesta se arma desde el ejemplo y el `.bak` no se crea porque `current` vale `None`.
     - Alcanza con un comentario con una `í` guardada en Latin-1.
   - **Reproducir:**
     1. `printf 'charge_limit = 60 # l\xedmite\n' > <árbol>/etc/rogd/config.toml`
     2. `rogctl --sys-root <árbol> migrate-asusctl --write`
     3. La config queda con el contenido del ejemplo y no hay `.bak`.
   - **Arreglo:** tratar solo `NotFound` como "no hay archivo"; ante cualquier otro error de lectura, abortar. Además, no pisar un `.bak` que ya existe: hoy un segundo `--write` borra el original.
   - **Si no se arregla:** se pierde la config del usuario y no queda copia.

3. **Un `--config` mal escrito o ilegible arranca el daemon con los valores por defecto, sin avisar** (`src/config.rs:Config::load` L85-90)
   - **Qué es:** la carga de la configuración al arrancar.
   - **Problema:**
     - Cualquier error da `Config::default()` sin aviso: un error de tipeo en la ruta, `EACCES` o una ruta que apunta a una carpeta.
     - El daemon escribe entonces los valores por defecto en el hardware: `charge_limit` 80, Performance con cargador, Quiet con batería y el grupo `wheel` en el socket.
   - **Reproducir:** `rogd --sys-root <árbol> --config /tmp/noexiste.toml`. En simulación se detiene por las rutas de producción; en producción arranca con los valores por defecto.
   - **Arreglo:** usar los valores por defecto solo ante `NotFound` en la ruta por defecto, y dejarlo en el log. Cualquier otro error, o un `--config` que no existe, debe detener el daemon.
   - **Si no se arregla:** un error de tipeo en la unidad de systemd cambia la configuración del hardware y nadie se da cuenta.

## Conviene arreglar

4. **`aura autonomous on` no se mantiene: la siguiente restauración vuelve a pintar el teclado** (`src/protocol/command.rs:Command::persist_slot` L205-211, `src/bin/rogd.rs:restore_hardware_state` L292-293)
   - **Qué es:** el modo "autónomo" devuelve la iluminación del teclado a los efectos propios del firmware.
   - **Problema:** `AuraAutonomous` no tiene lugar donde guardarse, así que `last_aura_cmd` sigue teniendo el último comando de color. Al reanudar, o cuando una regla se desactiva, se vuelve a pintar ese color.
   - **Reproducir (en hardware):**
     1. `rogctl aura lamparray ff0000`
     2. `rogctl aura autonomous on`
     3. `rogctl restore`: el teclado vuelve a rojo fijo.
   - **Arreglo:** que `AuraAutonomous(true)` borre `last_aura_cmd`, o que se guarde en el lugar de Aura.
   - **Si no se arregla:** los efectos del firmware duran solo hasta la próxima suspensión.

5. **`fan auto` no se mantiene** (`src/protocol/command.rs:execute` L226-235, `src/bin/rogd.rs:apply_power_profile` L353 y `restore_hardware_state` L278)
   - **Qué es:** `fan auto` devuelve los ventiladores al control de fábrica (`pwmN_enable=2`).
   - **Problema:** varios momentos llaman a `enable_custom_curves()` (`=1`) sin mirar si el usuario eligió auto: cada cambio de perfil, cada vez que se conecta o desconecta el cargador, cada restauración y el arranque.
   - **Reproducir:** `rogctl fan auto` deja el `pwm1_enable` falso en 2. Después de `rogctl profile next` vuelve a valer 1.
   - **Arreglo:** guardar en `state.json` que se eligió "ventiladores en auto" y, mientras siga así, no reactivar las curvas propias.
   - **Si no se arregla:** el control de fábrica de los ventiladores dura solo hasta el próximo cambio de cargador.

6. **Varios hilos del daemon escriben en el hardware al mismo tiempo, sin bloqueo** (`src/bin/rogd.rs:main` L143-234, `src/hid/aura.rs:set_aura_effect` L333 y `set_kbd_brightness` L320)
   - **Qué es:** cuatro lugares escriben en el hardware:
     - el bucle del socket;
     - el hilo que consulta periódicamente (reglas y restauración);
     - un hilo por cada dispositivo con teclas M4/M5;
     - el hilo de la tecla Copilot.

     Cada cambio de iluminación del teclado es una secuencia de 3 o 4 reportes HID.
   - **Problema:**
     - Nada impide que dos de esas secuencias se mezclen; el teclado puede quedar con una mezcla de ambas o aplicar una a medias.
     - `cycle_profile` lee el perfil y después lo escribe. El hilo de consulta puede hacer lo mismo en ese momento, y un cambio se pierde.
   - **Reproducir:**
     - En hardware: una regla con acción `aura color …` que se active mientras la TUI arrastra un color.
     - En un test: dos hilos que llaman a `aura_effect` sobre un `FeatureIo` (la interfaz por la que el código envía los comandos al teclado) que registre el orden de los reportes.
   - **Arreglo:** un `static HW: Mutex<()>` en el daemon, tomado alrededor de `cmd.execute()`, `apply_rule`, `restore_hardware_state` y `run_action`.
   - **Si no se arregla:** de vez en cuando la iluminación o el perfil quedan mal, y es difícil saber por qué.

7. **Un segundo `rogd` borra el socket del primero mientras está en uso** (`src/bin/rogd.rs:main` L218-221)
   - **Qué es:** al arrancar, el daemon borra el socket que haya quedado de una ejecución anterior.
   - **Problema:**
     - Borra cualquier archivo en esa ruta, aunque otro daemon lo esté usando.
     - El primero se queda sin socket, pero sigue ejecutando sus reglas y teclas: cada pulsación de M4 o M5 se aplica dos veces.
   - **Reproducir:** arrancar dos `rogd --sys-root … --config <mismo socket>`. `rogctl status` solo llega al segundo; el primero sigue corriendo (se ve con `ps`).
   - **Arreglo:** antes de borrar, intentar `UnixStream::connect`. Si conecta, salir con "rogd is already running".
   - **Si no se arregla:** un `sudo rogd` manual con el servicio en marcha deja dos daemons peleándose por el hardware.

8. **`aura leds` con más de 8 LEDs aplica solo 8 pero guarda todos** (`src/hid/aura.rs:lamparray_multi` L275 y `build_lamparray_multi_update` L208)
   - **Qué es:** el comando que pone el color de LEDs individuales.
   - **Problema:** el reporte admite como máximo 8 LEDs y `take(8)` descarta el resto sin avisar. La respuesta dice "8 LEDs" y `state.json` guarda la lista completa.
   - **Reproducir (en hardware):** `rogctl aura leds 0:ff0000,1:ff0000,…,9:ff0000`. Los LEDs 8 y 9 no cambian.
   - **Arreglo:** enviar la lista en bloques de 8, con `UpdateComplete` solo en el último. La alternativa es rechazar más de 8 en `Command::parse`.
   - **Si no se arregla:** los teclados con más de 8 LEDs quedan pintados a medias y la respuesta no lo deja claro.

9. **Cada paso de color en la TUI reescribe `state.json` y agrega una línea al log** (`src/bin/rogd.rs:handle_client` L670-698 y `PersistedState::save` L73-80, enviados desde `src/tui/state.rs:flush_live_rgb_if_due`)
   - **Qué es:** la TUI envía el color en vivo, cada 65 ms mientras se arrastra.
   - **Problema:**
     - Cada comando escribe `cmd=…` en el journal y reescribe `state.json` con `fs::write`.
     - Mantener una flecha 10 segundos da unas 150 escrituras a disco y 150 líneas de log.
     - La escritura no es atómica: un corte de luz en medio deja el archivo vacío, y `load` descarta después el estado guardado sin avisar.
   - **Reproducir:** con la simulación corriendo, mantener `→` sobre una fila RGB de la TUI y contar las líneas del log y los cambios del archivo de estado.
   - **Arreglo:**
     - Escribir en `state.json.tmp` y después usar `rename`.
     - Guardar solo si el contenido cambió.
     - No registrar en el log los comandos `aura` que repiten el anterior.
   - **Si no se arregla:** el journal se llena de ruido, el disco recibe escrituras innecesarias y un corte de luz puede borrar el estado guardado.

10. **La TUI deja la terminal rota si falla la lectura de teclas** (`src/tui/mod.rs:run_tui` L53-54)
    - **Qué es:** el bucle principal de `rog-tui`.
    - **Problema:** `event::poll(...)?` y `event::read()?` salen antes de tiempo y se saltan el reseteo de la terminal (L83-85). El hook de pánico solo cubre los pánicos.
    - **Reproducir:**
      1. Abrir `rog-tui`.
      2. Cerrar su emulador de terminal o matar su pty (por ejemplo, `kill -HUP` a la shell de un panel de tmux) para que la lectura falle.
      3. La shell queda en modo raw, sin eco, hasta correr `reset`.
    - **Arreglo:** usar `match` / `break Err(e)` en las dos llamadas, como ya se hace con `draw`.
    - **Si no se arregla:** la terminal queda inutilizable después de un error de I/O.

## Estaría bien

11. **Los interruptores de panel overdrive y sonido de arranque cambian en pantalla antes de que responda el daemon** (`src/tui/mod.rs:handle_power_key` L260-269)
    - **Problema:** el valor se invierte primero en la TUI. Si el daemon responde `ERR`, la pantalla sigue mostrando el estado nuevo, porque `refresh_telemetry` no vuelve a leer estos atributos.
    - **Reproducir:**
      1. Dejar en solo lectura el archivo falso `panel_overdrive/current_value`.
      2. Pulsar Enter en esa fila.
      3. El estado muestra ✗, pero el interruptor sigue cambiado.
    - **Arreglo:** cambiar el valor solo si `run_cmd` funciona, o volver a leerlo después.

12. **Una comprobación de la TUI es siempre verdadera** (`src/tui/mod.rs:handle_aura_key` L147)
    - **Problema:** `aura_row != 10` siempre se cumple, porque la fila da la vuelta con `% 10`.
    - **Arreglo:** borrar la comprobación.

13. **Un dispositivo de teclas puede quedar sin vigilancia para siempre** (`src/bin/rogd.rs:main` L207-209)
    - **Qué es:** el hilo que vigila las teclas M4/M5.
    - **Problema:**
      - Si un fallo deja roto el candado de la lista compartida, `if let Ok` no saca el dispositivo de la lista.
      - Entonces el supervisor nunca vuelve a lanzar su vigilante.
      - L188 ya resuelve este caso con `unwrap_or_else(|e| e.into_inner())`.
    - **Arreglo:** usar el mismo patrón en L207.

**Visto pero sin clasificar:**
- El teclado virtual solo declara los códigos de tecla 1..=255 (`src/input/evdev.rs:VirtualKeyboard::create` L146-147).
  - Mientras el teclado está tomado para la reasignación de la tecla Copilot, un código mayor a 255 de ese dispositivo se perdería.
  - No pude confirmar en hardware que este teclado envíe esos códigos.
- Las reglas que cambian el brillo no actualizan el contador de brillo del daemon (`run_action` L573-576). Por eso la próxima pulsación de M5 parte de un valor viejo.

## Resumen

- **Veredicto:** el daemon está bien protegido en sus entradas:
  - el socket tiene límite de tamaño por línea y un tiempo máximo por conexión;
  - el UTF-8 se maneja con cuidado;
  - los nombres de atributos del firmware se filtran.

  Los problemas serios están en el **estado**: qué se guarda y qué se vuelve a aplicar. Hay que empezar por #1–#3 y seguir con #4–#6, que comparten la misma raíz: los ajustes que se cambian con el daemon en marcha no se guardan.
- **Tests que faltan:** cada arreglo necesita un test en el bloque de tests de su archivo, usando el árbol de hardware simulado que esos tests ya arman. Un test para #2 (config que no es UTF-8) y otro para #6 (dos hilos con un dispositivo HID falso) los habrían detectado.
- **Limpieza posible:** unas 2 líneas (#12); ninguna dependencia para quitar.
- **Cobertura:** de los 29 archivos Rust, 6 leídos completos y 9 en parte.
  - Leídos completos (el código, no los tests):
    - `src/bin/rogd.rs`
    - `src/protocol/command.rs`
    - `src/hid/raw.rs`
    - `src/sysfs/armoury.rs`
    - `src/sysfs/profile.rs`
    - `src/sysfs/battery.rs`
  - Leídos en parte:
    - `src/hid/aura.rs` (solo las funciones de escritura y consulta)
    - `src/sysfs/fans.rs` (escribir y activar las curvas)
    - `src/sysfs/mod.rs`
    - `src/input/evdev.rs`
    - `src/config.rs`
    - `src/migrate.rs`
    - `src/tui/mod.rs`
    - `src/tui/state.rs`
    - `src/bin/rogctl.rs`
  - Visto solo con `cat` durante la preparación: `src/lib.rs`.
  - **Sin revisar:**
    - `src/caps.rs`
    - `src/doctor.rs`
    - `src/probe.rs`
    - `src/procs.rs`
    - `src/protocol.rs`
    - `src/protocol/client.rs`
    - `src/input/mapper.rs`
    - `src/input/mod.rs`
    - `src/hid/mod.rs`
    - `src/tui/render.rs`
    - `src/tui/theme.rs`
    - `src/tui/monitor.rs`
    - `src/bin/rog-tui.rs`
    - `nix/module.nix`
    - el empaquetado de `dist/`
  - **No se ejecutó nada:** ni `cargo test` ni la simulación. Los pasos para reproducir salen de leer el código (UNVERIFIED_RUNTIME).
