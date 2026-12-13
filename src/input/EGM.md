# Input Subsystem (src/input)

## Overview
The `input` module handles Linux evdev keyboard input for ASUS laptops. `evdev` finds the relevant `/dev/input/event*` nodes through sysfs, reads and writes raw `input_event` structs, grabs devices exclusively, and creates a virtual uinput keyboard. `mapper` is a pure state machine with no I/O. It converts the Copilot key chord (LeftMeta + LeftShift + F23) into RightCtrl. Together they let a caller grab the physical keyboard, pass each event through the mapper, and re-emit the result through the virtual keyboard. This module does not itself loop, grab, or reconnect; callers do that. Device identification reuses the N-KEY allow-list from the HID component ([../hid/EGM.md](../hid/EGM.md)).

## Interface
- `pub mod evdev`, `pub mod mapper`: the two submodules [src/input/mod.rs:evdev] [src/input/mod.rs:mapper].
- Constants `EV_SYN` (0x00), `EV_KEY` (0x01), `SYN_REPORT` (0x00) are event type and code values [src/input/evdev.rs:EV_SYN] [src/input/evdev.rs:EV_KEY] [src/input/evdev.rs:SYN_REPORT].
- Key code constants: `KEY_LEFTSHIFT` 42, `KEY_RIGHTCTRL` 97, `KEY_LEFTMETA` 125, `KEY_PROG1` 148, `KEY_F16` 186, `KEY_F23` 193, `KEY_PROG3` 202, `KEY_PROG4` 203 [src/input/evdev.rs:KEY_LEFTSHIFT] [src/input/evdev.rs:KEY_RIGHTCTRL] [src/input/evdev.rs:KEY_LEFTMETA] [src/input/evdev.rs:KEY_PROG1] [src/input/evdev.rs:KEY_F16] [src/input/evdev.rs:KEY_F23] [src/input/evdev.rs:KEY_PROG3] [src/input/evdev.rs:KEY_PROG4].
- `InputEvent`: `#[repr(C)]` mirror of the Linux x86_64 `struct input_event` with fields `tv_sec`, `tv_usec`, `type_`, `code`, `value` [src/input/evdev.rs:InputEvent].
- `InputDeviceInfo`: description of a discovered node (`event_path`, `name`, `vendor`, `product`, `is_keyboard`) [src/input/evdev.rs:InputDeviceInfo].
- `discover_asus_inputs() -> Vec<InputDeviceInfo>`: lists ASUS N-KEY and `Asus WMI hotkeys` event nodes, using `hid::raw::is_nkey` ([../hid/EGM.md](../hid/EGM.md)) [src/input/evdev.rs:discover_asus_inputs].
- `grab_device(file, grab) -> io::Result<()>`: takes or releases an exclusive grab on an open event device [src/input/evdev.rs:grab_device].
- `read_event(file) -> io::Result<InputEvent>`: reads one event from a file [src/input/evdev.rs:read_event].
- `VirtualKeyboard`: wrapper around a uinput file handle [src/input/evdev.rs:VirtualKeyboard].
  - `create(device_name) -> io::Result<Self>`: creates the virtual keyboard [src/input/evdev.rs:VirtualKeyboard::create].
  - `emit(type_, code, value)`: writes one event [src/input/evdev.rs:VirtualKeyboard::emit].
  - `emit_key(code, value)`: writes an `EV_KEY` event followed by `EV_SYN`/`SYN_REPORT` [src/input/evdev.rs:VirtualKeyboard::emit_key].
- `KeyOut { code, value }`: output key event; `value` is 0 up, 1 down, 2 repeat [src/input/mapper.rs:KeyOut].
- `CopilotMapper`: Copilot chord state machine [src/input/mapper.rs:CopilotMapper].
  - `new()`: returns the default (all flags false) state [src/input/mapper.rs:CopilotMapper::new].
  - `process_frame(&[(code, value)]) -> Vec<KeyOut>`: handles the keys of one `SYN_REPORT` frame [src/input/mapper.rs:CopilotMapper::process_frame].
  - `process(code, value) -> Vec<KeyOut>`: handles a single key event [src/input/mapper.rs:CopilotMapper::process].

