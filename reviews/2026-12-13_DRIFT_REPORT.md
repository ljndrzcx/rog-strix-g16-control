# EGM drift report: rogd (2026-12-13)

Scope: the 8 `EGM.md` contracts merged in shwk1/rogd#4. Compared against `upstream/main` at 9195941. The only `src/` change since the contracts were written is 72d86cc, which turned two error strings in `src/protocol/command.rs` into English.

Each contract is split into two parts:
- **A. Documented but not in the code:** the contract claims something the code does not do.
- **B. Code not documented:** behaviour a reader needs, but the contract does not state it.

Within each part, findings are listed in priority order, highest first.

Method: a script checked that every public item, `rogctl` and `rogd` flag, config key, and protocol verb appears in its contract, and found 0 gaps. A Sonnet checker then read every source file in full, contract by contract, one checker at a time. I re-read the code for every Medium finding myself. Nothing was compiled or run.

Totals:

| Part | High | Medium | Low | Total |
|---|---|---|---|---|
| A. Documented but not in the code | 0 | 7 | 8 | 15 |
| B. Code not documented | 0 | 9 | 23 | 32 |

## src/bin/EGM.md

### A. Documented but not in the code

*   **[Medium] Unexplained deviation**: Rejected requests are logged with client text.
    *   Design: src/bin/EGM.md:24 "Non-UTF-8 or unparseable lines get `ERR` and are not logged verbatim".
    *   Code: src/bin/rogd.rs:662-663 logs `petición rechazada: {err}`. `err` embeds the input: src/protocol/command.rs:200 `Comando desconocido: '{other}'`, and the test at rogd.rs:1236 expects `Comando desconocido: 'bogus'`.
    *   Priority: A reader would assume client-controlled text never reaches the journal. It does, with no 120-character cap.
    *   Proposed action: Code change (log only the error kind), or Design correction.
*   **[Medium] Unexplained deviation**: Recovery after resume is attributed to the retry loops.
    *   Design: src/bin/EGM.md:30 "recovery after resume relies on the retry loops below".
    *   Code:
        *   The loops only restart the Copilot remapper and the hotkey listeners (rogd.rs:162-214).
        *   Charge limit, fans and RGB come back through the NixOS `rogd-resume` unit, which runs `rogctl restore` (nix/module.nix:203-216).
        *   `dist/rogd.service` has no resume unit.
    *   Priority: Someone installing from `dist/` gets no restore after suspend, while the contract suggests recovery is automatic.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: The imported-module list is incomplete.
    *   Design: src/bin/EGM.md:4.
    *   Code:
        *   rogd.rs:17-25 also imports `config`, `procs`, `battery`, `fans` and `profile`.
        *   rogctl.rs:6-12 also imports `caps`, `doctor`, `migrate` and `probe`.
    *   Priority: Wording only.
    *   Proposed action: Design correction.

### B. Code not documented

*   **[Medium] Unexplained deviation**: `restore` always replies `OK`.
    *   Design: src/bin/EGM.md:11, :30 (no error behaviour stated).
    *   Code:
        *   rogd.rs:675-677 replies `OK` unconditionally.
        *   `restore_hardware_state` discards the results of `enable_custom_curves`, the saved aura command, `set_kbd_brightness` and `set_aura_effect` (rogd.rs:278, 289, 293, 297).
    *   Priority: The NixOS `rogd-resume` unit (`Restart=on-failure`, module.nix:213) can never see a failure, so its retry never fires.
    *   Proposed action: Code change (return `ERR` when a step fails), or Design correction.
