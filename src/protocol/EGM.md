# Daemon Text Protocol (`protocol`)

## Overview
The `protocol` component defines the one-line text commands that `rogctl`, the TUI and the daemon exchange, plus the client side of the Unix socket transport. It parses a command line into a typed `Command`, serialises it back to a canonical line, and executes it against hardware. The same `Command::execute` is shared by the daemon and by `rogctl` direct mode. `format_status` builds the text returned by the `status` command. The module root is [../protocol.rs](../protocol.rs); its submodules are `client.rs` and `command.rs` in this directory. The code reads hardware state through [../hid/EGM.md](../hid/EGM.md) and [../sysfs/EGM.md](../sysfs/EGM.md). The daemon-side socket server is not part of this component.

## Interface
- `[protocol.rs:client]` `pub mod client`: socket client (see below).
- `[protocol.rs:command]` `pub mod command`: command parsing, formatting and execution.
- `[protocol.rs:Command]`, `[protocol.rs:MuxMode]`, `[protocol.rs:PersistSlot]`: `pub use` re-exports from `command`.
- `[protocol.rs:DEFAULT_SOCKET]` `pub const DEFAULT_SOCKET: &str = "/run/rogd.sock"`.
- `[protocol.rs:format_status]` `pub fn format_status() -> String`: multi-line summary with sections: machine (DMI), profile, battery, optional CPU temperature, optional fan RPMs, ASUS Armoury attributes, HID ASUS N-KEY devices and `asus::kbd_backlight` presence.
- `[client.rs:TIMEOUT]` `pub const TIMEOUT: Duration` = 5 seconds.
- `[client.rs:connect]` `pub fn connect() -> io::Result<UnixStream>`: connects to `DEFAULT_SOCKET` resolved through `sys_path`.
- `[client.rs:connect_to]` `pub fn connect_to(path: &Path) -> io::Result<UnixStream>`: connects to a given path and sets timeouts.
- `[client.rs:request]` `pub fn request(stream, &Command) -> io::Result<Result<String, String>>`: sends one command, reads the reply.
- `[client.rs:send]` `pub fn send(&Command)`: `connect` followed by `request`.
- `[command.rs:MuxMode]` `pub enum MuxMode { Dedicated = 0, Hybrid = 1 }` with `[command.rs:MuxMode::as_str]` returning `"dedicated"` or `"hybrid"`.
- `[command.rs:PersistSlot]` `pub enum PersistSlot { Brightness, Aura, ChargeLimit, Fans }`: slot of `state.json` updated after a command succeeds.
- `[command.rs:Command]` `pub enum Command`, 18 variants: `Status`, `Caps`, `Restore`, `Rules`, `ProfileGet`, `ProfileNext`, `ProfileSet(PlatformProfile)`, `BatteryLimit(u8)`, `PowerSet { attr, value: i32 }`, `MuxGet`, `MuxSet(MuxMode)`, `FanAuto`, `FanSet(FanCurve)`, `AuraBrightness(u8)`, `AuraAutonomous(bool)`, `AuraLampArray { color, intensity: u8 }`, `AuraLeds(Vec<(u16, Rgb)>)`, `AuraColor { color, mode, speed, zone }`.
- `[command.rs:Command::parse]` `pub fn parse(line: &str) -> Result<Command, String>`: strict parser.
- `[command.rs:Command::is_query]` `pub fn is_query(&self) -> bool`: true for `Status`, `Caps`, `Rules`, `ProfileGet`, `MuxGet`.
- `[command.rs:Command::persist_slot]` `pub fn persist_slot(&self) -> Option<PersistSlot>`: `Brightness` for `AuraBrightness`; `Aura` for `AuraColor`, `AuraLampArray`, `AuraLeds`, `AuraAutonomous`; `ChargeLimit` for `BatteryLimit`; `Fans` for `FanAuto` and `FanSet`; otherwise `None`.
- `[command.rs:Command::execute]` `pub fn execute(&self) -> Result<String, String>`: applies the command to hardware; same as `execute_with(true)`.
- `[command.rs:Command::execute_with]` `pub fn execute_with(&self, reenable_curves: bool) -> Result<String, String>`: with `false`, `ProfileNext` and `ProfileSet` leave the fan `pwm*_enable` modes alone. The daemon passes `false` while `fan auto` is chosen.
- `[command.rs:Command]` implements `Display` (canonical wire form).

