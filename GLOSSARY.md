# ASUS ROG/TUF laptop control

Domain vocabulary for this project: power, fans, lighting, and special keys on ROG/TUF laptops. It keeps the code, CLI, TUI, and discussions using the same words for the same things.

## Machine

**G614PR**:
The reference ASUS ROG Strix G16: the only model tested on real hardware.
_Avoid_: bare "G16"

**Capability**:
A hardware feature a specific machine exposes in the kernel (profiles, charge limit, a fan with a curve, Aura, LampArray, keys). The daemon detects capabilities instead of assuming them; `rogctl caps` lists them.
_Avoid_: feature, bare "support"

**N-KEY**:
The laptop keyboard's internal USB controller (vendor `0b05`, PIDs in `NKEY_PIDS`). It carries the keyboard, Aura, and, on some models, LampArray.
_Avoid_: ASUS keyboard (could be an external one)

**Not supported**:
The reply to a command targeting a capability this machine lacks.

**EC**:
The laptop's embedded controller, which controls fan speed when no custom curve is active.
_Avoid_: BIOS, bare "firmware"

## Power

**Profile**:
One of three platform modes: `quiet`, `balanced`, or `performance`. The TUI labels them Quiet, Balanced, and Turbo.
_Avoid_: silent, turbo, power mode, power profile

**AC profile** / **Battery profile**:
The profile `rogd` applies automatically when you plug in or unplug the charger.
_Avoid_: plugged profile, current profile

**Rule**:
A `[[rule]]` block in the config. Its conditions (charger, process, CPU temperature) combine with AND. When a rule wins (the last matching one in the file), the daemon applies its actions once; actions are protocol commands, never shell commands. When it stops matching, the AC or battery profile returns.
_Avoid_: automation, trigger, automatic profile (for the rule itself)

**Charge limit**:
The maximum percentage (40–100) the battery can charge to.
_Avoid_: battery limit, charge mode (a different setting)

**Power limit**:
A cap the firmware imposes on the CPU or GPU: CPU PL1, PL2, or PL3, TGP, Dynamic Boost, or the GPU target temperature.
_Avoid_: slider, attribute, power setting

**MUX mode**:
How the internal display connects to the GPUs: `dedicated` (dGPU only) or `hybrid` (iGPU, with dGPU on demand). A mode change takes effect after reboot.
_Avoid_: GPU switch, graphics mode

**Pending reboot**:
State where an accepted change, such as MUX mode, waits for the next reboot to take effect.

## Fans

**Fan**:
One of up to three cooling channels: `cpu`, `gpu`, and, if present, `mid`.
_Avoid_: fan 1/2/3, pwm1/2/3

**Fan curve**:
Eight points (temperature in °C, speed in %) that set fan speed by temperature.
_Avoid_: fan table, fan profile

**Auto mode**:
State where the EC controls fan speed and ignores custom curves. "Restore Auto" returns to it.
_Avoid_: default curve, fan reset

## Lighting

**Aura effect**:
A color animation the keyboard firmware runs on its own. Color, Aura mode, speed, and zone define it.
_Avoid_: bare RGB, "aura color", effect (when meaning the mode)

**Aura mode**:
The animation type of an Aura effect: `static`, `breathe`, `cycle`, `wave`, or `pulse`.
_Avoid_: breath, effect

**Zone**:
The area an Aura effect applies to: `all`, `key1`–`key4` (the four keyboard segments), or `lightbar`.
_Avoid_: region, LED

**LED**:
Each of the 8 light points with its own color: L0–L3 on the keyboard and L4–L7 on the lightbar.
_Avoid_: leds8, lamp, zone

**Lightbar**:
The chassis light bar, separate from the keyboard.
_Avoid_: light strip, RGB bar

**Autonomous mode**:
State where the Aura firmware controls the LEDs. When off, the host sets each LED's color.
_Avoid_: firmware mode, hardware mode

**Keyboard brightness**:
The backlight level, from 0 (off) to 3.
_Avoid_: aura brightness, kbd brightness

**RGB preset**:
One of three user-saved lighting setups (an Aura effect or 8-LED colors) that the TUI can reload.
_Avoid_: slot, RGB profile

## Keys

**Copilot key**:
The key the keyboard emits as LeftMeta+LeftShift+F23; `rogd` can remap it to Right Ctrl.
_Avoid_: Windows key, AI key

**M4** / **M5**:
The keyboard's two programmable keys. Each runs an action: `cycle_profile`, `cycle_brightness`, `none`, or a shell command.
_Avoid_: macro keys, hotkeys, Armoury keys

## Service

**Daemon**:
`rogd`, the only privileged process that touches the hardware. The CLI and TUI send it requests.
_Avoid_: server, backend, asusd

**Direct mode**:
`rogctl` acting on the hardware without the daemon. It requires root and exists to test without the service running.
_Avoid_: fallback, local mode

**Restore**:
Reapplying the charge limit, custom curves, last lighting effect, and keyboard brightness after boot or resume from suspend.
_Avoid_: reset (which means returning to Auto mode), reload

**Saved state**:
The last lighting effect and keyboard brightness the daemon stores so it can restore them.
_Avoid_: persisted state, cache

**Telemetry**:
The live readings the TUI shows: fan RPM, CPU temperature, battery, and active profile.
_Avoid_: stats, monitor
