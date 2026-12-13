---
status: superseded by 0005
---

# A dedicated daemon for the G614PR only, instead of asusd/asusctl

The project replaces `asusd`/`asusctl` with a lightweight daemon written only for the G614PR, rather than contributing to or wrapping `asusctl`. This lets it use the model's exact paths (8-LED LampArray, M4/M5 keys, 3-fan curves) without `asusctl`'s multi-model compatibility layer. The trade-off: it supports no other laptop, and the two services cannot coexist, so you must stop `asusd` first.

> Reasons inferred from the README ("lightweight", "purpose-built", "asusd/asusctl replacement"); the author should confirm or correct them.
