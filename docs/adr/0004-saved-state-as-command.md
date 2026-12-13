---
status: proposed
---

# Saved state is the last lighting command, replayed on restore

To restore lighting and brightness after suspend or reboot, the daemon stores the text of the last lighting and brightness commands in `/var/lib/rog-g614/state.json` and replays them. It does not store a structured state representation. This keeps saved state aligned with what the protocol accepts and avoids a separate schema. The trade-off: protocol grammar changes must keep accepting saved commands, or users lose their lighting on upgrade.

> Reasons inferred from the code (`PersistedState` in `rog-g614d.rs`); the author should confirm or correct them.
