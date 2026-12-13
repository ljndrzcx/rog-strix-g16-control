---
status: accepted
supersedes: 0001
---

# Soporte para portátiles ROG/TUF detectando capacidades, con el G614PR como referencia

El proyecto deja de ser exclusivo del G614PR y pasa a apuntar a los portátiles ROG/TUF en general, como alternativa a `asusd`/`asusctl`. No incorpora una capa por modelo: el daemon **detecta** en el kernel qué tiene cada equipo y solo ofrece eso (`rogctl caps`, módulo `caps`):

- perfiles, desde `platform_profile_choices`;
- límites de potencia y MUX, listando `asus-armoury` (en mainline desde Linux 6.19) en vez de usar una lista fija;
- ventiladores con curva, según los `pwmN_enable` que existan;
- batería y cargador, buscando en `power_supply` por `type`, sin contar los periféricos (`scope=Device`);
- Aura y LampArray, en los N-KEY internos (`hid::raw::NKEY_PIDS`, sacados de los alias de `hid_asus`), con el rol leído del descriptor;
- teclas M4/M5/Copilot, si existe el nodo evdev del N-KEY.

Un comando sobre hardware ausente responde `ERR no soportado en este equipo (…)`.

Consecuencias:
- El G614PR es el único equipo **probado**. Los demás modelos se marcan como "comunidad" hasta que alguien aporte un volcado (`rogctl probe`) o lo confirme.
- Se dejan fuera a propósito los periféricos externos (ratones, teclados Claymore, Ally) para no capturarlos ni escribirles.
- Si hiciera falta algo que no se pueda detectar (zonas Aura de un modelo concreto), se añadirá una tabla de *quirks* por `board_name`. No se crea vacía por adelantado.
- La gramática del protocolo no cambia (solo se añade `caps`), así que el estado guardado sigue siendo válido (ADR 0004).
