---
status: accepted
supersedes: 0001
---

# ROG/TUF laptop support by detecting capabilities, with the G614PR as reference

The project is no longer exclusive to the G614PR and now targets ROG/TUF laptops in general, as an alternative to `asusd`/`asusctl`. It adds no per-model layer: the daemon **detects** in the kernel what each machine has and offers only that (`rogctl caps`, `caps` module):

- profiles, from `platform_profile_choices`;
- power limits and MUX, by listing `asus-armoury` (in mainline since Linux 6.19) instead of using a fixed list;
- fans with curves, according to the `pwmN_enable` files that exist;
- battery and charger, by searching `power_supply` by `type`, without counting peripherals (`scope=Device`);
- Aura and LampArray, on the internal N-KEY devices (`hid::raw::NKEY_PIDS`, taken from the `hid_asus` aliases), with the role read from the descriptor;
- M4/M5/Copilot keys, if the N-KEY evdev node exists.

A command on absent hardware replies `ERR not supported on this machine (…)`.

Consequences:
- The G614PR is the only **tested** machine. We mark other models "community" only after someone contributes a dump (`rogctl probe`) or confirms them.
- The daemon ignores external peripherals (mice, Claymore keyboards, Ally) so it neither captures nor writes to them.
- We will add a *quirks* table keyed by `board_name` only if an undetectable quirk arises (such as model-specific Aura zones), not empty up front.
- The protocol grammar stays unchanged (adding only `caps`), so saved state remains valid (ADR 0004).
