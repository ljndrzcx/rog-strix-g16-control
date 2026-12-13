---
status: proposed
---

# Lighting is controlled through direct hidraw, not the kernel LED class

The daemon sends the Aura effect (reports `0x5a`/`0x5d`), keyboard brightness, and the 8 LEDs (LampArray, HID page `0x59`) as raw HID reports to `/dev/hidraw*`, instead of using `asus-wmi`'s `asus::kbd_backlight` or a kernel driver. This reaches the modes, zones, and individual LEDs that the kernel does not expose for this model. The trade-off: the project depends on the undocumented ASUS packet format and needs permissions on the `hidraw` nodes.

> Reasons inferred from the code (`hid/aura.rs`, `hid/raw.rs`); the author should confirm or correct them.
