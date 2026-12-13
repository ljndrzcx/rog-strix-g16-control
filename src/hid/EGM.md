# HID Device Layer (`rogd::hid`)

## Overview
The `hid` module talks to the internal ASUS ROG/TUF keyboard over Linux `hidraw` nodes. `raw` finds the ASUS N-KEY HID interfaces through sysfs, classifies each one by its report descriptor, opens the matching `/dev/hidrawN` node, and sends or reads HID feature reports with ioctls. `aura` builds the byte-exact report packets (Aura `0x5a`/`0x5d` and Microsoft HID LampArray `0x01`..`0x06`) and runs the sequences that set keyboard brightness, Aura effects, and per-LED colors. The `FeatureIo` trait separates packet sequencing and reply parsing from the real device, so the same code runs against a fake device in tests. The module is public from the crate root (`pub mod hid` in `src/lib.rs`) and uses only `std` plus `crate::sysfs::sys_path`. It is Unix-only (`std::os::unix::io::AsRawFd`).

## Interface
- `pub mod aura`, `pub mod raw` declare the two submodules [src/hid/mod.rs:aura] [src/hid/mod.rs:raw]. The module is exported as `rogd::hid` [src/lib.rs:hid].
- `raw::AsusHidRole` has two roles. `AuraNKey` is interface 0001 (keyboard, hotkeys, Aura reports `0x5a`/`0x5d`). `LampArray` is interface 0002 (Usage Page `0x59`) [src/hid/raw.rs:AsusHidRole].
- `raw::AsusHidDevice` holds `sysfs_id`, `hidraw_path`, `role` and `descriptor_len` for one discovered interface [src/hid/raw.rs:AsusHidDevice].
- `raw::ASUS_VENDOR` is the vendor ID `0x0b05` [src/hid/raw.rs:ASUS_VENDOR].
- `raw::NKEY_PIDS` is the allow-list of internal N-KEY/lightbar product IDs: `0x1822, 0x1837, 0x1854, 0x1866, 0x1869, 0x18c6, 0x19b6, 0x1a30` [src/hid/raw.rs:NKEY_PIDS].
- `raw::is_nkey(vendor, product)` returns true when both hex strings (any case, no `0x`) parse to `ASUS_VENDOR` and a PID in `NKEY_PIDS` [src/hid/raw.rs:is_nkey].
- `raw::discover_asus_hid()` lists the N-KEY HID interfaces found in sysfs, with role and hidraw path. It returns an empty `Vec` when the HID root cannot be read; a read failure on one device skips only that device [src/hid/raw.rs:discover_asus_hid].
- `raw::open_role(role)` opens the first discovered device with that role. It returns `NotFound` if there is none [src/hid/raw.rs:open_role].
- `raw::HidRawHandle` wraps a read/write `File` on a hidraw node [src/hid/raw.rs:HidRawHandle].
- `raw::HidRawHandle::open(&PathBuf)` opens the node read+write [src/hid/raw.rs:HidRawHandle::open].
- `raw::HidRawHandle::write_output(&mut self, &[u8])` does `write_all` of a raw output report [src/hid/raw.rs:write_output].
- `raw::FeatureIo` is the trait with `send_feature(&self, &[u8]) -> io::Result<usize>` and `get_feature(&self, report_id, &mut [u8]) -> io::Result<usize>` [src/hid/raw.rs:FeatureIo].
- `impl FeatureIo for HidRawHandle` implements both methods with `HIDIOCSFEATURE` and `HIDIOCGFEATURE` ioctls [src/hid/raw.rs:FeatureIo for HidRawHandle].
- `aura::REPORT_LEN` is the fixed Aura packet length, 64 [src/hid/aura.rs:REPORT_LEN].
- `aura::AuraMode` has the values `Static=0x00, Breathe=0x01, RainbowCycle=0x02, RainbowWave=0x03, Pulse=0x0a`. `from_str` parses case-insensitive aliases (`cycle|rainbow-cycle|rainbow`, `wave|rainbow-wave`). `as_str` gives the canonical name [src/hid/aura.rs:AuraMode].
- `aura::AuraSpeed` has the values `Low=0xe1, Med=0xeb, High=0xf5`. `from_str` accepts the aliases `slow`, `medium`, `normal` and `fast`. `as_str` gives the canonical name (`low`, `med`, `high`) [src/hid/aura.rs:AuraSpeed].
- `aura::AuraZone` has the values `All=0x00, Key1..Key4=0x01..0x04, Lightbar=0x05`. `from_str` accepts `1`..`4` and `bar` as aliases. `as_str` gives the canonical name [src/hid/aura.rs:AuraZone].
- `aura::Rgb { r, g, b }` is a color. `Rgb::from_hex` parses `RRGGBB` with an optional leading `#`. `Display` prints lowercase `rrggbb` [src/hid/aura.rs:Rgb] [src/hid/aura.rs:from_hex].
- Packet builders, each returning a fixed-size array [src/hid/aura.rs:build_init_5a_packet] [src/hid/aura.rs:build_brightness_packet] [src/hid/aura.rs:build_aura_mode_packet] [src/hid/aura.rs:build_aura_set_packet] [src/hid/aura.rs:build_aura_apply_packet] [src/hid/aura.rs:build_lamparray_control] [src/hid/aura.rs:build_lamparray_range_update] [src/hid/aura.rs:build_lamparray_multi_update]:
  - `build_init_5a_packet`: 64 bytes, the ASCII handshake `ZASUS Tech.Inc.` followed by zeros.
  - `build_brightness_packet(level)`: 64 bytes.
  - `build_aura_mode_packet(zone, mode, c1, c2, speed)`: 64 bytes.
  - `build_aura_set_packet()`: 64 bytes.
  - `build_aura_apply_packet()`: 64 bytes.
  - `build_lamparray_control(autonomous)`: 2 bytes.
  - `build_lamparray_range_update(start, end, color, intensity)`: 10 bytes.
  - `build_lamparray_multi_update(entries)`: 51 bytes.
