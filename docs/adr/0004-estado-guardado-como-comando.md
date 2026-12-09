---
status: proposed
---

# El estado guardado es el último comando de luz, que se repite al restaurar

Para restaurar la luz y el brillo tras suspender o reiniciar, el daemon guarda en `/var/lib/rog-g614/state.json` el texto del último comando de luz y el del último de brillo, y los vuelve a ejecutar. No guarda una descripción estructurada del estado. Así el estado guardado nunca diverge de lo que el protocolo sabe aplicar y no necesita un esquema propio. A cambio, cualquier cambio en la gramática del protocolo debe seguir aceptando los comandos ya guardados, o el usuario pierde su luz al actualizar.

> Razones inferidas del código (`PersistedState` en `rog-g614d.rs`); el autor debe confirmarlas o corregirlas.
