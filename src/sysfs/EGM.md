# sysfs (Kernel Attribute Access Layer)

## Overview
The `sysfs` module is the only layer in `rogd` that reads and writes kernel attribute files for ASUS ROG/TUF hardware. It groups four device areas: firmware attributes (`armoury`), the battery and AC supply (`battery`), fans and temperature sensors (`fans`), and the ACPI platform profile (`profile`). The parent module `mod.rs` provides shared helpers: path resolution under a relocatable root, file read/write wrappers, DMI board info, and a small command-line option extractor. Every absolute system path is resolved through `sys_path`, so tests and the `--sys-root` simulation mode can point the whole layer at a fake directory tree instead of the real hardware. Input validation (value ranges, name filters, curve shape) is done here before any write reaches the kernel.

## Interface
- `[mod.rs:armoury]`, `[mod.rs:battery]`, `[mod.rs:fans]`, `[mod.rs:profile]`: public submodules.
- `[mod.rs:sys_path]` `pub fn sys_path(abs: &str) -> PathBuf`: maps an absolute path such as `/sys/...` to the thread root, the process root, or `/`.
- `[mod.rs:set_sys_root]` `pub fn set_sys_root(root)`: sets the current thread's root (documented as test-only).
- `[mod.rs:clear_sys_root]` `pub fn clear_sys_root()`: removes the current thread's root and falls back to the process root.
- `[mod.rs:set_process_root]` `pub fn set_process_root(dir: &str) -> Result<(), String>`: sets the process-wide root (`--sys-root`).
- `[mod.rs:take_opt]` `pub fn take_opt(args, name) -> Result<Option<String>, String>`: removes `--name value` or `--name=value` from an argument vector.
- `[mod.rs:read_trimmed]` `pub fn read_trimmed(path) -> io::Result<String>`: reads a file and trims whitespace.
- `[mod.rs:write_value]` `pub fn write_value(path, value) -> io::Result<()>`: writes `value` plus a trailing newline.
- `[mod.rs:BoardInfo]` `pub struct BoardInfo { product_name, board_name, bios_version }` and `[mod.rs:BoardInfo::read]`: read DMI strings.
- `[armoury.rs:ArmouryAttr]` `pub struct` with `name`, `current`, `min`, `max`, `possible`, `read_only`.
- `[armoury.rs:attr_dir]` `pub fn attr_dir(name) -> io::Result<PathBuf>`: directory of one armoury attribute. It rejects an empty name or one with characters other than ASCII letters, digits and `_` (`InvalidInput`), so no caller can build a path outside the armoury root `[armoury.rs:check_name]`.
- `[armoury.rs:read_attr]` `pub fn read_attr(name) -> io::Result<ArmouryAttr>`: reads an attribute under the armoury root.
- `[armoury.rs:read_attr_from]` `pub fn read_attr_from(root, name) -> io::Result<ArmouryAttr>`: same, with an explicit root.
- `[armoury.rs:validate_attr_value]` `pub fn validate_attr_value(attr, value) -> Result<(), String>`: checks a value against read-only, `possible`, `min` and `max`.
- `[armoury.rs:write_attr]` `pub fn write_attr(name, value: i32) -> io::Result<()>`: reads, validates, then writes `current_value`.
- `[armoury.rs:pending_reboot]` `pub fn pending_reboot() -> bool`: true when `pending_reboot` contains `1`.
- `[armoury.rs:read_all]` `pub fn read_all() -> Vec<ArmouryAttr>`: lists all readable integer attributes, sorted by name.
- `[battery.rs:charge_limit_path]` `pub fn charge_limit_path() -> Option<PathBuf>`: path of `charge_control_end_threshold` if it exists.
- `[battery.rs:BatteryStatus]` `pub struct { capacity, status, charge_limit, ac_online }`.
- `[battery.rs:read_status]` `pub fn read_status() -> BatteryStatus`: reads capacity, status, limit and AC state.
- `[battery.rs:is_ac_online]` `pub fn is_ac_online() -> Option<bool>`: reads the mains `online` file.
- `[battery.rs:BatteryPower]` `pub struct { power_uw, charging, minutes_left }`.
- `[battery.rs:read_power]` `pub fn read_power() -> Option<BatteryPower>`: power draw and remaining-time estimate.
- `[battery.rs:set_charge_limit]` `pub fn set_charge_limit(limit: u8) -> io::Result<()>`: writes the charge end threshold.
- `[fans.rs:FanChannel]` `pub enum { Cpu = 1, Gpu = 2, Mid = 3 }`, with `[fans.rs:FanChannel::from_str]` (accepts `cpu|1`, `gpu|2`, `mid|3`, case-insensitive) and `[fans.rs:FanChannel::label]`.
- `[fans.rs:FanReading]` `pub struct { label, rpm }`.
- `[fans.rs:CurvePoint]` `pub struct { temp_c: u8, pwm: u8 }`.
- `[fans.rs:FanCurve]` `pub struct { channel, enabled, points: [CurvePoint; 8] }`.
- `[fans.rs:find_hwmon]` `pub fn find_hwmon(target_name) -> Option<PathBuf>`: finds a hwmon directory by its `name` file.
- `[fans.rs:read_fan_rpms]` `pub fn read_fan_rpms() -> Vec<FanReading>`: RPM of `fan1..fan8` on the `asus` hwmon.
- `[fans.rs:read_cpu_temp_c]` `pub fn read_cpu_temp_c() -> Option<f32>`: CPU temperature from `k10temp` or `coretemp`.
- `[fans.rs:read_gpu_temp_c]` `pub fn read_gpu_temp_c() -> Option<f32>`: temperature from the `amdgpu` hwmon.
- `[fans.rs:parse_curve_spec]` `pub fn parse_curve_spec(channel, spec) -> Result<FanCurve, String>`: parses `temp:pct,...` into a curve.
- `[fans.rs:pwm_to_pct]` `pub fn pwm_to_pct(pwm: u8) -> u8`: converts PWM 0..=255 to percent.
- `[fans.rs:read_fan_curve]` `pub fn read_fan_curve(channel) -> io::Result<FanCurve>`: reads a curve from the `asus_custom_fan_curve` hwmon.
- `[fans.rs:read_fan_curve_from]` `pub fn read_fan_curve_from(hwmon, channel) -> io::Result<FanCurve>`: same, with an explicit hwmon path.
- `[fans.rs:write_fan_curve]` `pub fn write_fan_curve(curve) -> io::Result<()>`: writes 8 points and then the enable flag.
- `[fans.rs:curve_channels]` `pub fn curve_channels() -> Vec<FanChannel>`: channels that have a `pwmN_enable` file.
- `[fans.rs:enable_custom_curves]` `pub fn enable_custom_curves() -> io::Result<()>`: writes `1` to every channel's `pwmN_enable`.
- `[fans.rs:reset_fans_auto]` `pub fn reset_fans_auto() -> io::Result<()>`: writes `2` to every channel's `pwmN_enable`.
- `[profile.rs:PlatformProfile]` `pub enum { Quiet, Balanced, Performance }`, with `[profile.rs:PlatformProfile::as_str]`, `[profile.rs:PlatformProfile::from_str]` and `[profile.rs:PlatformProfile::next]`.
- `[profile.rs:read_profile]` `pub fn read_profile() -> io::Result<PlatformProfile>`: reads and parses the current profile.
- `[profile.rs:read_choices]` `pub fn read_choices() -> Vec<String>`: reads the firmware's profile choices.
- `[profile.rs:set_profile]` `pub fn set_profile(profile) -> io::Result<()>`: writes the profile name.
- `[profile.rs:cycle_profile]` `pub fn cycle_profile() -> io::Result<PlatformProfile>`: advances to the next profile and writes it.
- `[mod.rs:fake]` is `#[cfg(test)] pub(crate)`, so it is not part of the public interface.