- `aura::LampLedInfo { id, x_mm, y_mm, z_mm, purpose }` describes one LED [src/hid/aura.rs:LampLedInfo].
- `aura::LampArrayInfo { lamp_count, raw_prefix }` describes the lamp array [src/hid/aura.rs:LampArrayInfo].
- `aura::probe_lamparray()` reads Report `0x01` from the LampArray interface and returns `LampArrayInfo` [src/hid/aura.rs:probe_lamparray].
- `aura::probe_lamparray_leds(count)` queries up to `count` LEDs through Reports `0x02`/`0x03` and returns `Vec<LampLedInfo>` [src/hid/aura.rs:probe_lamparray_leds].
- `aura::set_lamparray_autonomous(bool)` sends Report `0x06` to the first LampArray interface. It returns `Ok(())` when there is none [src/hid/aura.rs:set_lamparray_autonomous].
- `aura::set_kbd_brightness(level)` sets keyboard brightness through Report `0x5a` [src/hid/aura.rs:set_kbd_brightness].
- `aura::set_aura_effect(zone, mode, c1, c2, speed)` applies an Aura effect through Report `0x5d` [src/hid/aura.rs:set_aura_effect].
- `aura::set_lamparray_solid(color, intensity)` paints every LED one color through Report `0x05` and returns the LED count [src/hid/aura.rs:set_lamparray_solid].
- `aura::set_lamparray_multi(entries)` paints any number of LEDs with independent colors through Report `0x04`, sent in blocks of 8 with `UpdateComplete` only on the last, and returns the number applied [src/hid/aura.rs:set_lamparray_multi].