Wire verbs accepted by `[command.rs:Command::parse]` (first token, exact lowercase strings):

| Verb line | Variant | Kind |
|---|---|---|
| `status` | `Status` | query |
| `caps` | `Caps` | query |
| `rules` | `Rules` | query |
| `restore` | `Restore` | mutating, daemon-only |
| `profile` / `profile get` | `ProfileGet` | query |
| `profile next` | `ProfileNext` | mutating |
| `profile set <profile>` | `ProfileSet` | mutating |
| `battery limit <n>` | `BatteryLimit` | mutating |
| `power set <attr> <int>` | `PowerSet` | mutating |
| `mux` / `mux get` / `mux status` | `MuxGet` | query |
| `mux set <mode>` | `MuxSet` | mutating |
| `fan auto` | `FanAuto` | mutating |
| `fan set <cpu\|gpu\|mid> <spec>` | `FanSet` | mutating |
| `aura brightness <0..3>` | `AuraBrightness` | mutating |
| `aura autonomous <on\|off>` | `AuraAutonomous` | mutating |
| `aura lamparray <RRGGBB> [intensity]` | `AuraLampArray` | mutating |
| `aura leds <id:RRGGBB,...>` (intensity always 255) | `AuraLeds` | mutating |
| `aura color <RRGGBB> [mode] [speed] [zone]` | `AuraColor` | mutating |

