---
status: superseded by 0005
---

# Daemon propio solo para el G614PR, en lugar de asusd/asusctl

El proyecto sustituye a `asusd`/`asusctl` por un daemon propio, ligero y escrito solo para el G614PR, en vez de contribuir a asusctl o envolverlo. Así puede usar las rutas exactas de este modelo (LampArray de 8 LEDs, teclas M4/M5, curvas de 3 ventiladores) sin la capa de compatibilidad multimodelo de asusctl. A cambio, ningún otro portátil está soportado y ambos servicios no pueden convivir: hay que detener `asusd` antes.

> Razones inferidas del README ("ligero", "hecho a medida", "reemplazo de asusd/asusctl"); el autor debe confirmarlas o corregirlas.