*   **[Low] Unexplained deviation**: `rogctl restore` and `rogctl rules` fail without the daemon.
    *   Design: src/bin/EGM.md:36.
    *   Code: rogctl.rs:115-123 falls back to `execute`, and command.rs:223-224 returns `Err("restore requiere el daemon rogd")`.
    *   Priority: It explains exit code 1 with no daemon running.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: Default paths, group and starting brightness are not stated.
    *   Design: src/bin/EGM.md:21, :29, :40.
    *   Code:
        *   config.rs:63-65 sets `/run/rogd.sock`, `wheel` and `/var/lib/rogd/state.json`.
        *   rogd.rs:135 starts the brightness counter at 2 when unset.
    *   Priority: Callers need these to find the socket and know who has access.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: Hotkey details are missing.
    *   Design: src/bin/EGM.md:33-34.
    *   Code:
        *   `cycle_profile` sleeps 80 ms, and treats an unreadable profile as a firmware cycle and does nothing (rogd.rs:550-560).
        *   A failure to spawn a custom action is ignored, and the action has no timeout (rogd.rs:590).
    *   Priority: Matters to anyone writing `m4_action` strings.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: Argument parsing details are missing.
    *   Design: src/bin/EGM.md:8-9.
    *   Code:
        *   `--sys-root=dir` is accepted (sysfs/mod.rs:51-56).
        *   `/`, a non-directory or a second call exit 2 (mod.rs:42-48, rogd.rs:101-104).
        *   A trailing `--config` with no value is ignored (rogd.rs:106-110).
    *   Priority: Easy to get wrong when scripting simulation runs.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: The first rule evaluation happens after the first 3 s sleep.
    *   Design: src/bin/EGM.md:31.
    *   Code: rogd.rs:149-157 sleeps before the first `engine.step`. Startup runs `apply_power_profile` and then `restore_hardware_state` (rogd.rs:139-140).
    *   Priority: Ordering detail for debugging startup.
    *   Proposed action: Design correction.

## src/protocol/EGM.md

### A. Documented but not in the code

*   **[Medium] Unexplained deviation**: The NotFound error text changed upstream after the contract was written.
    *   Design: src/protocol/EGM.md:68 "maps `io::ErrorKind::NotFound` to `no soportado en este equipo (<err>)`".
    *   Code: upstream/main src/protocol/command.rs:217 `not supported on this machine ({err})`, changed in 72d86cc.
    *   Priority: Scripts and tests that match the documented string would break. This is the only finding caused by a code change after the contracts were merged.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: The contract says replies are in Spanish, but the language is mixed.
    *   Design: src/protocol/EGM.md:72 "Reply messages are in Spanish".
    *   Code:
        *   The `status` text is English (src/protocol.rs:16, :24).
        *   The client error is English (client.rs:47).
        *   Since 72d86cc, `Invalid profile` and `not supported on this machine` are English too. The rest stays Spanish.
    *   Priority: Matters to anyone localising or matching replies.
    *   Proposed action: Design correction.

### B. Code not documented

*   **[Medium] Unexplained deviation**: `aura leds` always uses intensity 255.
    *   Design: src/protocol/EGM.md:46, :79.
    *   Code: command.rs:277 `.map(|&(id, c)| (id, c, 255))`.
    *   Priority: A caller cannot dim per-LED colours with this command and is not told so.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: `aura color` sends a black secondary colour, and its reply prints Rust `Debug` names.
    *   Design: src/protocol/EGM.md:47.
    *   Code: command.rs:282-283.
    *   Priority: Two-colour modes are unreachable through this command.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: Success reply strings are not documented.
    *   Design: src/protocol/EGM.md:23.
    *   Code: command.rs:229-283, for example `Límite de carga ajustado a N%` and the `mux get` format.
    *   Priority: These replies are what scripts parse.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: The 5 s timeout applies to each read or write, and `connect` has no timeout.
    *   Design: src/protocol/EGM.md:55, :76.
    *   Code: client.rs:19-21 sets the timeouts after `connect`.
    *   Priority: A daemon that sends data slowly can hold a client longer than 5 s.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: Parse error and usage texts are not documented, and `USO_AURA` omits `[intensidad]`.
    *   Design: src/protocol/EGM.md:57-64.
    *   Code: command.rs:13, :95-200.
    *   Priority: This is the error vocabulary `rogctl` shows users.
    *   Proposed action: Design correction (also a one-line Code change to `USO_AURA`).

## src/EGM.md

### A. Documented but not in the code

