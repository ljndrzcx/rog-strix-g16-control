# rogd Library Crate (src)

## Overview
`rogd` is a Rust crate with one library and three executables for controlling ASUS ROG/TUF laptops on Linux. The library root `src/lib.rs` declares eleven public modules: five that are child directories (`hid`, `input`, `protocol`, `sysfs`, `tui`) and six direct modules documented here. The `bin/` directory holds the executables and is not a module of the library. `caps` reports which features the machine exposes, `config` parses the daemon configuration file including `[[rule]]` blocks, `doctor` runs read-only local diagnostics, `migrate` converts asusctl `.ron` files into a proposed `rogd` config, `probe` copies a whitelisted hardware tree for bug reports, and `procs` lists running process names from `/proc`. Most of these modules resolve system paths through `sysfs::sys_path`, so a simulated root can replace the real system.

## Interface
- `lib.rs`: declares `pub mod caps, config, doctor, hid, input, migrate, probe, procs, protocol, sysfs, tui` and nothing else [lib.rs:caps] [lib.rs:config] [lib.rs:doctor] [lib.rs:hid] [lib.rs:input] [lib.rs:migrate] [lib.rs:probe] [lib.rs:procs] [lib.rs:protocol] [lib.rs:sysfs] [lib.rs:tui]. The executables live in `bin/` and are declared as `[[bin]]` targets in `Cargo.toml`, not as modules of `lib.rs` [Cargo.toml:[[bin]]].
- `caps.rs`:
  - `pub struct Capabilities` with fields `board`, `profiles`, `charge_limit`, `armoury`, `fan_curves`, `cpu_temp`, `aura`, `lamparray`, `hotkeys` [caps.rs:Capabilities].
  - `Capabilities::detect() -> Self`: queries the kernel-facing modules [caps.rs:Capabilities::detect].
  - `Capabilities::to_text() -> String`: `key=value` lines [caps.rs:Capabilities::to_text].
  - `Capabilities::from_text(&str) -> Self`: inverse of `to_text` [caps.rs:Capabilities::from_text].
- `config.rs`:
  - `pub struct Rule` with fields `name`, `ac`, `process`, `cpu_temp_above`, `hysteresis`, `actions` (a `Vec<Command>`) [config.rs:Rule].
  - `Rule::conditions() -> String`: conditions rendered as text for the `rules` command [config.rs:Rule::conditions].
  - `pub struct Config` with fields `socket_path`, `socket_group`, `state_path`, `ac_profile`, `bat_profile`, `charge_limit`, `remap_copilot_to_rctrl`, `m4_keycodes`, `m5_keycodes`, `m4_action`, `m5_action`, `initial_aura_color`, `initial_aura_mode`, `initial_kbd_brightness`, `rules` [config.rs:Config].
  - `impl Default for Config` [config.rs:Config::default].
  - `Config::load(path) -> Result<Self, String>`: reads a file, then calls `parse` [config.rs:Config::load].
  - `Config::parse(&str) -> Result<Self, String>`: parses file contents [config.rs:Config::parse].
- `doctor.rs`:
  - `pub const MIN_KERNEL: (u32, u32) = (6, 19)` [doctor.rs:MIN_KERNEL].
  - `pub enum Level { Ok, Warn, Fail }` [doctor.rs:Level].
  - `pub struct Check` with fields `level`, `text`, `fix`; `Check::line() -> String` formats one report line [doctor.rs:Check] [doctor.rs:Check::line].
  - `parse_kernel(&str) -> Option<(u32, u32)>`: kernel release to `(major, minor)` [doctor.rs:parse_kernel].
  - `group_name(content, gid) -> Option<String>`: group name from `/etc/group` text [doctor.rs:group_name].
  - `run(socket: &str) -> Vec<Check>`: runs all checks [doctor.rs:run].
  - `report(&[Check]) -> (String, i32)`: text plus exit code [doctor.rs:report].
- `migrate.rs`:
  - `pub const DEFAULT_CONFIG: &str = "/etc/rogd/config.toml"` [migrate.rs:DEFAULT_CONFIG].
  - `pub struct Found` with fields `charge_limit`, `ac_profile`, `bat_profile`, `curves`, `notes` [migrate.rs:Found].
  - `parse_ron(text, file, &mut Found)`: extracts recognized values from one `.ron` text [migrate.rs:parse_ron].
  - `read_asusd() -> Found`: reads `/etc/asusd/*.ron` [migrate.rs:read_asusd].
  - `propose(base, &Found) -> String`: applies recovered values to a config text [migrate.rs:propose].
  - `diff(old, new) -> String`: line diff with `- ` and `+ ` lines [migrate.rs:diff].
  - `run(cfg_path, write: bool) -> Result<String, String>`: builds the report and optionally writes [migrate.rs:run].
