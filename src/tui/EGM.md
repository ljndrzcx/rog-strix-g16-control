# TUI (`rog-tui`)

## Overview
`tui` is the terminal front end of `rogd`, built on ratatui and crossterm. It runs one synchronous loop that draws a frame, polls the keyboard, and then runs timed refreshes. `state.rs` holds all UI state in `AppState`, reads hardware status through [sysfs](../sysfs/EGM.md), and sends every hardware change to the daemon as a [protocol](../protocol/EGM.md) `Command`. `render.rs` draws `AppState` without changing it, `monitor.rs` keeps client-side history, and `theme.rs` picks a light or dark palette from the KDE Plasma `kdeglobals` file. Aura types come from [hid](../hid/EGM.md). Which tabs and controls appear depends on the `Capabilities` that `AppState` holds. The command runners and the presets path are fields that tests replace.

## Interface
- `[mod.rs:monitor]`, `[mod.rs:render]`, `[mod.rs:state]`, `[mod.rs:theme]`: the four public submodules.
- `[mod.rs:run_tui]` `pub fn run_tui() -> io::Result<()>`: sets up the terminal, runs the event loop until quit, restores the terminal.
- `[render.rs:draw]` `pub fn draw(frame, &AppState)`: draws one frame, or a "too small" notice.
- `[state.rs:AURA_MODES]`, `[state.rs:AURA_SPEEDS]`, `[state.rs:AURA_ZONES]`: selectable Aura values (5 modes, 3 speeds, 6 zones).
- `[state.rs:LED_NAMES]`, `[state.rs:LED_SHORT]`, `[state.rs:LED_VISUAL_ROWS]`: names of the 8 LEDs and their on-screen order (keyboard 0-3, lightbar 5,7,6,4).
- `[state.rs:QUICK_COLORS]`: six named quick colours.
- `[state.rs:ActiveTab]`: enum `Aura | Power | Fans | Monitor`, with `ALL` and `title()`.
- `[state.rs:AuraTarget]`: enum `Global | Led(usize)`.
- `[state.rs:RgbPreset]`: serde struct `kind, color, mode, speed, zone, leds`, the preset file entry.
- `[state.rs:PowerSlider]`: struct `attr, label, unit, value, min, max, step`.
- `[state.rs:AppState]`: struct with all telemetry, navigation, Aura, Power, Fans and theme state. Its constructor is `new()`.
- `[state.rs:AppState]` navigation and capability methods: `apply_caps`, `visible_tabs`, `cycle_tab`, `goto_tab`, `profile_available`, `power_row_visible`, `step_power_row`, `fan_channels`, `warnings`.
- `[state.rs:AppState]` refresh methods: `refresh_rule`, `sample_monitor`, `refresh_telemetry`, `refresh_theme`, plus the readers `theme` and `theme_mode`.
- `[state.rs:AppState]` Aura methods: `current_rgb`, `current_rgb_mut`, `aura_cmd`, `leds_cmd`, `schedule_live_rgb`, `flush_live_rgb_if_due`, `save_preset`, `load_preset`.
- `[state.rs:AppState]` command methods: `run_cmd`, `set_profile`, `fan_channel`, `reload_fan_curve`, `fan_curve_spec`, `apply_fan_curve`, `apply_all_power`.
- `[state.rs:send_daemon_cmd]` `pub fn send_daemon_cmd(&Command) -> Result<String, String>`: sends through `client::send`.
- `[state.rs:send_daemon_quick]` `pub fn send_daemon_quick(&Command) -> Result<String, String>`: sends with 300 ms timeouts.
- `[state.rs:parse_active_rule]` `pub fn parse_active_rule(&str) -> Option<String>`: reads the `active:` line of a `rules` reply.
- `[state.rs:default_presets_path]`, `[state.rs:load_presets]`, `[state.rs:save_presets]`: locate, read and write the presets file.
- `[state.rs:parse_hex_rgb]` `pub fn parse_hex_rgb(&str) -> Option<[u8; 3]>`: parses a hex colour through `Rgb::from_hex`.
- `[monitor.rs:HISTORY_LEN]`, `[monitor.rs:TEMP_WARN_C]`: history length (200) and warning temperature (90.0).
- `[monitor.rs:Ring]`: fixed-size `u64` buffer with `push`, `tail`, `is_empty`, `max`.
- `[monitor.rs:Monitor]`: rings for `cpu`, `gpu`, `fans[3]` and `power`, with `sample` and `has_data`.
- `[monitor.rs:fmt_minutes]` `pub fn fmt_minutes(u32) -> String`: formats `2 h 05 min` or `45 min`.
- `[theme.rs:ThemeMode]`: enum `Light | Dark`, with `label()`.
- `[theme.rs:Theme]`: palette struct with constructors `for_mode`, `light`, `dark`.
- `[theme.rs:default_kdeglobals_path]` `pub fn default_kdeglobals_path() -> PathBuf`: path of `kdeglobals`.
- `[theme.rs:parse_kdeglobals_mode]` `pub fn parse_kdeglobals_mode(&str) -> Option<ThemeMode>`: reads the mode from `kdeglobals` text.
- `[theme.rs:detect_mode_from_path]` `pub fn detect_mode_from_path(&Path) -> ThemeMode`: reads a file and returns the mode.
- `[theme.rs:ThemeWatcher]`: watcher with `new`, `mode`, `set_mode`, `refresh`.

