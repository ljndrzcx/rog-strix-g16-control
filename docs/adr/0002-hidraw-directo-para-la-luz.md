---
status: proposed
---

# La iluminación se controla por hidraw directo, no por la clase LED del kernel

El efecto Aura (informes `0x5a`/`0x5d`), el brillo del teclado y los 8 LEDs (LampArray, página HID `0x59`) se envían como informes HID crudos a `/dev/hidraw*`, en lugar de usar `asus::kbd_backlight` de asus-wmi o un driver del kernel. Así se puede llegar a los modos, la zona y los LEDs individuales que el kernel no expone para este modelo. A cambio, el proyecto depende del formato de paquetes ASUS, que no está documentado, y necesita permisos sobre los nodos hidraw.

> Razones inferidas del código (`hid/aura.rs`, `hid/raw.rs`); el autor debe confirmarlas o corregirlas.
