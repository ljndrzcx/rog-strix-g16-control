---
status: proposed
---

# Unprivileged clients talk to the daemon over a text Unix socket

Only the daemon (root) writes to `sysfs` and `hidraw`. `rogctl` and the TUI send one line of text over `/run/rog-g614d.sock` (`0660` permissions for a POSIX group) and receive `OK` or `ERR` plus a body. We chose a Unix socket over D-Bus (which `asusd` uses) to avoid bus dependencies and bindings, and over granting `sysfs` write permissions to every user. The trade-off: access control is only as fine-grained as the socket's group. `rogctl`'s direct mode exists only for testing with `sudo`.

> Reasons inferred from the code (`protocol.rs`, `nix/module.nix`); the author should confirm or correct them.