- `probe.rs`:
  - `pub struct DumpReport` with fields `copied`, `skipped` [probe.rs:DumpReport].
  - `dump(dest: &Path) -> Result<DumpReport, String>`: copies the whitelisted tree to `dest` [probe.rs:dump].
- `procs.rs`:
  - `scan_comms() -> HashSet<String>`: names of live processes [procs.rs:scan_comms].
- Subdirectories:
  - [bin](./bin/EGM.md) - the `rogd` daemon, `rogctl` client and `rog-tui` launcher binaries; they are targets in `Cargo.toml`, not modules of `lib.rs`.
  - [hid](./hid/EGM.md) - talks to the ASUS N-KEY keyboard over `hidraw`: device discovery, Aura and LampArray report packets, and feature-report I/O.
  - [input](./input/EGM.md) - evdev device discovery, raw event I/O, virtual uinput keyboard, and the Copilot-key-to-RightCtrl mapper.
  - [protocol](./protocol/EGM.md) - one-line text commands, command execution, status formatting, and the Unix socket client. Its root file is `protocol.rs`, documented there.
  - [sysfs](./sysfs/EGM.md) - kernel attribute access for armoury, battery, fans and platform profile, with a relocatable root via `sys_path`.
  - [tui](./tui/EGM.md) - ratatui terminal front end that sends `Command`s to the daemon.