## Invariants
- Minimum terminal size is 110 columns by 30 rows. Below that, `draw` shows only a centred notice and truncates it by characters, so it does not panic at zero-size areas [render.rs:MIN_COLS] [render.rs:MIN_ROWS] [render.rs:draw_too_small] [render.rs:draw].
- Tab visibility: Aura needs `caps.aura` or `caps.lamparray`. Power needs at least one visible power row. Fans needs a non-empty `caps.fan_curves`. Monitor is always visible [state.rs:AppState::visible_tabs].
- Power rows: row 0 needs `caps.charge_limit`. Rows 1-5 need the slider attribute in `caps.armoury`. Rows 6-8 need `panel_overdrive`, `boot_sound` or `gpu_mux_mode` in `caps.armoury` [state.rs:AppState::power_row_visible] [state.rs:POWER_TOGGLE_ATTRS].
- `apply_caps` moves the current tab, power row and fan channel back to visible values. `step_power_row` skips hidden rows [state.rs:AppState::apply_caps] [state.rs:AppState::step_power_row].
- Profile keys `1`-`3` only act when `caps.profiles` contains that profile. The Profile box lists only the profiles available, or "not supported on this machine" when `caps.profiles` is empty [mod.rs:handle_key] [state.rs:AppState::profile_available] [render.rs:draw_profiles_and_tabs].
- Fan telemetry boxes are drawn only for the channels in `caps.fan_curves` [render.rs:draw_telemetry] [state.rs:AppState::fan_channels].
- Keys that quit: `q`, `Esc` and Ctrl+C. Only key presses are handled, not releases or repeats [mod.rs:handle_key] [mod.rs:run_tui].
- Key map [mod.rs:handle_key] [render.rs:draw_footer]:
  - Global: `Tab` / `BackTab` cycle the visible tabs, `F1`-`F4` jump to Aura, Power, Fans, Monitor; `1`-`3` set the profile; `q`, `Esc`, Ctrl+C quit.
  - Aura: `↑↓` or `k`/`j` move rows (wrapping 0-9); `←` or `h` decreases and `→` increases the row value; `l` sends a solid LampArray; `m` sends all 8 LEDs; `Enter` sends the colour on rows 0-7, picks a quick colour on row 8 (queued as a live send) and loads the preset slot on row 9; `s` saves the current colours to the preset slot (file only, no command).
  - Power: `↑↓` or `k`/`j` move rows; `←→` adjust; `Enter` or Space applies the row; `a` applies all visible sliders.
  - Fans: `f` switches fan channel; `Enter` applies the curve; `r` sends `fan auto` and reloads the curve.