*   **[Medium] Unexplained deviation**: `migrate --write` overwrites an unreadable config without making a `.bak`.
    *   Design: src/EGM.md:68 "an existing file is copied to `<path>.bak` first".
    *   Code: migrate.rs:209 `read_to_string(...).ok()` treats a non-UTF-8 or unreadable file as missing. The copy at :248 is skipped, and :253 overwrites the file. This is the same issue as audit finding #2.
    *   Priority: The contract promises a backup that is not made, and the user loses their config.
    *   Proposed action: Code change.
*   **[Low] Unexplained deviation**: Unknown `.ron` keys are dropped without a note.
    *   Design: src/EGM.md:66 "everything else is added to `notes`".
    *   Code: migrate.rs:81-101 adds notes only for known keys with bad values, bad curves, and size or read errors.
    *   Priority: Wording only.
    *   Proposed action: Design correction.

### B. Code not documented

*   **[Low] Unexplained deviation**: `doctor` also runs `Capabilities::detect()`, which scans sysfs, hidraw and evdev.
    *   Design: src/EGM.md:79.
    *   Code: doctor.rs:149.
    *   Priority: The contract's side-effect list is incomplete.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: Config sections are positional.
    *   Design: src/EGM.md:53, :57.
    *   Code:
        *   After `[[rule]]`, every key is read as a rule key, so a top-level key placed there fails as "unknown key" (config.rs:102-115).
        *   Any other `[section]` header switches back to top-level keys (config.rs:138-160).
    *   Priority: Matters to anyone editing config files.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: `probe` does not count missing files as skipped, but does count failed writes.
    *   Design: src/EGM.md:71.
    *   Code: probe.rs:61 (missing files) and :75-80 (failed writes).
    *   Priority: Affects how the counts are read.
    *   Proposed action: Design correction.

## EGM.md (repository root)

### A. Documented but not in the code

*   **[Medium] Unexplained deviation**: The contract says only `rogd` writes hardware, but `rogctl` also writes directly when the daemon is down.
    *   Design: EGM.md:4 "The `rogd` daemon is the only process meant to write hardware state".
    *   Code:
        *   rogctl.rs:115-123 falls back to `cmd.execute()`.
        *   command.rs:213 says the daemon and `rogctl`'s direct mode share `execute`.
        *   doctor.rs:113 says `rogctl` will act directly.
    *   Priority: A reader would assume every hardware write goes through the daemon.
    *   Proposed action: Design correction.
*   **[Medium] Unexplained deviation**: The diagram shows `rogd-resume` as a general client, but only the NixOS module installs it.
    *   Design: EGM.md:11, :23.
    *   Code: nix/module.nix:203-216. A grep of `dist/` for `resume`, `restore` and `sleep` found nothing.
    *   Priority: Packagers for Arch, deb or RPM would assume restore after suspend ships with the package.
    *   Proposed action: Design correction (mark it NixOS-only).
*   **[Low] Unexplained deviation**: The contract says features follow detected capabilities, but `execute` never checks them.
    *   Design: EGM.md:32.
    *   Code: command.rs:214-219. Missing hardware shows up as a `NotFound` error, and `Capabilities` is used only by `caps`, `doctor` and the TUI.
    *   Priority: Affects where a new feature's gating should go.
    *   Proposed action: Design correction.

### B. Code not documented

*   **[Medium] Unexplained deviation**: Dependencies and the release build profile are not listed.
    *   Design: EGM.md:4.
    *   Code: Cargo.toml:24-34 lists crossterm 0.28, ratatui 0.29, serde 1 and serde_json 1, and sets `opt-level="z"`, LTO, `codegen-units=1` and strip.
    *   Priority: These are top-level build facts.
    *   Proposed action: Design correction.
