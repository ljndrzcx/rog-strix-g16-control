# Control de portátiles ASUS ROG/TUF

Vocabulario del dominio de este proyecto: energía, ventiladores, iluminación y teclas especiales de portátiles ROG/TUF. Sirve para que el código, la CLI, la TUI y las discusiones usen las mismas palabras para lo mismo.

## Equipo

**G614PR**:
El ASUS ROG Strix G16 de referencia: el único modelo probado en hardware real.
_Evitar_: G16 a secas

**Capacidad**:
Algo que un equipo concreto expone en el kernel y el proyecto puede controlar (perfiles, límite de carga, un ventilador con curva, Aura, LampArray, teclas). Se detecta y no se presupone; `rogctl caps` las lista.
_Evitar_: feature, soporte (a secas)

**N-KEY**:
El controlador USB interno del teclado ROG/TUF (vendor `0b05`, PIDs en `NKEY_PIDS`). Lleva el teclado, Aura y, en algunos modelos, LampArray.
_Evitar_: teclado ASUS (puede ser uno externo)

**No soportado**:
La respuesta a un comando sobre una capacidad que este equipo no tiene.

**EC**:
El controlador embebido del portátil, que decide la velocidad de los ventiladores cuando no hay una curva personalizada activa.
_Evitar_: BIOS, firmware (a secas)

## Energía

**Perfil**:
Uno de los tres modos de plataforma: `quiet`, `balanced` o `performance`. La TUI los muestra como Silencioso, Balanceado y Turbo, pero esas son solo etiquetas.
_Evitar_: silent, turbo, modo de energía, power profile

**Perfil AC** / **Perfil batería**:
El perfil que se aplica solo al conectar o desconectar el cargador.
_Evitar_: perfil de corriente, perfil enchufado

**Regla**:
Un bloque `[[rule]]` de la config. Sus condiciones (cargador, proceso, temperatura de CPU) se combinan con AND. Cuando una regla pasa a ser la ganadora (la última del archivo que coincide), el daemon aplica una vez sus acciones, que son comandos del protocolo y nunca de shell. Al dejar de coincidir vuelve el perfil AC/batería.
_Evitar_: automatización, trigger, perfil automático (para la regla en sí)

**Límite de carga**:
El porcentaje máximo (40–100) hasta el que se deja cargar la batería.
_Evitar_: battery limit, límite de batería, charge mode (es otro ajuste distinto)

**Límite de potencia**:
Un tope que el firmware impone a la CPU o a la GPU: PL1, PL2 o PL3 de la CPU, TGP, Dynamic Boost o la temperatura objetivo de la GPU.
_Evitar_: slider, atributo, power setting

**Modo MUX**:
Cómo se conecta la pantalla interna a las GPUs: `dedicated` (solo la dGPU) o `hybrid` (la iGPU, con la dGPU bajo demanda). Un cambio de modo no surte efecto hasta reiniciar.
_Evitar_: GPU switch, modo gráfico

**Reinicio pendiente**:
El estado en que un cambio ya aceptado, como el modo MUX, espera al próximo reinicio para surtir efecto.

## Ventiladores

**Ventilador**:
Uno de hasta tres canales de ventilación: `cpu`, `gpu` y, si el equipo lo tiene, `mid`.
_Evitar_: fan 1/2/3, pwm1/2/3

**Curva de ventilador**:
Ocho puntos (temperatura en °C, velocidad en %) que fijan la velocidad de un ventilador según la temperatura.
_Evitar_: fan table, perfil de ventilador

**Modo Auto**:
El estado en que el EC decide la velocidad y se ignora cualquier curva personalizada. "Restaurar Auto" vuelve a él.
_Evitar_: curva por defecto, reset de ventiladores

## Iluminación

**Efecto Aura**:
Una animación de color que el firmware del teclado ejecuta por sí solo. Se define por color, modo Aura, velocidad y zona.
_Evitar_: RGB a secas, "aura color", efecto (para referirse al modo)

**Modo Aura**:
El tipo de animación de un efecto Aura: `static`, `breathe`, `cycle`, `wave` o `pulse`.
_Evitar_: breath, efecto

**Zona**:
El área a la que se aplica un efecto Aura: `all`, `key1`–`key4` (los cuatro tramos del teclado) o `lightbar`.
_Evitar_: región, LED

**LED**:
Cada uno de los 8 puntos de luz con color propio: L0–L3 en el teclado y L4–L7 en la lightbar.
_Evitar_: leds8, lamp, lámpara, zona

**Lightbar**:
La barra de luz del chasis, separada del teclado.
_Evitar_: light strip, barra RGB

**Modo autónomo**:
El estado en que el firmware Aura controla los LEDs. Al desactivarlo, el host fija el color de cada LED.
_Evitar_: modo firmware, modo hardware

**Brillo del teclado**:
El nivel de retroiluminación, de 0 (apagado) a 3.
_Evitar_: aura brightness, kbd brightness

**Preset RGB**:
Una de las tres configuraciones de luz guardadas por el usuario (un efecto Aura o los colores de los 8 LEDs) que la TUI puede volver a cargar.
_Evitar_: slot, perfil RGB

## Teclas

**Tecla Copilot**:
La tecla que el teclado emite como LeftMeta+LeftShift+F23; el proyecto puede convertirla en Right Ctrl.
_Evitar_: tecla Windows, tecla IA

**M4** / **M5**:
Las dos teclas programables del teclado. Cada una tiene una acción: `cycle_profile`, `cycle_brightness`, `none` o un comando de shell.
_Evitar_: macro keys, hotkeys, teclas Armoury

## Servicio

**Daemon**:
`rog-g614d`, el único proceso con privilegios que toca el hardware. La CLI y la TUI le hacen peticiones.
_Evitar_: servidor, backend, asusd

**Modo directo**:
`rogctl` actuando sobre el hardware sin el daemon; requiere root y existe para probar sin el servicio en marcha.
_Evitar_: fallback, modo local

**Restaurar**:
Volver a aplicar el límite de carga, las curvas personalizadas, el último efecto de luz y el brillo del teclado, tras arrancar o salir de suspensión.
_Evitar_: reset (que es volver al modo Auto), reload

**Estado guardado**:
El último efecto de luz y el último brillo del teclado que el daemon recuerda para poder restaurarlos.
_Evitar_: persisted state, caché

**Telemetría**:
Las lecturas en vivo que muestra la TUI: RPM de los ventiladores, temperatura de la CPU, batería y perfil activo.
_Evitar_: stats, monitor