- Keys that change hardware go through `run_cmd`, except `a`, which calls `cmd_runner` directly for each slider. These are `1`-`3` (`Command::ProfileSet`), Aura `Enter`, `l`, `m`, preset load, Aura brightness `←→`, the Power `Enter` actions and Fans `Enter` and `r`. Aura colour, mode, speed and zone edits send a command through `schedule_live_rgb`. `Monitor` has no key handler, so it is read-only [mod.rs:handle_key] [mod.rs:handle_aura_key] [mod.rs:handle_power_key] [mod.rs:handle_fans_key] [state.rs:AppState::schedule_live_rgb].
- Command variants the TUI sends: `Command::ProfileSet`, `AuraBrightness`, `AuraColor`, `AuraLeds`, `AuraLampArray` (intensity 255), `BatteryLimit`, `PowerSet { attr, value }`, `MuxSet(Hybrid|Dedicated)`, `FanSet`, `FanAuto`, and `Rules` for polling. The tests show the strings `profile set <id>`, `aura brightness N`, `aura lamparray RRGGBB 255`, `battery limit N`, `power set <attr> <v>`, `mux set hybrid|dedicated`, `fan set <ch> <spec>`, `fan auto` [mod.rs:tests::global_shortcuts] [mod.rs:tests::power_tab_keys] [mod.rs:tests::fans_tab_keys] [mod.rs:tests::aura_action_keys].
- Normal commands use `client::send` and report "Daemon unavailable (...)" on connection failure. The `rules` poll uses `client::connect` and `client::request` with 300 ms read and write timeouts [state.rs:send_daemon_cmd] [state.rs:send_daemon_quick].
- `run_cmd` shows the first line of a reply with a `✓` prefix, or the error with a `✗` prefix. Before sending any lighting command (`Aura` persist slot) it drops a queued live colour, so a direct send is never painted over by a stale one [state.rs:AppState::run_cmd].
- Poll intervals in `run_tui`: input poll 50 ms, theme check 500 ms, telemetry plus monitor sample 1500 ms, rules every 5 s (`RULE_POLL`; the first check runs on the first iteration). `refresh_rule` queries the daemon only when `daemon_online` is true, and clears `active_rule` on error [mod.rs:run_tui] [mod.rs:RULE_POLL] [state.rs:AppState::refresh_rule].
- `daemon_online` is true when the daemon socket path (`DEFAULT_SOCKET`) exists. It does not test the connection [state.rs:AppState::refresh_telemetry].
- Live RGB sending is throttled: at most one pending command is kept, and it is sent only after 65 ms since the last send. A newer edit replaces the pending one [state.rs:AppState::flush_live_rgb_if_due] [state.rs:AppState::schedule_live_rgb] [state.rs:AppState::pending_rgb_cmd].
- Monitor history: 200 samples per ring (about 5 min at the 1.5 s tick). The oldest sample is dropped when full. Missing sensors push nothing. Temperatures are rounded to whole degrees and battery power is stored in tenths of a watt [monitor.rs:HISTORY_LEN] [monitor.rs:Ring::push] [monitor.rs:Monitor::sample].
- Monitor tab: shows a "Not supported" message when no ring has data. Temperature rows use a 0-100 scale, fan rows a 6000 RPM scale, and the battery row a scale of at least 300 (30 W) [render.rs:draw_monitor_tab] [monitor.rs:Monitor::has_data].
- The status bar warns at `TEMP_WARN_C` (90 °C) for CPU or GPU, on a pending reboot, and when a rule is active. The CPU temperature box turns warn colour at 70 °C and error colour at 85 °C [state.rs:AppState::warnings] [render.rs:draw_telemetry] [render.rs:tests::renders_telemetry_thresholds_and_fan_bars_in_light_and_dark].
- Value clamping: keyboard brightness 0-3. Aura RGB channels 0-255, with step 5 or 15 with Shift. Battery limit 40-100 in steps of 5. Power sliders are clamped to their `min` and `max`, which are overridden by `armoury::read_attr` values when readable. Fan PWM is 0-100 in steps of 5. A fan point temperature is bounded by its neighbours, with 20 as the first lower bound and 100 as the last upper bound [mod.rs:adjust_aura_row] [mod.rs:adjust_power_row] [mod.rs:handle_fans_key] [state.rs:AppState::new].
- Navigation wraps. Aura has rows 0-9, Aura target cycles Global and LED 0-7, preset slots are 0-2, and the fan curve has 8 points [mod.rs:handle_aura_key] [mod.rs:adjust_aura_row] [mod.rs:handle_fans_key].
- Editing mode, speed or zone resets `aura_target` to `Global`. `Led(i)` indexes are clamped to 7 and preset slots to 2 [mod.rs:adjust_aura_row] [state.rs:AppState::current_rgb] [state.rs:AppState::save_preset] [state.rs:AppState::load_preset].
- Applying a fan curve first validates it with `fans::parse_curve_spec`. An invalid curve sets an error and sends nothing to the daemon [state.rs:AppState::apply_fan_curve].
- Power toggles: rows 6 and 7 send the flipped value on `Enter` and change on screen only if the command succeeded (`refresh_telemetry` does not reread them). Row 8 (GPU MUX) flips locally on `←→` and sends `MuxSet` on `Enter`, then refreshes telemetry. `a` sends all visible sliders only (not toggles or the charge limit) and shows the first error [mod.rs:handle_power_key] [mod.rs:adjust_power_row] [state.rs:AppState::apply_all_power].
- Preset file: a JSON array of `Option<RgbPreset>`. A missing or invalid file loads as three empty slots. Loading ignores invalid colour, mode, speed and zone fields. LED colours are applied only when exactly 8 are stored [state.rs:load_presets] [state.rs:AppState::load_preset] [state.rs:fs_tests::load_preset_ignores_bad_fields_and_clamps_led_index].
- The preset `kind` decides which command a load sends: `leds8` sends `AuraLeds`, `lamparray` sends `AuraLampArray`, anything else sends `AuraColor` [state.rs:AppState::load_preset].
- Theme detection order: luminance of `[Colors:Window] BackgroundNormal` (below 128 is dark), then `[KDE] LookAndFeelPackage`, then `[General] ColorScheme`. A name containing "dark" is dark, and one containing "light" or "classic" is light. If the file is missing or nothing matches, the mode is Dark [theme.rs:parse_kdeglobals_mode] [theme.rs:infer_mode_from_name] [theme.rs:detect_mode_from_path] [theme.rs:tests::missing_kdeglobals_defaults_to_dark].
- `ThemeWatcher::refresh` re-reads the file only when its `(mtime, length)` changed and returns true only when the mode changed [theme.rs:ThemeWatcher::refresh] [theme.rs:file_stamp].
- Borders use `BorderType::Plain` (square corners) in all blocks [render.rs:view_block] [render.rs:chrome_block] [render.rs:tests::uses_strictly_square_borders_across_all_tabs_and_modes].
- Terminal restore: a panic hook disables raw mode and leaves the alternate screen before calling the previous hook. A setup error after `enable_raw_mode` undoes raw mode and the alternate screen before returning. Inside the loop, a normal exit or a draw, poll or read error restores raw mode, the alternate screen and the cursor [mod.rs:run_tui].
- Test seams: `AppState.cmd_runner`, `AppState.rules_runner` (both `fn(&Command) -> Result<String, String>`) and `AppState.presets_path` are `pub(crate)` fields that tests replace. `full_caps` is a test-only capability set. Tests use `FakeRoot` for sysfs paths and ratatui's `TestBackend` for rendering [state.rs:AppState] [state.rs:full_caps] [mod.rs:tests] [render.rs:tests].