*   **[Medium] Unexplained deviation**: The CI `release` job is not mentioned.
    *   Design: EGM.md:42-44.
    *   Code: .github/workflows/ci.yml:13-60. On a `v*` tag it builds the release binaries, writes `SHA256SUMS` and creates a GitHub Release.
    *   Priority: The release procedure exists but is not described anywhere.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: `flake.nix` is not mentioned.
    *   Design: EGM.md:23.
    *   Code: flake.nix:13-45 defines the package, `apps.default` and `apps.tui`, a devShell, and `nixosModules.default`.
    *   Priority: It is the Nix entry point.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: `config.example.toml` and the package install paths are not mentioned.
    *   Design: EGM.md:23.
    *   Code:
        *   migrate.rs:15 embeds `config.example.toml` with `include_str!`.
        *   Cargo.toml:47-56, dist/arch/PKGBUILD:39-44 and dist/rpm/rogd.spec:32-36 install it as `/etc/rogd/config.toml`.
        *   The deb package sets `conflicts = "asusctl"`.
    *   Priority: Useful for packagers.
    *   Proposed action: Design correction.

## src/tui/EGM.md

### A. Documented but not in the code

*   **[Low] Unexplained deviation**: The contract lists `s` as a key that changes hardware, but it only saves a preset file.
    *   Design: src/tui/EGM.md:46 "Aura `Enter`, `l`, `m`, `s`/preset load".
    *   Code: mod.rs:162-164 calls `save_preset`, and state.rs:479-505 writes the file and sends no command.
    *   Priority: A reader could think `s` talks to the daemon.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: Not every hardware key goes through `run_cmd`. The `a` key calls `cmd_runner` directly, and Fans `r` is missing from the list.
    *   Design: src/tui/EGM.md:46.
    *   Code: state.rs:576-597; mod.rs:325-328.
    *   Priority: Wording only; line 60 of the contract already describes `a` correctly.
    *   Proposed action: Design correction.

### B. Code not documented

*   **[Medium] Unexplained deviation**: The terminal is not restored after setup or input errors.
    *   Design: src/tui/EGM.md:66 says only a normal exit or a draw error restores the terminal.
    *   Code:
        *   The `?` operators at mod.rs:37-41 and :53-54 return before the only restore, at :84-87.
        *   This is the same issue as audit finding #10.
    *   Priority: A reader would assume every error path is safe for the terminal.
    *   Proposed action: Code change.
*   **[Medium] Unexplained deviation**: There is no global key map. Missing from the contract:
    *   `Tab`/`BackTab`
    *   `F1`-`F4`
    *   `h`/`j`/`k`
    *   Fans `f` and `r`
    *   Aura `Enter` on rows 8 and 9

    *   Design: src/tui/EGM.md:43-46, :56-58.
    *   Code: mod.rs:90-331 (`Tab` at :101, `F(1..=4)` at :109); render.rs:692-714 shows the hints on screen.
    *   Priority: Nobody can learn the full key map from the contract.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: Direct RGB sends do not clear `pending_rgb_cmd`, so a stale live command can override them afterwards.
    *   Design: src/tui/EGM.md:52.
    *   Code: state.rs:448-456; mod.rs:148-183.
    *   Priority: An ordering trap for anyone changing RGB sends.
    *   Proposed action: Design correction (or Code change).
*   **[Low] Unexplained deviation**: Monitor rows and labels are not documented. Only series with data are drawn, the GPU row is labelled "AMD GPU", and the battery title has three forms.
    *   Design: src/tui/EGM.md:54.
    *   Code: render.rs:649-689.
    *   Priority: Presentation detail.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: The fallback fan curve and the preset file format are not documented.
    *   Design: src/tui/EGM.md:61-62, :73-74.
    *   Code: state.rs:479-513, :647-673.
    *   Priority: Needed by anyone editing the preset file by hand.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: `run_tui` also runs from `rogctl tui`.
    *   Design: src/tui/EGM.md:1, :4.
    *   Code: rogctl.rs:36-37.
    *   Priority: The contract does not list all callers.
    *   Proposed action: Design correction.

## src/input/EGM.md

### A. Documented but not in the code