## Invariants
- Framing: the client writes the `Display` form of the command followed by one `\n` (`[client.rs:request]`).
- Reply format: a reply starting with `OK\n` is `Ok(Ok(body))`; one starting with `ERR\n` is `Ok(Err(body))`; any other reply is `io::ErrorKind::InvalidData`. The body has trailing whitespace trimmed (`[client.rs:parse_reply]`).
- The client reads the reply until the peer closes the connection (`read_to_string` in `[client.rs:request]`), so one connection carries one command.
- A connect error means the command was never sent; a transport error after sending means the daemon may have applied it (`[client.rs:connect]`, `[client.rs:request]` doc comments).
- Socket path default is `/run/rogd.sock` (`[protocol.rs:DEFAULT_SOCKET]`), resolved through `sys_path` in `[client.rs:connect]`; `[client.rs:connect_to]` uses the given path unchanged.
- Timeout: 5 seconds for each read and each write call, set after `connect`, which itself has no timeout; a daemon that trickles data can hold a client longer than 5 s (`[client.rs:TIMEOUT]`, `[client.rs:connect_to]`). Test `silent_daemon_times_out_instead_of_hanging` expects the failure between 1x and 2x `TIMEOUT`.
- No maximum line size is enforced in this component. Not shown in code (`None` found in `client.rs`, `command.rs`).
- Parsing splits on Unicode whitespace (`split_whitespace`); there is no quoting or escaping (`[command.rs:Command::parse]`). Empty or blank input returns `Comando vacío`. Other parse errors: `Comando desconocido: '<verb>'`, `Sobran argumentos: '<rest>'`, and per-verb `Uso: ...` texts; a bare `aura` returns `USO_AURA` (`[command.rs:USO_AURA]`).
- Verbs and subcommands are case-sensitive and lowercase; only the `mux set` argument is lowercased with `to_ascii_lowercase` (`[command.rs:Command::parse_tokens]`). Colour, profile, mode, speed and zone parsing is delegated to `Rgb::from_hex`, `PlatformProfile::from_str`, `AuraMode::from_str`, `AuraSpeed::from_str`, `AuraZone::from_str`, `FanChannel::from_str`, whose rules are outside this component.
- Strict parsing: extra tokens give `Sobran argumentos: '<rest>'`; an optional argument that is absent takes its default, one that is present but invalid is an error (`[command.rs:Command::parse]`, `[command.rs:optional]`).
- Defaults: `aura lamparray` intensity 255; `aura color` mode `Static`, speed `Med`, zone `All` (`[command.rs:Command::parse_tokens]`).
- Ranges: `aura brightness` is 0..3 (above 3 is an error); `aura lamparray` intensity is parsed as `u8`; `battery limit` is parsed as `u8` here and the `40..100` range is documented in the usage text only, with checking left to `battery::set_charge_limit` (test `battery_power_and_mux_commands` expects `fuera de rango` for 30); `power set` value is parsed as `i32`; `aura leds` id is `u16`.
- Aliases: `profile` and `mux` alone mean get; `mux status` means get; `mux set` accepts `0|dedicated|dgpu` and `1|hybrid|optimus`; `aura autonomous` accepts `on|1|true` and `off|0|false` (`[command.rs:Command::parse_tokens]`).
- `aura leds`: entries are comma-separated `id:RRGGBB`; empty entries are skipped; no entries gives `Sin LEDs para actualizar`; a space after a comma is a separate token and produces the extra-argument error (test `strict_parse_rejects_typos_and_leftovers`).
- `fan set` takes the channel and the point spec as two tokens; the spec is parsed by `fans::parse_curve_spec` (test `fan_commands` expects `8 puntos` in errors).
- Round trip: `Command::parse(&cmd.to_string()) == Ok(cmd)`, and the canonical form has no newline (`[command.rs:Command]` doc comment; tests `display_is_canonical_and_parses_back`, `fuzz_parse_never_panics_and_roundtrips`). Aliases and omitted optionals normalise to the canonical form, for example `aura color 00ff00` becomes `aura color 00ff00 static med all`.
- Read-only vs mutating: only `Status`, `Caps`, `Rules`, `ProfileGet`, `MuxGet` are queries (`[command.rs:Command::is_query]`). The daemon does not log them and they do not count as rule actions (doc comment on `is_query`). Every other variant is mutating, including `Restore`.
- `Restore` and `Rules` return an error from `execute` (`restore requiere el daemon rogd`, `rules requiere el daemon rogd`); only the daemon handles them (`[command.rs:Command::execute]`).
- `execute` maps `io::ErrorKind::NotFound` to `not supported on this machine (<err>)`; other I/O errors use their message (`[command.rs:Command::execute]`).
- After `ProfileNext` and `ProfileSet` succeed, `fans::enable_custom_curves` is called when `reenable_curves` is true and its result is ignored (`[command.rs:Command::execute_with]`).
- `AuraLeds` sends every LED with intensity 255; `AuraColor` sends a black secondary colour, so two-colour modes are not reachable through it, and its reply prints the `Debug` names of mode, speed and zone (`[command.rs:Command::execute_with]`).
- Success replies are fixed texts that scripts may match, for example `Límite de carga ajustado a N%`, `Perfil aplicado: <p>`, `LampArray multi-LED aplicado a N LEDs` (`[command.rs:Command::execute_with]`).
- `MuxSet` writes `gpu_mux_mode` and reports that a reboot is needed (`[command.rs:Command::execute]`).
- Status text always contains the Armoury and HID sections; the CPU temperature, fan and pending-reboot lines appear only when data exists; missing values print `N/A` or `?` (`[protocol.rs:format_status]`).
- Reply language is mixed: most `execute` replies and parse errors are Spanish; the `status` text, the client transport error, `Invalid profile` and `not supported on this machine` are English (`[command.rs:Command::execute_with]`, `[command.rs:Command::parse_tokens]`, `[protocol.rs:format_status]`, `[client.rs:parse_reply]`).

## Side Effects
- Connects to a Unix stream socket (`[client.rs:connect]`, `[client.rs:connect_to]` via `UnixStream::connect`).
- Sets 5-second read and write timeouts on the stream (`[client.rs:connect_to]`).
- Writes one line to the socket and reads until EOF (`[client.rs:request]`).
- `format_status` reads DMI, platform profile, battery, hwmon temperature and fans, Armoury attributes, HID discovery and the existence of `/sys/class/leds/asus::kbd_backlight`, all through sysfs path helpers (`[protocol.rs:format_status]`).
- `Command::execute` writes hardware state: platform profile, fan `pwm*_enable` modes and fan curves, battery charge limit, Armoury attributes (including `gpu_mux_mode`), keyboard brightness over HID, LampArray and Aura effects (`[command.rs:Command::execute]`, delegating to `profile`, `fans`, `battery`, `armoury` and `hid::aura`).
- `Caps` runs `crate::caps::Capabilities::detect()` (`[command.rs:Command::execute]`).
- `[command.rs:PersistSlot]` and `[command.rs:Command::persist_slot]` only name a `state.json` slot; this component does not write that file.
- No environment variables are read in these files.

## Verification
- Run: `cargo test --locked protocol::`