## Invariants
- Absolute paths are resolved by `sys_path` in this order: thread root, then process root, then `/` `[mod.rs:sys_path]`. The leading `/` of the argument is stripped before joining `[mod.rs:sys_path]`.
- The process root is stored in a `OnceLock` and can be set only once; a second call returns `--sys-root ya estaba fijada` `[mod.rs:PROCESS_ROOT]` `[mod.rs:set_process_root]`. Its doc comment says it must be set once, before threads are created, and is for tests only `[mod.rs:set_process_root]`.
- `set_process_root` canonicalizes the path and rejects non-directories and `/` itself, so simulation mode cannot target real hardware `[mod.rs:set_process_root]`.
- Callers in the binaries are `rogd` and `rogctl`, which set the root from `--sys-root` (`src/bin/rogd.rs`, `src/bin/rogctl.rs`, import check only). `rogd` additionally requires a `--config` with its own socket and state paths when `--sys-root` is used [src/bin/rogd.rs:production_paths_in_sim].
- The thread root overrides the process root and is per thread `[mod.rs:SYS_ROOT]`.
- `take_opt` removes only the first match, accepts `--name value` or `--name=value`, and returns an error when the flag is last with no value `[mod.rs:take_opt]`.
- `read_trimmed` strips whitespace on both ends; `write_value` always appends `\n` `[mod.rs:read_trimmed]` `[mod.rs:write_value]`.
- `BoardInfo::read` substitutes `"unknown"` for any unreadable DMI field `[mod.rs:BoardInfo::read]`.
- Armoury root is `/sys/class/firmware-attributes/asus-armoury/attributes` `[armoury.rs:ARMOURY_ROOT]`.
- Armoury attribute names must be non-empty and contain only ASCII alphanumerics or `_`; others return `InvalidInput`. This stops names like `../..` from leaving the root. The check lives in `check_name`, used by both `read_attr_from` and `attr_dir` `[armoury.rs:check_name]` `[armoury.rs:read_attr_from]` `[armoury.rs:attr_dir]`.
- `current_value` must parse as `i32`, otherwise `InvalidData`. `min_value`, `max_value` and `possible_values` are optional and silently become `None` when unreadable or unparsable. `possible_values` is split on `;`, unparsable items are dropped, and an empty result becomes `None` `[armoury.rs:read_attr_from]`.
- `read_only` is true when `current_value` has no write bit (`mode & 0o222 == 0`); a failed metadata call gives `false` `[armoury.rs:read_attr_from]`.
- `validate_attr_value` checks in this order: read-only, membership in `possible`, `>= min`, `<= max`. Absent bounds are not checked `[armoury.rs:validate_attr_value]`.
- `write_attr` reads the attribute and validates before writing; validation failure returns `InvalidInput` and nothing is written `[armoury.rs:write_attr]`.
- `pending_reboot` returns `false` if the file is missing or its trimmed content is not `1` `[armoury.rs:pending_reboot]`.
- `read_all` skips the entry named `pending_reboot` and any attribute that fails to read (invalid name or non-integer value) `[armoury.rs:read_all]`.
- Power supplies are under `/sys/class/power_supply` `[battery.rs:PSU_ROOT]`. A supply is chosen when its `type` equals the requested kind (`Battery` or `Mains`) and its `scope` is not `Device`; the first match in sorted path order wins. If none match, the fallback names `BAT0` and `ADP0` are used `[battery.rs:find_supply]`.
- `set_charge_limit` accepts only 40..=100 and returns `InvalidInput` otherwise, before any write `[battery.rs:set_charge_limit]`.
- `charge_limit_path` returns `None` when the threshold file does not exist `[battery.rs:charge_limit_path]`.
- `read_status` never fails: unreadable `status` becomes `"unknown"`, other fields become `None` `[battery.rs:read_status]`. `is_ac_online` is true only when the file content is `1` `[battery.rs:is_ac_online]`.
- `read_power` uses `power_now`, or else `current_now * voltage_now / 1_000_000`; values are taken as absolute value; it returns `None` when neither source is readable. `minutes_left` is `stock * 60 / rate`, where stock and rate are `energy_now` and `power_now`, or `charge_now` and `current_now` when `power_now` is missing; it is set only when `status == "Discharging"` and the rate is above 0, and is capped at `u32::MAX`. `charging` is true only when `status == "Charging"` `[battery.rs:read_power]`.
- `FanChannel` numeric values are fixed: Cpu=1, Gpu=2, Mid=3 `[fans.rs:FanChannel]`. `from_str` is case-insensitive and rejects anything else `[fans.rs:FanChannel::from_str]`.
- A fan curve has exactly 8 points `[fans.rs:FanCurve]` `[fans.rs:parse_curve_spec]`. Spec items are comma-separated, empty items are dropped, and any count other than 8 is an error `[fans.rs:parse_curve_spec]`.
- Each curve point must be `temp:pct`; temperature is `u8` in 20..=110; temperatures must be non-decreasing (equal values are allowed); percent is `u8` 0..=100, with an optional trailing `%` `[fans.rs:parse_curve_spec]`.
- PWM is computed as `(pct * 255 + 50) / 100`; `pwm_to_pct` is `(pwm * 100 + 127) / 255` `[fans.rs:parse_curve_spec]` `[fans.rs:pwm_to_pct]`. `parse_curve_spec` always sets `enabled: true` `[fans.rs:parse_curve_spec]`.
- `read_fan_curve_from` reads `pwmN_enable` (enabled only when it is `1`) and points 1..=8 from `pwmN_auto_pointI_temp` and `_pwm`; values outside `u8` return `InvalidData` `[fans.rs:read_fan_curve_from]`. It does not apply the 20..=110 temperature check or the monotonic check `[fans.rs:read_fan_curve_from]`.
- Curve access requires a hwmon named `asus_custom_fan_curve`; otherwise `NotFound` `[fans.rs:curve_hwmon]`. `write_fan_curve` does not validate points; it writes all temperature and PWM values first and the `pwmN_enable` value last (`1` if enabled, `2` if not) `[fans.rs:write_fan_curve]`.
- `curve_channels` returns only channels whose `pwmN_enable` file exists, so two-fan machines get two channels `[fans.rs:curve_channels]`. `enable_custom_curves` writes `1` and `reset_fans_auto` writes `2` to those channels only `[fans.rs:set_all_enable]`.
- `read_fan_rpms` scans `fan1..fan8` on hwmon `asus` and skips entries whose input does not parse as `u32`; the label falls back to `fanN` `[fans.rs:read_fan_rpms]`.
- Temperatures are read from `temp1_input` in millidegrees and divided by 1000. CPU uses `k10temp` first, then `coretemp`; GPU uses only `amdgpu` `[fans.rs:read_cpu_temp_c]` `[fans.rs:read_gpu_temp_c]`.
- Profile files are `/sys/firmware/acpi/platform_profile` and `/sys/firmware/acpi/platform_profile_choices` `[profile.rs:PROFILE_PATH]` `[profile.rs:CHOICES_PATH]`.
- Accepted profile names (trimmed, case-insensitive): `quiet`/`silent`, `balanced`, `performance`/`turbo`. Written names are always `quiet`, `balanced` or `performance` `[profile.rs:PlatformProfile::from_str]` `[profile.rs:PlatformProfile::as_str]`.
- Profile cycle order is Quiet -> Balanced -> Performance -> Quiet `[profile.rs:PlatformProfile::next]`. If the current profile cannot be read, `cycle_profile` starts from Balanced (result: Performance) `[profile.rs:cycle_profile]`.
- `read_profile` returns `InvalidData` for an unknown profile string; `read_choices` splits the file on whitespace and returns an empty list when it is unreadable `[profile.rs:read_profile]` `[profile.rs:read_choices]`.
- `set_profile` does not check the value against `read_choices` `[profile.rs:set_profile]`.