## Invariants
- Device filter: only vendor `0x0b05` with a PID in `NKEY_PIDS` is accepted. External peripherals are excluded on purpose so they are not touched or captured [src/hid/raw.rs:NKEY_PIDS] [src/hid/raw.rs:is_nkey]. Vendor and product are parsed from the sysfs directory name `BUS:VVVV:PPPP.N`, split on `.` and `:` [src/hid/raw.rs:discover_asus_hid].
- Role comes only from the report descriptor. A descriptor that starts with bytes `05 59 09 01` is `LampArray`. Otherwise, a descriptor that contains `85 5d` anywhere is `AuraNKey`. Any other descriptor is skipped. The LampArray check runs first [src/hid/raw.rs:discover_asus_hid].
- Only the first `hidraw*` entry under `<device>/hidraw` is used for each device. A device without one, or with an unreadable `report_descriptor`, is skipped [src/hid/raw.rs:discover_asus_hid].
- Results follow `read_dir` order. `open_role` and `set_lamparray_autonomous` pick the first match of that order. The tests sort by `sysfs_id` before asserting [src/hid/raw.rs:open_role] [src/hid/raw.rs:discovers_roles_by_descriptor].
- Feature report layout: the first byte of the buffer is the report ID. `send_feature` passes the whole slice to `HIDIOCSFEATURE(len)`. `get_feature` writes `report_id` into `buf[0]` before `HIDIOCGFEATURE(buf.len())` and rejects an empty buffer with `InvalidInput`. A negative ioctl return becomes `last_os_error()` [src/hid/raw.rs:FeatureIo for HidRawHandle]. The ioctl numbers are tested against Linux header values [src/hid/raw.rs:ioctl_numbers_match_linux_headers].
- Aura packets are exactly 64 bytes and zero-padded. Byte layout [src/hid/aura.rs:build_aura_mode_packet]:
  - The mode packet is `[0]=0x5d, [1]=0xb3, [2]=zone, [3]=mode, [4..7]=c1 RGB, [7]=speed, [8]=0 (direction), [9]=0, [10..13]=c2 RGB`.
  - The set packet is `5d b5` [src/hid/aura.rs:build_aura_set_packet].
  - The apply packet is `5d b4` [src/hid/aura.rs:build_aura_apply_packet].
  - The brightness packet is `5a ba c5 c4 <level>` [src/hid/aura.rs:build_brightness_packet].
  - The handshake is the 15-byte ASCII string `ZASUS Tech.Inc.` [src/hid/aura.rs:build_init_5a_packet].
- Brightness level is clamped to 0..=3 with `level.min(3)`. It is not an error to pass a larger value [src/hid/aura.rs:build_brightness_packet].
- Required Aura call order [src/hid/aura.rs:aura_effect]:
  1. Handshake `0x5a` init. Its error is ignored.
  2. Mode packet.
  3. Set packet.
  4. Apply packet.
  Errors from steps 2 to 4 abort the sequence and propagate. The tests cover failure at each of those steps [src/hid/aura.rs:multi_solid_brightness_and_effect_send_sequences].
- Brightness order is the init packet, with its error ignored, then the brightness packet, with its error propagated [src/hid/aura.rs:kbd_brightness].
- Before any Aura write, `set_kbd_brightness` and `set_aura_effect` first open the `AuraNKey` interface, so a missing interface returns `NotFound` before anything is sent. They then call `set_lamparray_autonomous(true)` with the result discarded, which hands RGB control back to the Aura firmware [src/hid/aura.rs:set_kbd_brightness] [src/hid/aura.rs:set_aura_effect].
- LampArray control report: `[0x06, 0x01]` means autonomous (firmware) control and `[0x06, 0x00]` means host control [src/hid/aura.rs:build_lamparray_control].
- Host-side LampArray paint operations send `build_lamparray_control(false)` first, then the update report [src/hid/aura.rs:lamparray_multi] [src/hid/aura.rs:lamparray_solid].
- Range update layout, 10 bytes: `[0]=0x05, [1]=0x01 (UpdateComplete), [2..4]=start_id u16 LE, [4..6]=end_id u16 LE, [6..9]=R,G,B, [9]=intensity`. The layout is taken from descriptor `0003:0B05:19B6.0002` [src/hid/aura.rs:build_lamparray_range_update].
- Multi update layout, 51 bytes: `[0]=0x04, [1]=lamp_count, [2]=flags (0x01=UpdateComplete), [3..19]=8 x u16 LE lamp IDs, [19..51]=8 x (R,G,B,intensity)`. One report encodes at most 8 entries and `lamp_count` is `min(len, 8)` [src/hid/aura.rs:build_lamparray_multi_chunk]. `set_lamparray_multi` sends `ceil(len / 8)` reports, sets `UpdateComplete` only on the last, and returns `len` [src/hid/aura.rs:lamparray_multi].
- `set_lamparray_multi` rejects an empty slice with `InvalidInput` before opening the device [src/hid/aura.rs:set_lamparray_multi].
- `lamparray_solid` reads the lamp count first. A count of 0 returns `InvalidData`. Otherwise it paints IDs `0..=lamp_count-1`. The subtraction is evaluated only when the count is above 0 [src/hid/aura.rs:lamparray_solid].
- `lamparray_info` uses a 23-byte buffer with report ID `0x01`. `lamp_count` is `u16` LE from bytes 1..3 and is 0 if fewer than 3 bytes were returned. `raw_prefix` holds `buf[..min(n, 23)]` [src/hid/aura.rs:lamparray_info].
- `lamparray_leds` visits IDs `0..min(count, 32)`. For each ID it sends `[0x02, id_lo, id_hi]` and reads report `0x03` into a 29-byte buffer. It only records an entry when the reply is at least 23 bytes long. Positions are `u32` LE at bytes 3..15 divided by 1000.0 to give mm. `purpose` is `u32` LE at bytes 19..23. A short reply skips that LED without an error. A send or read error aborts the call [src/hid/aura.rs:lamparray_leds].
- Replies that are shorter or longer than the buffer never cause a panic. A fuzz test checks `raw_prefix.len() <= 23` and `leds.len() <= min(count, 32)` [src/hid/aura.rs:fuzz_hid_replies_never_panic].
- `Rgb::from_hex` trims whitespace and removes leading `#` characters. It then requires exactly 6 bytes that are all ASCII hex digits, so non-ASCII input returns `Err` and does not panic on a UTF-8 slice boundary [src/hid/aura.rs:from_hex] [src/hid/aura.rs:from_hex_rejects_non_ascii_without_panic].
- The `from_str` parsers on `AuraMode`, `AuraSpeed` and `AuraZone` trim whitespace, lowercase the input, and return `None` for unknown values. They are inherent methods, not the `FromStr` trait [src/hid/aura.rs:AuraMode] [src/hid/aura.rs:AuraSpeed] [src/hid/aura.rs:AuraZone].
- Not validated by the code: lamp IDs in `set_lamparray_multi`, the `intensity` bytes, and whether `start_id <= end_id`. They are passed to the device unchanged [src/hid/aura.rs:build_lamparray_multi_update] [src/hid/aura.rs:build_lamparray_range_update].
- The code assumes that a LampArray interface exposes Report IDs `0x01`..`0x06` with the layouts given above, as found on `0003:0B05:19B6.0002` [src/hid/aura.rs:build_lamparray_range_update] [src/hid/aura.rs:build_lamparray_multi_update].
- `set_lamparray_autonomous` returns `Ok(())` when no LampArray interface exists. If one is found and the open or the send fails, the error propagates [src/hid/aura.rs:set_lamparray_autonomous].