## Invariants
- Config format: a flat `key = value` subset of TOML plus `[[rule]]` blocks; blank lines and lines starting with `#` are skipped, and lines without `=` are skipped [config.rs:Config::parse].
- Config defaults: `socket_path` is `/run/rogd.sock`, `socket_group` is `wheel`, `state_path` is `/var/lib/rogd/state.json`, `ac_profile` is Performance, `bat_profile` is Quiet, `charge_limit` is 80, `remap_copilot_to_rctrl` is true, `m4_keycodes` is `[KEY_PROG4, KEY_F16]`, `m5_keycodes` is `[KEY_PROG3, KEY_PROG1]`, `m4_action` is `cycle_profile`, `m5_action` is `cycle_brightness`, `initial_aura_mode` is `static`, `initial_aura_color` and `initial_kbd_brightness` are `None`, `rules` is empty [config.rs:Config::default].
- A missing or unreadable config file yields defaults, not an error [config.rs:Config::load]. A file that is read but contains an invalid rule is an error [config.rs:Config::parse].
- Top-level keys not in the known list are ignored, and `[section]` headers other than `[[rule]]` are skipped; only a `[[...]]` table other than `[[rule]]` is rejected with `Unknown table` [config.rs:Config::parse].
- Top-level values are lenient: a non-numeric `charge_limit` or `initial_kbd_brightness` becomes `None`, an unknown profile name becomes `None`, `remap_copilot_to_rctrl` is true only for the exact text `true`, unparsable entries in keycode lists are dropped, and an empty `initial_aura_color` leaves it `None`. No range check is applied to `charge_limit` in this module [config.rs:Config::parse] [config.rs:parse_u16_list] [config.rs:load_tests::every_key_is_parsed] [config.rs:load_tests::value_edge_cases].
- Value syntax: basic `"..."` strings accept escapes `\\`, `\"`, `\n`, `\t`; `'...'` literals are unescaped; bare values end at `#`; a `#` inside quotes is kept [config.rs:parse_value] [config.rs:take_basic] [config.rs:tests::value_keeps_hash_and_quotes_inside_strings].
- `[[rule]]` list values may span several lines and may contain `#` comments; elements must be quoted, an unclosed list is an error, and an unquoted element is an error [config.rs:parse_str_list] [config.rs:rule_tests::invalid_rules_are_config_errors].
- `[[rule]]` accepted keys are `name`, `ac`, `process`, `cpu_temp_above`, `hysteresis`, `actions`; any other key is an error. `name`, `ac`, `cpu_temp_above` and `hysteresis` take a single value; `ac` must be `true` or `false`; `cpu_temp_above` and `hysteresis` are parsed as `u8` [config.rs:RawRule::set].
- `[[rule]]` validation: `name` is required and limited to `a-z`, `0-9`, `_`, `-`; at least one of `ac`, `process`, `cpu_temp_above` is required; `hysteresis` requires `cpu_temp_above`; `hysteresis` defaults to 5; names must be unique; `actions` must be non-empty [config.rs:RawRule::finish] [config.rs:Config::parse].
- Each rule action must parse with `Command::parse`; `Command::Restore`, any query command (`is_query()`) and `Command::MuxSet` are rejected [config.rs:RawRule::finish].
- A rule `process` entry must be non-empty with no newline; entries longer than 15 bytes (`COMM_MAX`) are truncated at a character boundary with a warning on stderr [config.rs:RawRule::finish] [config.rs:COMM_MAX] [config.rs:rule_tests::long_process_name_is_truncated_like_comm].
- Capability rules, evaluated on every `detect()` call: `board` from `BoardInfo::read().board_name`; `profiles` from `profile::read_choices()`; `charge_limit` true when `battery::charge_limit_path()` is `Some`; `armoury` names from `armoury::read_all()`; `fan_curves` labels from `fans::curve_channels()`; `cpu_temp` true when `fans::read_cpu_temp_c()` is `Some`; `aura` true when a discovered HID device has role `AuraNKey`; `lamparray` true when one has role `LampArray`; `hotkeys` true when any `discover_asus_inputs()` entry has vendor `0b05` [caps.rs:Capabilities::detect].
- Capability text format: lines `board=`, `profiles=`, `charge_limit=`, `armoury=`, `fan_curves=`, `cpu_temp=`, `aura=`, `lamparray=`, `hotkeys=`; booleans are `yes`/`no`, lists are comma-separated [caps.rs:Capabilities::to_text]. `from_text` ignores unknown keys and lines without `=`, treats any boolean value other than `yes` as false, and drops empty list items. `from_text(to_text(c)) == c` is asserted in tests [caps.rs:Capabilities::from_text] [caps.rs:tests::g614pr_fixture_detects_its_features] [caps.rs:tests::bare_machine_has_nothing].
- Doctor checks, in order: kernel (OK at `>= MIN_KERNEL` (6.19), FAIL below it, WARN if the version cannot be parsed); `asus-armoury` attributes directory (OK, otherwise FAIL); `/dev/uinput` (OK, otherwise WARN); `asusd` running (FAIL) and `supergfxd` running (WARN), each OK when absent; socket connect (OK if connect succeeds, WARN if not found, FAIL with group name or gid on permission denied, WARN on other errors); capabilities summary (always OK) [doctor.rs:run] [doctor.rs:check_kernel] [doctor.rs:check_armoury] [doctor.rs:check_uinput] [doctor.rs:check_rivals] [doctor.rs:check_socket] [doctor.rs:check_caps].
- `doctor::report` returns exit code 1 if any check is `Fail`, otherwise 0; `Check::line` prefixes `OK`, `WARN` or `FAIL` and appends ` -> fix` only when `fix` is non-empty [doctor.rs:report] [doctor.rs:Check::line]. `parse_kernel` accepts suffixes after the digits (for example `6.19rc1`) and needs at least two dot-separated numeric parts [doctor.rs:parse_kernel].
- migrate-asusctl reads only `*.ron` files directly in `/etc/asusd`, sorted by path, each at most 1 MiB (`MAX_RON`); later files overwrite earlier values [migrate.rs:read_asusd] [migrate.rs:MAX_RON] [migrate.rs:tests::parses_known_keys_and_skips_unknown].
- migrate-asusctl conversions: `charge_control_end_threshold` is kept only in 40..=100; `platform_policy_on_ac` or `platform_profile_on_ac` and the `..._on_battery` equivalents are kept only if they match `quiet`, `balanced` or `performance` (case-insensitive); fan curves require 8 `pwm` values, 8 `temp` values and a fan of `cpu`, `gpu` or `mid`, with pwm converted to percent as `(p.min(255) * 100 + 127) / 255`; everything else is added to `notes` and skipped. Curves are informational and are not written to the config [migrate.rs:parse_ron] [migrate.rs:parse_curves] [migrate.rs:profile_name] [migrate.rs:run].
- migrate-asusctl `run`: only `charge_limit`, `ac_profile` and `bat_profile` are written into the proposal. The base is the current config file, or the embedded `config.example.toml` if none can be read. The proposal must pass `Config::parse` or `run` returns an error [migrate.rs:propose] [migrate.rs:set_key] [migrate.rs:run] [migrate.rs:EXAMPLE]. `set_key` replaces an existing key line before the first `[` line, or inserts the line before it [migrate.rs:set_key].
- migrate-asusctl dry run vs write: with `write == false` nothing is written and the report ends with `Nothing written`. With `write == true` and a path in `/nix/store` (by path, symlink target or canonical path), `run` returns an error containing NixOS option hints and writes nothing. Otherwise an existing file is copied to `<path>.bak` first, then the proposal is written [migrate.rs:run] [migrate.rs:in_nix_store] [migrate.rs:nix_hint] [migrate.rs:tests::dry_run_writes_nothing_and_write_makes_bak] [migrate.rs:tests::nix_store_config_is_never_written].
- `diff` returns a fixed message instead of a diff when either side exceeds 2000 lines [migrate.rs:diff].
- probe dump whitelist: DMI files `board_name`, `board_vendor`, `product_name`, `product_family`, `sys_vendor`, `bios_version`; ACPI `platform_profile` and `platform_profile_choices`; `/proc/sys/kernel/osrelease`; per armoury attribute the files in `ARMOURY_FILES`; hwmon directories whose `name` is `k10temp`, `coretemp`, `amdgpu`, `asus` or `asus_custom_fan_curve`, copying `name`, `fan*_input`, `fan*_label`, `temp*_input`, and `pwm*` only for `asus_custom_fan_curve`; power supplies of type `Battery` or `Mains` whose `scope` is not `Device`, limited to `PSU_FILES`; `uevent` of N-KEY HID devices keeping only `HID_ID=` and `HID_NAME=` lines; input nodes that are N-KEY or named `asus wmi hotkeys`, copying `name`, `id/vendor`, `id/product`, `capabilities/led` [probe.rs:dump] [probe.rs:DMI] [probe.rs:ARMOURY_FILES] [probe.rs:PSU_FILES] [probe.rs:HWMON_NAMES].
- probe size and type limits: each file must be a regular file (checked with `symlink_metadata`, so symlinks are skipped and counted as skipped), at most 64 KiB (`MAX_FILE`), and valid UTF-8; otherwise it is counted in `skipped` [probe.rs:Dumper::copy] [probe.rs:MAX_FILE].
- probe name protection: names containing `serial`, `uuid`, `uniq` or `phys` (case-insensitive), or equal to `manufacturer` or `model_name`, are never copied; directory entries are listed only if all bytes are ASCII alphanumeric or `_ . : -`, so entries with `/` or other characters are dropped [probe.rs:forbidden] [probe.rs:safe_name] [probe.rs:Dumper::list]. Destination paths are the source absolute path joined under `dest` [probe.rs:Dumper::copy].
- probe `dump` returns an error if `dest` exists as a directory and is not empty [probe.rs:dump] [probe.rs:tests::dump_copies_whitelist_and_never_identifiers].
- procs scanning: only entries of `/proc` whose names are all ASCII digits are used; each `comm` is read and the trailing newline removed; entries that fail to read are skipped; an unreadable `/proc` returns an empty set [procs.rs:scan_comms] [procs.rs:tests::scans_numeric_dirs_only].