## Side Effects
- Terminal: enables raw mode and enters the alternate screen at start, and restores them at exit or panic [mod.rs:run_tui].
- Keyboard: reads crossterm events with `event::poll` and `event::read` [mod.rs:run_tui].
- Daemon socket: connects to `DEFAULT_SOCKET` (`/run/rogd.sock`, resolved through `sys_path` in the client) to send commands, and polls `rules` every 5 s while the socket path exists [state.rs:send_daemon_cmd] [state.rs:send_daemon_quick] [mod.rs:RULE_POLL].
- Sysfs reads: `AppState::new` and `refresh_telemetry` read board info, platform profile, battery state and power, CPU and GPU temperatures, fan RPMs and curves, armoury attributes and the pending-reboot flag. They also call `Capabilities::detect()` once at start [state.rs:AppState::new] [state.rs:AppState::refresh_telemetry] [state.rs:read_curve_pct].
- Presets file: reads and writes `$HOME/.config/rogd/rgb_presets.json` (falls back to `./.config/rogd/rgb_presets.json` when `HOME` is unset), creating parent directories on save. The file is read in `AppState::new` and written by `save_preset` [state.rs:default_presets_path] [state.rs:load_presets] [state.rs:save_presets].
- Plasma config: reads `$XDG_CONFIG_HOME/kdeglobals` when that variable is non-empty, otherwise `$HOME/.config/kdeglobals`, at start and when its metadata changes (checked every 500 ms) [theme.rs:default_kdeglobals_path] [theme.rs:ThemeWatcher] [mod.rs:run_tui].
- Panic hook: replaces the process panic hook [mod.rs:run_tui].
- Threads and spawned processes: None. The loop is single-threaded and blocks only in `event::poll` (50 ms) and in the daemon calls [mod.rs:run_tui].

## Verification
- Run: `cargo test --locked tui::`