## Side Effects
- Reads `/sys/bus/hid/devices` and each device's `report_descriptor`, and lists its `hidraw` subdirectory. Paths go through `crate::sysfs::sys_path`, so they can be relocated [src/hid/raw.rs:discover_asus_hid].
- Opens `/dev/hidrawN` read and write [src/hid/raw.rs:HidRawHandle::open]. Every public `aura` function that talks to the device discovers and opens it again on each call; the `build_*` functions, `Rgb::from_hex` and `set_lamparray_multi` with an empty slice open nothing. `hidraw_path` is built under `sys_path("/dev")`, so it is relocated under a fake root [src/hid/raw.rs:discover_asus_hid]. No handle or device list is cached [src/hid/aura.rs:set_aura_effect] [src/hid/aura.rs:probe_lamparray].
- Issues `ioctl` with `HIDIOCSFEATURE` and `HIDIOCGFEATURE` through a direct `extern "C"` declaration, inside `unsafe` blocks [src/hid/raw.rs:FeatureIo for HidRawHandle] [src/hid/raw.rs:ioctl]. The code adds no `libc` dependency; `Cargo.toml` lists only `crossterm`, `ratatui`, `serde` and `serde_json`.
- Writes raw bytes to the hidraw node with `write_all` [src/hid/raw.rs:write_output].
- Changes device state. The brightness, effect and LampArray paint functions change the keyboard's lighting. Calling `set_lamparray_autonomous(false)` or any paint function leaves the device in host-controlled LampArray mode until `set_lamparray_autonomous(true)` is sent [src/hid/aura.rs:set_lamparray_multi] [src/hid/aura.rs:set_lamparray_solid] [src/hid/aura.rs:set_lamparray_autonomous].
- `set_kbd_brightness` and `set_aura_effect` also send a LampArray autonomous report (`0x06 0x01`) to the LampArray interface as a side step [src/hid/aura.rs:set_kbd_brightness] [src/hid/aura.rs:set_aura_effect].
- No sleeps, threads, locks, global state or environment variable reads appear in these files [src/hid/aura.rs] [src/hid/raw.rs].

## Verification
- Run: `cargo test hid::`