## Side Effects
- `Capabilities::detect` reads sysfs, HID and evdev information through `BoardInfo::read`, `profile::read_choices`, `battery::charge_limit_path`, `armoury::read_all`, `fans::curve_channels`, `fans::read_cpu_temp_c`, `discover_asus_hid` and `discover_asus_inputs`; it writes nothing [caps.rs:Capabilities::detect].
- `Config::load` reads the given config file [config.rs:Config::load]. `RawRule::finish` prints a warning to stderr when a process name is truncated [config.rs:RawRule::finish].
- `doctor::run` reads `/proc/sys/kernel/osrelease`, checks `/sys/class/firmware-attributes/asus-armoury/attributes` and `/dev/uinput`, scans `/proc` via `scan_comms`, and connects to the given Unix socket without sending data; on permission denied it reads the socket's metadata and `/etc/group`. All paths go through `sys_path`. No subprocesses are spawned [doctor.rs:run] [doctor.rs:check_kernel] [doctor.rs:check_armoury] [doctor.rs:check_uinput] [doctor.rs:check_socket].
- `migrate::read_asusd` reads files in `/etc/asusd` [migrate.rs:read_asusd]. `migrate::run` reads the config file at `cfg_path`; with `write == true` it copies the file to `<cfg_path>.bak` and overwrites `cfg_path`. It also reads symlink and canonical path of the target to detect `/nix/store`. All paths go through `sys_path` [migrate.rs:run] [migrate.rs:in_nix_store]. The embedded example is compiled in with `include_str!("../config.example.toml")` [migrate.rs:EXAMPLE].
- `probe::dump` reads whitelisted `/sys` and `/proc` files and writes them under `dest`, creating directories and a `README` file there that contains the current UTC date computed from `SystemTime::now()` [probe.rs:dump] [probe.rs:today].
- `procs::scan_comms` reads `/proc` and `/proc/<pid>/comm` through `sys_path` [procs.rs:scan_comms].
- No module in these files reads environment variables or spawns processes [None found in caps.rs, config.rs, doctor.rs, migrate.rs, probe.rs, procs.rs].

## Verification
- Run: `cargo test --locked --lib`