## Side Effects
- Reads from `/sys/class/dmi/id/{product_name,board_name,bios_version}` `[mod.rs:BoardInfo::read]`.
- Reads and writes `/sys/class/firmware-attributes/asus-armoury/attributes/<name>/current_value`; reads `min_value`, `max_value`, `possible_values`, file metadata, and the directory listing and `pending_reboot` `[armoury.rs:read_attr_from]` `[armoury.rs:write_attr]` `[armoury.rs:pending_reboot]` `[armoury.rs:read_all]`. A write goes to firmware/EC.
- Lists `/sys/class/power_supply`, reads `type`, `scope`, `capacity`, `status`, `charge_control_end_threshold`, `online`, `power_now`, `energy_now`, `current_now`, `voltage_now`, `charge_now`; writes `charge_control_end_threshold` `[battery.rs:find_supply]` `[battery.rs:read_status]` `[battery.rs:read_power]` `[battery.rs:set_charge_limit]`.
- Lists `/sys/class/hwmon` and reads `name` in each entry on every `find_hwmon` call (no caching); it returns the first match in directory order, which is unsorted, so with two hwmons of the same name the result depends on the filesystem `[fans.rs:find_hwmon]`. Reads `fanN_input`, `fanN_label`, `temp1_input`, and the `pwmN_*` curve files `[fans.rs:read_fan_rpms]` `[fans.rs:read_cpu_temp_c]` `[fans.rs:read_fan_curve_from]`.
- Writes `pwmN_auto_pointI_temp`, `pwmN_auto_pointI_pwm` and `pwmN_enable` in the `asus_custom_fan_curve` hwmon `[fans.rs:write_fan_curve]` `[fans.rs:set_all_enable]`. A write stops at the first error, so a curve may be partly written `[fans.rs:write_fan_curve]`.
- Reads and writes `/sys/firmware/acpi/platform_profile`; reads `platform_profile_choices` `[profile.rs:read_profile]` `[profile.rs:set_profile]` `[profile.rs:read_choices]`. `cycle_profile` does a read followed by a write, with no lock between them in this module; inside `rogd` the daemon's hardware lock serializes it `[profile.rs:cycle_profile]`.
- Global state: a process-wide `OnceLock<PathBuf>` root and a `thread_local` `RefCell<Option<PathBuf>>` root `[mod.rs:PROCESS_ROOT]` `[mod.rs:SYS_ROOT]`. `set_process_root` also calls `fs::canonicalize` on the given directory `[mod.rs:set_process_root]`.
- No locks, sleeps, environment variables, `/proc` or `/dev` access in these files (`/dev` and `/etc` are only mentioned in the `sys_path` doc comment `[mod.rs:sys_path]`).

## Verification
- Run: `cargo test --locked sysfs::`
