---
status: proposed
---

# Clientes sin privilegios hablan con el daemon por un socket Unix de texto

Solo el daemon (root) escribe en sysfs y hidraw. `rogctl` y la TUI le envían una línea de texto por `/run/rog-g614d.sock`, con permisos `0660` para un grupo POSIX, y reciben `OK`/`ERR` más un cuerpo. Se prefirió a D-Bus (lo que usa asusd) para no depender de un bus ni de bindings, y a dar permisos de escritura sysfs a cada usuario. A cambio, el control de acceso es tan grueso como el grupo del socket. Además, el modo directo de `rogctl` existe solo como vía de pruebas con `sudo`.

> Razones inferidas del código (`protocol.rs`, `nix/module.nix`); el autor debe confirmarlas o corregirlas.