## Invariants
- `InputEvent` is 24 bytes: two `i64` timestamps, `u16` type, `u16` code, `i32` value. `read_event` reads exactly that size, and a short read returns `UnexpectedEof` [src/input/evdev.rs:InputEvent] [src/input/evdev.rs:read_event] [src/input/evdev.rs:tests::read_event_decodes_struct_and_eof].
- `VirtualKeyboard::emit` writes events with `tv_sec = 0` and `tv_usec = 0` [src/input/evdev.rs:VirtualKeyboard::emit].
- Discovery only considers entries under `/sys/class/input` whose names start with `event`. A node is kept only if `hid::raw::is_nkey(vendor, product)` is true or its name contains `Asus WMI hotkeys`. Vendor and product are trimmed and lower-cased [src/input/evdev.rs:discover_asus_inputs] [src/input/evdev.rs:tests::discovers_nkey_and_wmi_nodes].
- Missing or unreadable sysfs attributes become empty strings. If the sysfs directory cannot be read, discovery returns an empty list [src/input/evdev.rs:discover_asus_inputs].
- `is_keyboard` is true only for an N-KEY node whose `capabilities/led` file exists and whose trimmed content is not `"0"`. WMI hotkey nodes are never marked keyboard [src/input/evdev.rs:discover_asus_inputs].
- Discovery results are sorted by `event_path`. `event_path` is built under `sys_path("/dev/input")`, so it is relocated under a fake root [src/input/evdev.rs:discover_asus_inputs].
- `grab_device` passes 1 to grab and 0 to release. A negative ioctl return becomes the OS error [src/input/evdev.rs:grab_device].
- The virtual keyboard enables `EV_KEY`, `EV_SYN` and key codes 1 through 255. It identifies as bus 0x03 (USB), vendor 0x0b05, product 0x9999, version 1. The device name is truncated to 79 bytes, keeping a NUL terminator. Any failed ioctl returns the OS error and no device is created [src/input/evdev.rs:VirtualKeyboard::create].
- The uinput path goes through `sys_path`, so it is redirected under a fake root in tests (`NotFound` there) [src/input/evdev.rs:VirtualKeyboard::create] [src/input/evdev.rs:tests::uinput_goes_through_sys_path_never_the_real_device].
- Chord frame: `process_frame` treats a frame as the Copilot chord only if it contains (`KEY_LEFTMETA`,1), (`KEY_LEFTSHIFT`,1) and (`KEY_F23`,1) and the mapper is not already active. It then emits only `KEY_RIGHTCTRL` down, plus the other events of the frame processed individually. The three chord events are not forwarded, so LeftMeta and LeftShift are never emitted [src/input/mapper.rs:CopilotMapper::process_frame] [src/input/mapper.rs:more_tests::frame_chord_forwards_other_keys_and_ignores_when_active] [src/input/mapper.rs:tests::handles_g614pr_captured_frame_without_leaking_super].
- Sequential chord: if `KEY_F23` down arrives while LeftMeta and LeftShift are both down and the mapper is inactive, the mapper emits LeftShift up, LeftMeta up, then RightCtrl down [src/input/mapper.rs:CopilotMapper::process].
- The later releases of LeftMeta and LeftShift after a chord are swallowed once each. The swallow flags stay set until that release arrives, so if the physical release is lost, the next real LeftMeta or LeftShift release is dropped instead [src/input/mapper.rs:CopilotMapper::process] [src/input/mapper.rs:tests::remaps_copilot_chord_to_right_ctrl_with_combo].
- `KEY_F23` down or repeat (value 1 or 2) is suppressed while active. `KEY_F23` up while active emits RightCtrl up and clears the active flag [src/input/mapper.rs:CopilotMapper::process].
- A bare `KEY_F23` down (no chord) also emits RightCtrl down and sets active. A bare `KEY_F23` up always emits RightCtrl up, even if not active. `KEY_F23` repeat while inactive passes through unchanged [src/input/mapper.rs:CopilotMapper::process] [src/input/mapper.rs:more_tests::bare_f23_maps_to_right_ctrl].
- Without the chord, LeftMeta and LeftShift down and up pass through unchanged, so ordinary Super+Shift shortcuts are preserved. All other codes and values pass through unchanged [src/input/mapper.rs:CopilotMapper::process] [src/input/mapper.rs:tests::preserves_normal_super_shift_shortcuts].
- If a chord is already active, a repeated chord frame emits nothing for its three chord events (no LeftMeta, LeftShift or second RightCtrl down); other events in the frame are processed individually [src/input/mapper.rs:CopilotMapper::process_frame] [src/input/mapper.rs:more_tests::frame_chord_forwards_other_keys_and_ignores_when_active].
- Not present in code: no retry, reconnect or hot-plug logic exists in this directory. Constants `KEY_PROG1`, `KEY_F16`, `KEY_PROG3`, `KEY_PROG4` are defined but unused by `mapper` [src/input/evdev.rs:KEY_PROG1] [src/input/mapper.rs:CopilotMapper].

## Side Effects
- Reads sysfs directory `/sys/class/input` and, per `event*` entry, the files `device/name`, `device/id/vendor`, `device/id/product` and `device/capabilities/led`. Paths go through `sys_path` [src/input/evdev.rs:discover_asus_inputs].
- Calls `hid::raw::is_nkey` for the N-KEY check ([../hid/EGM.md](../hid/EGM.md)) [src/input/evdev.rs:discover_asus_inputs].
- `grab_device` issues the `EVIOCGRAB` ioctl on the caller's file descriptor [src/input/evdev.rs:grab_device].
- `read_event` performs a blocking `read_exact` on the supplied file [src/input/evdev.rs:read_event].
- `VirtualKeyboard::create` opens `/dev/uinput` (via `sys_path`) write-only and issues `UI_SET_EVBIT`, `UI_SET_KEYBIT` (255 calls), `UI_DEV_SETUP` and `UI_DEV_CREATE` ioctls. This creates a system-wide virtual input device [src/input/evdev.rs:VirtualKeyboard::create].
- `emit` and `emit_key` write raw events to the uinput file, injecting key events into the system [src/input/evdev.rs:VirtualKeyboard::emit] [src/input/evdev.rs:VirtualKeyboard::emit_key].
- Dropping `VirtualKeyboard` issues `UI_DEV_DESTROY` and ignores its result [src/input/evdev.rs:VirtualKeyboard::drop].
- Unsafe code: extern `ioctl` declaration, raw pointer reads and writes of `InputEvent` [src/input/evdev.rs:ioctl] [src/input/evdev.rs:read_event] [src/input/evdev.rs:VirtualKeyboard::emit].
- `mapper` has no I/O, threads, locks, globals, env vars, sleeps or spawned processes. Its only effect is mutating `CopilotMapper` state [src/input/mapper.rs:CopilotMapper]. `evdev` has no threads, locks, globals, sleeps, env vars or spawned processes.

## Verification
- Run: `cargo test --locked input::`