*   **[Medium] Unexplained deviation**: A repeated Copilot chord frame sends RightCtrl down again and also passes LeftMeta and LeftShift down through.
    *   Design: src/input/EGM.md:41 "with no extra RightCtrl-down chord emission".
    *   Code:
        *   mapper.rs:39 skips the chord path when `copilot_active` is set.
        *   The `(KEY_F23,1)` event then reaches :106-109, which pushes `RIGHTCTRL 1`.
        *   The test at :221-223 asserts `[LEFTMETA 1, LEFTSHIFT 1, RIGHTCTRL 1]`, while its own comment says "doesn't emit RCtrl again".
    *   Priority: Super+Shift leaks to the desktop on a repeated frame. Both the contract and the test comment state the opposite intent.
    *   Proposed action: Code change (the intent is recorded in two places), or Design correction.

### B. Code not documented

*   **[Low] Unexplained deviation**: The modifier swallow flags have a lifetime. A stale flag drops the next real LeftMeta or LeftShift release.
    *   Design: src/input/EGM.md:37, :40.
    *   Code: mapper.rs:43-44, :76-77, :89-104.
    *   Priority: A stale flag can eat a legitimate key release.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: `event_path` is relocated by `sys_path("/dev/input")`.
    *   Design: src/input/EGM.md:34, :45.
    *   Code: evdev.rs:102.
    *   Priority: Relevant to `--sys-root` and the test fakes.
    *   Proposed action: Design correction.

## src/sysfs/EGM.md

### A. Documented but not in the code

No drift detected.

### B. Code not documented

*   **[Medium] Unexplained deviation**: The public `attr_dir` does not validate the name. The `../..` filter exists only in `read_attr_from`.
    *   Design: src/sysfs/EGM.md:17, :64.
    *   Code: armoury.rs:20-22. `write_attr` is safe only because `read_attr` runs first (:101-106).
    *   Priority: A new caller of `attr_dir` could write outside the armoury root.
    *   Proposed action: Design correction (or a Code change that moves the filter into `attr_dir`).
*   **[Low] Unexplained deviation**: The `minutes_left` formula and the meaning of `charging` are not documented.
    *   Design: src/sysfs/EGM.md:28-29, :75.
    *   Code: battery.rs:77-88.
    *   Priority: Needed by anyone changing the estimate.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: `find_hwmon` returns the first match in unsorted directory order.
    *   Design: src/sysfs/EGM.md:35, :95.
    *   Code: fans.rs:53-64.
    *   Priority: With two hwmons of the same name, the result depends on the filesystem.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: Some error details are not documented.
    *   Design: src/sysfs/EGM.md:35-45, :80, :88.
    *   Code:
        *   fans.rs:159: a missing `pwmN_enable` file surfaces as the raw I/O error.
        *   sysfs/mod.rs:43-46: the error strings of `set_process_root`.
        *   profile.rs:54: `read_choices` splits on whitespace.
    *   Priority: Detail only.
    *   Proposed action: Design correction.

## src/hid/EGM.md

### A. Documented but not in the code

*   **[Low] Unexplained deviation**: Discovery returns an empty list only when the HID root cannot be read; a failure on one device just skips that device.
    *   Design: src/hid/EGM.md:13 "returns an empty `Vec` on any read failure".
    *   Code: raw.rs:59-61 (empty list), :71-73 and :83-85 (`continue` past the device).
    *   Priority: Wording only; lines 46-47 of the contract already state the per-device rule.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: Not every public `aura` function opens the device. The `build_*` functions, `from_hex` and the empty `set_lamparray_multi` call open nothing.
    *   Design: src/hid/EGM.md:82.
    *   Code: aura.rs:129-225, :269-271.
    *   Priority: Overgeneralised wording.
    *   Proposed action: Design correction.

### B. Code not documented

*   **[Low] Unexplained deviation**: `AuraSpeed::as_str` and `AuraZone::as_str` are public but undocumented.
    *   Design: src/hid/EGM.md:21-23.
    *   Code: aura.rs:56-62, :88-97.
    *   Priority: Callers need the canonical names.
    *   Proposed action: Design correction.
*   **[Low] Unexplained deviation**: `hidraw_path` is relocated by `sys_path("/dev")`.
    *   Design: src/hid/EGM.md:81-82.
    *   Code: raw.rs:91.
    *   Priority: Relevant to `--sys-root` and the test fakes.
    *   Proposed action: Design correction.
