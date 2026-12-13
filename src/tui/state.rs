use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::caps::Capabilities;
use crate::hid::aura::{AuraMode, AuraSpeed, AuraZone, Rgb};
use crate::protocol::{client, Command, DEFAULT_SOCKET};
use crate::sysfs::profile::PlatformProfile;
use crate::sysfs::battery::BatteryPower;
use crate::sysfs::{armoury, battery, fans, profile, sys_path, BoardInfo};
use crate::tui::monitor::{Monitor, TEMP_WARN_C};
use crate::tui::theme::{default_kdeglobals_path, Theme, ThemeMode, ThemeWatcher};

pub const AURA_MODES: &[AuraMode] =
    &[AuraMode::Static, AuraMode::Breathe, AuraMode::RainbowCycle, AuraMode::RainbowWave, AuraMode::Pulse];
pub const AURA_SPEEDS: &[AuraSpeed] = &[AuraSpeed::Low, AuraSpeed::Med, AuraSpeed::High];
pub const AURA_ZONES: &[AuraZone] =
    &[AuraZone::All, AuraZone::Key1, AuraZone::Key2, AuraZone::Key3, AuraZone::Key4, AuraZone::Lightbar];

/// Physical names verified on the ASUS ROG Strix G16 (G614PR).
pub const LED_NAMES: [&str; 8] = [
    "L0 · Keyboard far left",
    "L1 · Keyboard mid left",
    "L2 · Keyboard mid right",
    "L3 · Keyboard far right",
    "L4 · Lightbar right 2",
    "L5 · Lightbar far left",
    "L6 · Lightbar right 1",
    "L7 · Lightbar left",
];

pub const LED_SHORT: [&str; 8] = [
    "K-FL ", "K-ML ", "K-MR ", "K-FR ",
    "B-R2 ", "B-FL ", "B-R1 ", "B-L  ",
];

/// Visual order left → right on the chassis:
/// Row 0 = Keyboard (0, 1, 2, 3), Row 1 = Lightbar (5, 7, 6, 4).
pub const LED_VISUAL_ROWS: [[usize; 4]; 2] = [
    [0, 1, 2, 3],
    [5, 7, 6, 4],
];

pub const QUICK_COLORS: &[(&str, [u8; 3])] = &[
    ("ROG Red", [0xff, 0x00, 0x33]),
    ("Cobalt", [0x33, 0x66, 0xff]),
    ("Cyan", [0x00, 0xff, 0xcc]),
    ("Violet", [0xa8, 0x55, 0xf7]),
    ("Amber", [0xff, 0x99, 0x00]),
    ("White", [0xff, 0xff, 0xff]),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTab {
    Aura = 0,
    Power = 1,
    Fans = 2,
    Monitor = 3,
}

impl ActiveTab {
    pub const ALL: [Self; 4] = [Self::Aura, Self::Power, Self::Fans, Self::Monitor];

    pub fn title(self) -> &'static str {
        match self {
            Self::Aura => " [F1] Aura ",
            Self::Power => " [F2] Power ",
            Self::Fans => " [F3] Fans ",
            Self::Monitor => " [F4] Monitor ",
        }
    }
}

/// `asus-armoury` attributes of rows 6..=8 of the Power tab.
const POWER_TOGGLE_ATTRS: [&str; 3] = ["panel_overdrive", "boot_sound", "gpu_mux_mode"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuraTarget {
    Global,
    Led(usize), // 0..8
}

/// Format 100% compatible with `~/.config/rogd/rgb_presets.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RgbPreset {
    pub kind: String, // "aura" | "leds8" | "lamparray"
    pub color: String,
    pub mode: String,
    pub speed: String,
    pub zone: String,
    pub leds: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct PowerSlider {
    pub attr: &'static str,
    pub label: &'static str,
    pub unit: &'static str,
    pub value: i32,
    pub min: i32,
    pub max: i32,
    pub step: i32,
}

pub struct AppState {
    // Identity and telemetry
    pub board: BoardInfo,
    pub daemon_online: bool,
    pub active_profile: String,
    pub bat_capacity: Option<u8>,
    pub bat_ac: Option<bool>,
    pub cpu_temp: Option<f32>,
    pub fan_rpms: [Option<u32>; 3], // CPU, GPU, MID
    pub gpu_temp: Option<f32>,
    pub bat_power: Option<BatteryPower>,
    /// What this machine exposes: decides visible tabs and controls.
    pub caps: Capabilities,
    pub monitor: Monitor,
    /// Active automatic rule according to the daemon (`None` = none, or no daemon).
    pub active_rule: Option<String>,

    // Navigation
    pub tab: ActiveTab,
    pub status_msg: String,
    pub status_is_err: bool,
    pub should_quit: bool,

    // --- Tab 1: Aura RGB & 8 LEDs ---
    // Selectable rows (0..=9):
    // 0: Keyboard brightness (0..3)
    // 1: Target (Global Aura vs LED 0..7)
    // 2: Red (R)
    // 3: Green (G)
    // 4: Blue (B)
    // 5: Aura mode
    // 6: Aura speed
    // 7: Aura zone
    // 8: Quick color presets
    // 9: Saved slots (Preset 1 / 2 / 3)
    pub aura_row: usize,
    pub kbd_brightness: u8,
    pub aura_target: AuraTarget,
    pub global_rgb: [u8; 3],
    pub led_rgb: [[u8; 3]; 8],
    pub mode_idx: usize,
    pub speed_idx: usize,
    pub zone_idx: usize,
    pub quick_color_idx: usize,
    pub preset_slot_idx: usize,
    pub last_rgb_kind: String,
    pub presets: [Option<RgbPreset>; 3],

    // Live RGB send throttle (~65 ms)
    pub pending_rgb_cmd: Option<Command>,
    pub last_rgb_sent: Instant,

    // --- Tab 2: Power, Battery and GPU MUX ---
    // Rows: 0 = Battery limit, 1..=5 = armoury sliders, 6 = Panel Overdrive, 7 = Boot Sound, 8 = GPU MUX
    pub power_row: usize,
    pub charge_limit: u8,
    pub sliders: Vec<PowerSlider>,
    pub panel_overdrive: bool,
    pub boot_sound: bool,
    pub gpu_mux_hybrid: bool,
    pub pending_reboot: bool,

    // --- Tab 3: Fan Curves ---
    pub fan_channel_idx: usize, // 0=cpu, 1=gpu, 2=mid
    pub fan_point_idx: usize,   // 0..8
    pub fan_points: [(u8, u8); 8], // (temp_c, pct 0..100)

    // Neo-Win98 theme synced live with Plasma 6 (`kdeglobals`)
    pub theme_watcher: ThemeWatcher,

    // Injectable seams for tests (by default they point at the real daemon/path)
    pub(crate) cmd_runner: fn(&Command) -> Result<String, String>,
    pub(crate) rules_runner: fn(&Command) -> Result<String, String>,
    pub(crate) presets_path: PathBuf,
}

impl AppState {
    pub fn new() -> Self {
        let board = BoardInfo::read();
        let presets_path = default_presets_path();
        let presets = load_presets(&presets_path);

        let mut sliders = vec![
            PowerSlider { attr: "ppt_pl1_spl", label: "CPU sustained", unit: "W", value: 120, min: 30, max: 120, step: 5 },
            PowerSlider { attr: "ppt_pl2_sppt", label: "CPU peak", unit: "W", value: 140, min: 65, max: 145, step: 5 },
            PowerSlider { attr: "nv_tgp", label: "GPU power", unit: "W", value: 115, min: 65, max: 115, step: 5 },
            PowerSlider { attr: "nv_dynamic_boost", label: "GPU boost", unit: "W", value: 25, min: 5, max: 25, step: 1 },
            PowerSlider { attr: "nv_temp_target", label: "GPU max temp", unit: "°C", value: 87, min: 75, max: 87, step: 1 },
        ];
        for s in &mut sliders {
            if let Ok(a) = armoury::read_attr(s.attr) {
                s.value = a.current;
                if let Some(lo) = a.min { s.min = lo; }
                if let Some(hi) = a.max { s.max = hi; }
            }
        }

        let bat = battery::read_status();
        let panel_overdrive = armoury::read_attr("panel_overdrive").map(|a| a.current == 1).unwrap_or(false);
        let boot_sound = armoury::read_attr("boot_sound").map(|a| a.current == 1).unwrap_or(false);
        let gpu_mux_hybrid = armoury::read_attr("gpu_mux_mode").map(|a| a.current == 1).unwrap_or(false);
        let fan_points = read_curve_pct(fans::FanChannel::Cpu);

        let caps = Capabilities::detect();
        let mut app = Self {
            board,
            daemon_online: false,
            active_profile: "balanced".into(),
            bat_capacity: bat.capacity,
            bat_ac: bat.ac_online,
            cpu_temp: None,
            fan_rpms: [None, None, None],
            gpu_temp: None,
            bat_power: None,
            caps,
            monitor: Monitor::default(),
            active_rule: None,
            tab: ActiveTab::Aura,
            status_msg: "Ready.".into(),
            status_is_err: false,
            should_quit: false,
            aura_row: 0,
            kbd_brightness: 2,
            aura_target: AuraTarget::Global,
            global_rgb: [0xff, 0x00, 0x33],
            led_rgb: [
                [0xff, 0x00, 0x33], [0x33, 0x66, 0xff], [0x00, 0xff, 0xcc], [0xa8, 0x55, 0xf7],
                [0xff, 0x00, 0x33], [0x33, 0x66, 0xff], [0x00, 0xff, 0xcc], [0xa8, 0x55, 0xf7],
            ],
            mode_idx: 0,
            speed_idx: 1,
            zone_idx: 0,
            quick_color_idx: 0,
            preset_slot_idx: 0,
            last_rgb_kind: "aura".into(),
            presets,
            pending_rgb_cmd: None,
            last_rgb_sent: Instant::now() - Duration::from_secs(1),
            power_row: 0,
            charge_limit: bat.charge_limit.unwrap_or(80),
            sliders,
            panel_overdrive,
            boot_sound,
            gpu_mux_hybrid,
            pending_reboot: armoury::pending_reboot(),
            fan_channel_idx: 0,
            fan_point_idx: 0,
            fan_points,
            theme_watcher: ThemeWatcher::new(default_kdeglobals_path()),
            cmd_runner: send_daemon_cmd,
            rules_runner: send_daemon_quick,
            presets_path,
        };
        app.apply_caps();
        app.refresh_telemetry();
        app
    }

    /// Clamps the selected tab, row and fan to what `caps` allows to be seen.
    pub fn apply_caps(&mut self) {
        if !self.visible_tabs().contains(&self.tab) {
            self.tab = self.visible_tabs()[0];
        }
        if !self.power_row_visible(self.power_row) {
            self.step_power_row(1);
        }
        self.fan_channel_idx = self.fan_channel_idx.min(self.fan_channels().len().saturating_sub(1));
    }

    /// Tabs the machine supports; Monitor is always there (shows "not supported" if there are no sensors).
    pub fn visible_tabs(&self) -> Vec<ActiveTab> {
        ActiveTab::ALL
            .into_iter()
            .filter(|t| match t {
                ActiveTab::Aura => self.caps.aura || self.caps.lamparray,
                ActiveTab::Power => (0..9).any(|r| self.power_row_visible(r)),
                ActiveTab::Fans => !self.caps.fan_curves.is_empty(),
                ActiveTab::Monitor => true,
            })
            .collect()
    }

    pub fn cycle_tab(&mut self, dir: isize) {
        let tabs = self.visible_tabs();
        let cur = tabs.iter().position(|t| *t == self.tab).unwrap_or(0) as isize;
        self.tab = tabs[(cur + dir).rem_euclid(tabs.len() as isize) as usize];
    }

    /// Jumps to the tab `ALL[idx]` (F1..F4 shortcuts) only if the machine supports it.
    pub fn goto_tab(&mut self, idx: usize) {
        if let Some(t) = ActiveTab::ALL.get(idx).filter(|t| self.visible_tabs().contains(t)) {
            self.tab = *t;
        }
    }

    pub fn profile_available(&self, id: &str) -> bool {
        self.caps.profiles.iter().any(|p| p == id)
    }

    /// Power rows: 0 = charge limit, 1..=5 = sliders, 6..=8 = `POWER_TOGGLE_ATTRS` toggles.
    pub fn power_row_visible(&self, row: usize) -> bool {
        let has = |a: &str| self.caps.armoury.iter().any(|x| x == a);
        match row {
            0 => self.caps.charge_limit,
            1..=5 => self.sliders.get(row - 1).is_some_and(|s| has(s.attr)),
            6..=8 => has(POWER_TOGGLE_ATTRS[row - 6]),
            _ => false,
        }
    }

    /// Moves the selection to the next visible row (wrapping); if none is visible, it stays.
    pub fn step_power_row(&mut self, dir: isize) {
        for k in 1..=9 {
            let r = (self.power_row as isize + dir * k).rem_euclid(9) as usize;
            if self.power_row_visible(r) {
                self.power_row = r;
                return;
            }
        }
    }

    /// Fans with a curve on this machine (2 or 3).
    pub fn fan_channels(&self) -> Vec<fans::FanChannel> {
        self.caps.fan_curves.iter().filter_map(|s| fans::FanChannel::from_str(s)).collect()
    }

    /// Status bar warnings: high temperature, pending reboot and active automatic rule.
    pub fn warnings(&self) -> Vec<String> {
        let mut w = Vec::new();
        let hot = [self.cpu_temp, self.gpu_temp].into_iter().flatten().fold(0.0_f32, f32::max);
        if hot >= TEMP_WARN_C {
            w.push(format!("[!] High temperature: {hot:.0}°C"));
        }
        if self.pending_reboot {
            w.push("[!] Reboot pending (MUX)".into());
        }
        if let Some(r) = &self.active_rule {
            w.push(format!("Rule: {r}"));
        }
        w
    }

    /// Asks the daemon for the active rule; with no daemon or on error, it clears silently.
    pub fn refresh_rule(&mut self) {
        self.active_rule = if self.daemon_online {
            (self.rules_runner)(&Command::Rules).ok().and_then(|r| parse_active_rule(&r))
        } else {
            None
        };
    }

    /// Adds the current reading to the monitor history (once per tick).
    pub fn sample_monitor(&mut self) {
        let power = self.bat_power.as_ref().map(|p| p.power_uw);
        self.monitor.sample(self.cpu_temp, self.gpu_temp, self.fan_rpms, power);
    }

    pub fn theme(&self) -> Theme {
        Theme::for_mode(self.theme_watcher.mode())
    }

    pub fn theme_mode(&self) -> ThemeMode {
        self.theme_watcher.mode()
    }

    pub fn refresh_theme(&mut self) -> bool {
        self.theme_watcher.refresh()
    }

    pub fn refresh_telemetry(&mut self) {
        self.daemon_online = sys_path(DEFAULT_SOCKET).exists();
        if let Ok(p) = profile::read_profile() {
            self.active_profile = p.as_str().to_string();
        }
        let bat = battery::read_status();
        self.bat_capacity = bat.capacity;
        self.bat_ac = bat.ac_online;
        self.cpu_temp = fans::read_cpu_temp_c();
        self.gpu_temp = fans::read_gpu_temp_c();
        self.bat_power = battery::read_power();

        self.fan_rpms = [None, None, None];
        for r in fans::read_fan_rpms() {
            match r.label.as_str() {
                "cpu_fan" => self.fan_rpms[0] = Some(r.rpm),
                "gpu_fan" => self.fan_rpms[1] = Some(r.rpm),
                "mid_fan" => self.fan_rpms[2] = Some(r.rpm),
                _ => {}
            }
        }
        self.pending_reboot = armoury::pending_reboot();
    }

    pub fn current_rgb(&self) -> [u8; 3] {
        match self.aura_target {
            AuraTarget::Global => self.global_rgb,
            AuraTarget::Led(i) => self.led_rgb[i.min(7)],
        }
    }

    pub fn current_rgb_mut(&mut self) -> &mut [u8; 3] {
        match self.aura_target {
            AuraTarget::Global => &mut self.global_rgb,
            AuraTarget::Led(i) => &mut self.led_rgb[i.min(7)],
        }
    }

    pub fn aura_cmd(&self) -> Command {
        let [r, g, b] = self.global_rgb;
        Command::AuraColor {
            color: Rgb { r, g, b },
            mode: AURA_MODES[self.mode_idx],
            speed: AURA_SPEEDS[self.speed_idx],
            zone: AURA_ZONES[self.zone_idx],
        }
    }

    pub fn leds_cmd(&self) -> Command {
        Command::AuraLeds(
            self.led_rgb
                .iter()
                .enumerate()
                .map(|(i, &[r, g, b])| (i as u16, Rgb { r, g, b }))
                .collect(),
        )
    }

    pub fn schedule_live_rgb(&mut self) {
        match self.aura_target {
            AuraTarget::Global => {
                self.last_rgb_kind = "aura".into();
                self.pending_rgb_cmd = Some(self.aura_cmd());
            }
            AuraTarget::Led(_) => {
                self.last_rgb_kind = "leds8".into();
                self.pending_rgb_cmd = Some(self.leds_cmd());
            }
        }
    }

    /// Sends the pending RGB command if >= 65 ms have passed since the last send.
    pub fn flush_live_rgb_if_due(&mut self) {
        if self.last_rgb_sent.elapsed() < Duration::from_millis(65) {
            return;
        }
        if let Some(cmd) = self.pending_rgb_cmd.take() {
            self.last_rgb_sent = Instant::now();
            self.run_cmd(&cmd);
        }
    }

    pub fn run_cmd(&mut self, cmd: &Command) {
        // A direct lighting send (Enter, `l`, `m`, preset) supersedes any live color still queued:
        // otherwise the stale one would be flushed afterwards and paint over it.
        if cmd.persist_slot() == Some(crate::protocol::PersistSlot::Aura) {
            self.pending_rgb_cmd = None;
        }
        match (self.cmd_runner)(cmd) {
            Ok(msg) => {
                self.status_msg = match msg.lines().next() {
                    Some(first) => format!("✓ {first}"),
                    None => format!("✓ {cmd}"),
                };
                self.status_is_err = false;
            }
            Err(err) => {
                self.status_msg = format!("✗ {err}");
                self.status_is_err = true;
            }
        }
    }

    pub fn set_profile(&mut self, p: PlatformProfile) {
        self.run_cmd(&Command::ProfileSet(p));
        self.refresh_telemetry();
    }

    pub fn save_preset(&mut self, slot: usize) {
        let slot = slot.min(2);
        let [r, g, b] = self.global_rgb;
        let preset = RgbPreset {
            kind: self.last_rgb_kind.clone(),
            color: format!("#{r:02x}{g:02x}{b:02x}"),
            mode: AURA_MODES[self.mode_idx].as_str().to_string(),
            speed: AURA_SPEEDS[self.speed_idx].as_str().to_string(),
            zone: AURA_ZONES[self.zone_idx].as_str().to_string(),
            leds: self
                .led_rgb
                .iter()
                .map(|[lr, lg, lb]| format!("#{lr:02x}{lg:02x}{lb:02x}"))
                .collect(),
        };
        self.presets[slot] = Some(preset);
        match save_presets(&self.presets, &self.presets_path) {
            Ok(()) => {
                self.status_msg = format!("✓ Preset {} saved ({}).", slot + 1, self.last_rgb_kind);
                self.status_is_err = false;
            }
            Err(e) => {
                self.status_msg = format!("✗ Error saving preset: {e}");
                self.status_is_err = true;
            }
        }
    }

    pub fn load_preset(&mut self, slot: usize) {
        let slot = slot.min(2);
        let Some(preset) = self.presets[slot].clone() else {
            self.status_msg = format!("Preset {} is empty — press 's' to save the current RGB.", slot + 1);
            self.status_is_err = false;
            return;
        };
        if let Some(rgb) = parse_hex_rgb(&preset.color) {
            self.global_rgb = rgb;
        }
        if preset.leds.len() == 8 {
            for (i, hx) in preset.leds.iter().enumerate() {
                if let Some(rgb) = parse_hex_rgb(hx) {
                    self.led_rgb[i] = rgb;
                }
            }
        }
        if let Some(idx) = AURA_MODES.iter().position(|m| m.as_str() == preset.mode) {
            self.mode_idx = idx;
        }
        if let Some(idx) = AURA_SPEEDS.iter().position(|s| s.as_str() == preset.speed) {
            self.speed_idx = idx;
        }
        if let Some(idx) = AURA_ZONES.iter().position(|z| z.as_str() == preset.zone) {
            self.zone_idx = idx;
        }
        self.last_rgb_kind = preset.kind.clone();
        match preset.kind.as_str() {
            "leds8" => {
                let cmd = self.leds_cmd();
                self.run_cmd(&cmd);
            }
            "lamparray" => {
                let [r, g, b] = self.global_rgb;
                self.run_cmd(&Command::AuraLampArray { color: Rgb { r, g, b }, intensity: 255 });
            }
            _ => {
                let cmd = self.aura_cmd();
                self.run_cmd(&cmd);
            }
        }
    }

    pub fn fan_channel(&self) -> fans::FanChannel {
        self.fan_channels().get(self.fan_channel_idx).copied().unwrap_or(fans::FanChannel::Cpu)
    }

    pub fn reload_fan_curve(&mut self) {
        self.fan_points = read_curve_pct(self.fan_channel());
    }

    pub fn fan_curve_spec(&self) -> String {
        self.fan_points
            .iter()
            .map(|(t, p)| format!("{t}:{p}"))
            .collect::<Vec<_>>()
            .join(",")
    }

    pub fn apply_fan_curve(&mut self) {
        match fans::parse_curve_spec(self.fan_channel(), &self.fan_curve_spec()) {
            Ok(curve) => self.run_cmd(&Command::FanSet(curve)),
            Err(err) => {
                self.status_msg = format!("✗ {err}");
                self.status_is_err = true;
            }
        }
    }

    pub fn apply_all_power(&mut self) {
        let cmds: Vec<Command> = self
            .sliders
            .iter()
            .enumerate()
            .filter(|(i, _)| self.power_row_visible(i + 1))
            .map(|(_, s)| Command::PowerSet { attr: s.attr.to_string(), value: s.value })
            .collect();
        let mut errs = Vec::new();
        for c in cmds {
            if let Err(e) = (self.cmd_runner)(&c) {
                errs.push(e);
            }
        }
        if errs.is_empty() {
            self.status_msg = "✓ CPU/GPU limits applied.".into();
            self.status_is_err = false;
        } else {
            self.status_msg = format!("✗ {}", errs[0]);
            self.status_is_err = true;
        }
    }
}

/// Capabilities of a full G614PR, for tests that need all the controls.
#[cfg(test)]
pub(crate) fn full_caps() -> Capabilities {
    Capabilities::from_text(
        "board=G614PR\nprofiles=quiet,balanced,performance\ncharge_limit=yes\n\
         armoury=ppt_pl1_spl,ppt_pl2_sppt,nv_tgp,nv_dynamic_boost,nv_temp_target,panel_overdrive,boot_sound,gpu_mux_mode\n\
         fan_curves=cpu,gpu,mid\ncpu_temp=yes\naura=yes\nlamparray=no\nhotkeys=no\n",
    )
}

pub fn send_daemon_cmd(cmd: &Command) -> Result<String, String> {
    client::send(cmd).unwrap_or_else(|e| Err(format!("Daemon unavailable ({e})")))
}

/// Same as `send_daemon_cmd` but with a short timeout: it is called from the UI loop, without any user action.
pub fn send_daemon_quick(cmd: &Command) -> Result<String, String> {
    let stream = client::connect().map_err(|e| e.to_string())?;
    let t = Some(Duration::from_millis(300));
    stream.set_read_timeout(t).and_then(|_| stream.set_write_timeout(t)).map_err(|e| e.to_string())?;
    client::request(stream, cmd).map_err(|e| e.to_string())?
}

/// Extracts the name from the `active: <name|none>` line of the `rules` reply.
pub fn parse_active_rule(resp: &str) -> Option<String> {
    let name = resp.lines().find_map(|l| l.strip_prefix("active:"))?.trim();
    (!name.is_empty() && name != "none").then(|| name.to_string())
}

pub fn default_presets_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".config/rogd/rgb_presets.json")
}

pub fn load_presets(path: &Path) -> [Option<RgbPreset>; 3] {
    let Ok(raw) = fs::read_to_string(path) else {
        return [None, None, None];
    };
    let Ok(vec) = serde_json::from_str::<Vec<Option<RgbPreset>>>(&raw) else {
        return [None, None, None];
    };
    [
        vec.first().cloned().flatten(),
        vec.get(1).cloned().flatten(),
        vec.get(2).cloned().flatten(),
    ]
}

pub fn save_presets(slots: &[Option<RgbPreset>; 3], path: &Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(&slots.to_vec())
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    fs::write(path, json)
}

pub fn parse_hex_rgb(hex: &str) -> Option<[u8; 3]> {
    Rgb::from_hex(hex).ok().map(|c| [c.r, c.g, c.b])
}

fn read_curve_pct(ch: fans::FanChannel) -> [(u8, u8); 8] {
    let fallback = [
        (30, 0), (45, 10), (55, 25), (65, 40),
        (75, 60), (82, 75), (88, 90), (93, 100),
    ];
    let Ok(curve) = fans::read_fan_curve(ch) else {
        return fallback;
    };
    let mut out = fallback;
    for (i, pt) in curve.points.iter().enumerate() {
        out[i] = (pt.temp_c, fans::pwm_to_pct(pt.pwm));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_rgb_presets_json() {
        let tmp = std::env::temp_dir().join("rogd_tui_presets_test.json");
        let slots: [Option<RgbPreset>; 3] = [
            Some(RgbPreset {
                kind: "leds8".into(),
                color: "#ff0033".into(),
                mode: "static".into(),
                speed: "med".into(),
                zone: "all".into(),
                leds: vec!["#ff0033".into(); 8],
            }),
            None,
            None,
        ];
        save_presets(&slots, &tmp).unwrap();
        let loaded = load_presets(&tmp);
        let _ = fs::remove_file(&tmp);
        assert_eq!(loaded[0], slots[0]);
        assert!(loaded[1].is_none());
    }

    #[test]
    fn parse_hex_rgb_valid_and_invalid_boundaries() {
        assert_eq!(parse_hex_rgb("#ff0033"), Some([255, 0, 51]));
        assert_eq!(parse_hex_rgb("  010203 \n"), Some([1, 2, 3]));
        assert_eq!(parse_hex_rgb("#fff"), None);
        assert_eq!(parse_hex_rgb("#1234567"), None);
        assert_eq!(parse_hex_rgb("zzzzzz"), None);
    }

    #[test]
    fn rgb_targets_and_command_formatters() {
        let mut app = AppState::new();
        app.global_rgb = [0x12, 0x34, 0x56];
        app.mode_idx = 1;
        app.speed_idx = 2;
        app.zone_idx = 1;
        app.aura_target = AuraTarget::Global;
        assert_eq!(app.current_rgb(), [0x12, 0x34, 0x56]);
        *app.current_rgb_mut() = [0xab, 0xcd, 0xef];
        assert_eq!(app.global_rgb, [0xab, 0xcd, 0xef]);
        assert_eq!(app.aura_cmd().to_string(), "aura color abcdef breathe high key1");

        app.aura_target = AuraTarget::Led(2);
        *app.current_rgb_mut() = [0x10, 0x20, 0x30];
        assert_eq!(app.current_rgb(), [0x10, 0x20, 0x30]);
        assert!(app.leds_cmd().to_string().starts_with("aura leds 0:"));
        assert!(app.leds_cmd().to_string().contains("2:102030"));
    }

    #[test]
    fn schedule_live_rgb_and_throttle_guard() {
        let mut app = AppState::new();
        app.global_rgb = [0x11, 0x22, 0x33];
        app.aura_target = AuraTarget::Global;
        app.schedule_live_rgb();
        assert_eq!(app.last_rgb_kind, "aura");
        assert_eq!(app.pending_rgb_cmd, Some(app.aura_cmd()));

        // Within 65ms window: must NOT consume pending_rgb_cmd (no daemon call).
        app.last_rgb_sent = Instant::now();
        app.flush_live_rgb_if_due();
        assert!(app.pending_rgb_cmd.is_some());

        app.aura_target = AuraTarget::Led(0);
        app.schedule_live_rgb();
        assert_eq!(app.last_rgb_kind, "leds8");
        assert_eq!(app.pending_rgb_cmd, Some(app.leds_cmd()));
    }

    #[test]
    fn fan_channel_curve_spec_and_presets_path() {
        let mut app = AppState::new();
        app.caps = full_caps();
        app.apply_caps();
        app.fan_channel_idx = 0;
        assert_eq!(app.fan_channel().label(), "cpu");
        app.fan_channel_idx = 1;
        assert_eq!(app.fan_channel().label(), "gpu");
        app.fan_channel_idx = 2;
        assert_eq!(app.fan_channel().label(), "mid");

        app.fan_points = [
            (30, 0), (45, 10), (55, 25), (65, 40),
            (75, 60), (82, 75), (88, 90), (93, 100),
        ];
        assert_eq!(
            app.fan_curve_spec(),
            "30:0,45:10,55:25,65:40,75:60,82:75,88:90,93:100"
        );

        let path = default_presets_path();
        assert!(path.ends_with(".config/rogd/rgb_presets.json"));
    }

    #[test]
    fn mocked_daemon_commands_presets_and_throttle() {
        fn mock_ok(cmd: &Command) -> Result<String, String> {
            Ok(format!("RAN:{cmd}"))
        }
        fn mock_err(_cmd: &Command) -> Result<String, String> {
            Err("boom".into())
        }

        let mut app = AppState::new();
        app.caps = full_caps();
        app.apply_caps();
        app.cmd_runner = mock_ok;
        let tmp = std::env::temp_dir().join("rogd_tui_state_save_test.json");
        app.presets_path = tmp.clone();

        // run_cmd Ok & Err
        app.run_cmd(&Command::Status);
        assert_eq!(app.status_msg, "✓ RAN:status");
        assert!(!app.status_is_err);
        app.cmd_runner = mock_err;
        app.run_cmd(&Command::Status);
        assert_eq!(app.status_msg, "✗ boom");
        assert!(app.status_is_err);

        // set_profile, apply_fan_curve, apply_all_power
        app.cmd_runner = mock_ok;
        app.set_profile(PlatformProfile::Quiet);
        assert_eq!(app.status_msg, "✓ RAN:profile set quiet");

        app.fan_channel_idx = 0;
        app.fan_points = [
            (30, 0), (45, 10), (55, 25), (65, 40),
            (75, 60), (82, 75), (88, 90), (93, 100),
        ];
        app.apply_fan_curve();
        assert_eq!(
            app.status_msg,
            "✓ RAN:fan set cpu 30:0,45:10,55:25,65:40,75:60,82:75,88:90,93:100"
        );

        // An invalid curve is rejected in the TUI, without reaching the daemon.
        app.fan_points[1].0 = 25;
        app.cmd_runner = mock_err;
        app.apply_fan_curve();
        assert!(app.status_is_err && app.status_msg.starts_with("✗ "), "{}", app.status_msg);
        app.cmd_runner = mock_ok;

        app.apply_all_power();
        assert_eq!(app.status_msg, "✓ CPU/GPU limits applied.");
        assert!(!app.status_is_err);
        app.cmd_runner = mock_err;
        app.apply_all_power();
        assert_eq!(app.status_msg, "✗ boom");
        assert!(app.status_is_err);

        // flush_live_rgb_if_due when due (>= 65ms)
        app.cmd_runner = mock_ok;
        app.pending_rgb_cmd = Some(Command::parse("aura color 112233 static med all").unwrap());
        app.last_rgb_sent = Instant::now() - Duration::from_millis(100);
        app.flush_live_rgb_if_due();
        assert!(app.pending_rgb_cmd.is_none());
        assert_eq!(app.status_msg, "✓ RAN:aura color 112233 static med all");
        // A direct lighting send drops a queued live color; a non-lighting command keeps it.
        app.pending_rgb_cmd = Some(Command::parse("aura color 445566").unwrap());
        app.run_cmd(&Command::parse("profile set quiet").unwrap());
        assert!(app.pending_rgb_cmd.is_some());
        app.run_cmd(&Command::parse("aura lamparray ff0000").unwrap());
        assert!(app.pending_rgb_cmd.is_none());

        // save_preset + load_preset (empty, aura, leds8, lamparray)
        app.presets = [None, None, None];
        app.load_preset(0);
        assert!(app.status_msg.contains("Preset 1 is empty"));

        app.global_rgb = [0x12, 0x34, 0x56];
        app.mode_idx = 1;
        app.speed_idx = 2;
        app.zone_idx = 1;
        app.last_rgb_kind = "aura".into();
        app.save_preset(0);
        assert!(app.status_msg.contains("Preset 1 saved"));
        assert!(tmp.exists());
        let _ = fs::remove_file(&tmp);

        // Mutate state then restore via load_preset("aura")
        app.global_rgb = [0, 0, 0];
        app.mode_idx = 0;
        app.speed_idx = 0;
        app.zone_idx = 0;
        app.load_preset(0);
        assert_eq!(app.global_rgb, [0x12, 0x34, 0x56]);
        assert_eq!(app.mode_idx, 1);
        assert_eq!(app.speed_idx, 2);
        assert_eq!(app.zone_idx, 1);
        assert!(app.status_msg.starts_with("✓ RAN:aura color 123456"));

        // load_preset("leds8")
        app.presets[1] = Some(RgbPreset {
            kind: "leds8".into(),
            color: "#112233".into(),
            mode: AURA_MODES[0].as_str().into(),
            speed: AURA_SPEEDS[0].as_str().into(),
            zone: AURA_ZONES[0].as_str().into(),
            leds: vec!["#010203".into(); 8],
        });
        app.load_preset(1);
        assert_eq!(app.led_rgb[0], [1, 2, 3]);
        assert!(app.status_msg.starts_with("✓ RAN:aura leds 0:010203"));

        // load_preset("lamparray")
        app.presets[2] = Some(RgbPreset {
            kind: "lamparray".into(),
            color: "#abcdef".into(),
            mode: AURA_MODES[0].as_str().into(),
            speed: AURA_SPEEDS[0].as_str().into(),
            zone: AURA_ZONES[0].as_str().into(),
            leds: vec![],
        });
        app.load_preset(2);
        assert_eq!(app.status_msg, "✓ RAN:aura lamparray abcdef 255");
    }
}

#[cfg(test)]
mod fs_tests {
    use super::*;
    use crate::sysfs::fake::FakeRoot;

    const ARM: &str = "/sys/class/firmware-attributes/asus-armoury/attributes";
    const CURVE: &str = "/sys/class/hwmon/hwmon5";

    #[test]
    fn new_reads_hardware_limits_and_curve() {
        let r = FakeRoot::new();
        r.write(&format!("{ARM}/nv_tgp/current_value"), "100\n")
            .write(&format!("{ARM}/nv_tgp/min_value"), "60\n")
            .write(&format!("{ARM}/nv_tgp/max_value"), "125\n")
            .write(&format!("{ARM}/ppt_pl1_spl/current_value"), "50\n")
            .write(&format!("{ARM}/panel_overdrive/current_value"), "1\n")
            .write(&format!("{ARM}/boot_sound/current_value"), "0\n")
            .write(&format!("{ARM}/gpu_mux_mode/current_value"), "1\n")
            .write("/sys/class/power_supply/BAT0/charge_control_end_threshold", "65\n")
            .write(&format!("{CURVE}/name"), "asus_custom_fan_curve\n")
            .write(&format!("{CURVE}/pwm1_enable"), "1\n");
        for i in 1..=8 {
            r.write(&format!("{CURVE}/pwm1_auto_point{i}_temp"), &format!("{}\n", 20 + i * 10))
                .write(&format!("{CURVE}/pwm1_auto_point{i}_pwm"), &format!("{}\n", [0, 1, 2, 127, 128, 129, 254, 255][i - 1]));
        }
        let a = AppState::new();
        let tgp = a.sliders.iter().find(|s| s.attr == "nv_tgp").unwrap();
        assert_eq!((tgp.value, tgp.min, tgp.max), (100, 60, 125));
        let pl1 = &a.sliders[0];
        assert_eq!((pl1.value, pl1.min, pl1.max), (50, 30, 120));
        assert!(a.panel_overdrive && !a.boot_sound && a.gpu_mux_hybrid);
        assert_eq!(a.charge_limit, 65);
        let pct: Vec<u8> = a.fan_points.iter().map(|p| p.1).collect();
        assert_eq!(pct, [0, 0, 1, 50, 50, 51, 100, 100]);
        assert_eq!(a.fan_points[7].0, 100);
    }

    #[test]
    fn new_defaults_without_hardware() {
        let _r = FakeRoot::new();
        let a = AppState::new();
        assert!(!a.panel_overdrive && !a.boot_sound && !a.gpu_mux_hybrid && !a.pending_reboot && !a.daemon_online);
        assert_eq!(a.charge_limit, 80);
        assert_eq!(a.active_profile, "balanced");
        assert_eq!(a.fan_points[3], (65, 40));
    }

    #[test]
    fn refresh_telemetry_maps_fans_by_label() {
        let r = FakeRoot::new();
        let mut a = AppState::new();
        r.write("/sys/firmware/acpi/platform_profile", "quiet\n")
            .write("/sys/class/power_supply/BAT0/capacity", "33\n")
            .write("/sys/class/power_supply/ADP0/online", "1\n")
            .write("/sys/class/hwmon/hwmon0/name", "k10temp\n")
            .write("/sys/class/hwmon/hwmon0/temp1_input", "50000\n")
            .write("/sys/class/hwmon/hwmon1/name", "asus\n")
            .write("/sys/class/hwmon/hwmon1/fan1_input", "1\n")
            .write("/sys/class/hwmon/hwmon1/fan1_label", "mid_fan\n")
            .write("/sys/class/hwmon/hwmon1/fan2_input", "2\n")
            .write("/sys/class/hwmon/hwmon1/fan2_label", "gpu_fan\n")
            .write("/sys/class/hwmon/hwmon1/fan3_input", "3\n")
            .write("/sys/class/hwmon/hwmon1/fan3_label", "cpu_fan\n")
            .write(&format!("{ARM}/pending_reboot"), "1\n")
            .write("/run/rogd.sock", "");
        a.fan_rpms = [Some(9), Some(9), Some(9)];
        a.refresh_telemetry();
        assert_eq!(a.active_profile, "quiet");
        assert_eq!((a.bat_capacity, a.bat_ac, a.cpu_temp), (Some(33), Some(true), Some(50.0)));
        assert_eq!(a.fan_rpms, [Some(3), Some(2), Some(1)]);
        assert!(a.pending_reboot && a.daemon_online);
        r.write("/sys/class/hwmon/hwmon1/fan1_label", "other\n");
        a.refresh_telemetry();
        assert_eq!(a.fan_rpms, [Some(3), Some(2), None]);
    }

    #[test]
    fn send_daemon_cmd_reports_missing_daemon() {
        // The protocol itself is tested in `protocol::client`; here only the message the TUI shows.
        let _r = FakeRoot::new();
        assert!(send_daemon_cmd(&Command::Status).unwrap_err().starts_with("Daemon unavailable"));
    }

    #[test]
    fn presets_file_edge_cases() {
        let r = FakeRoot::new();
        let p = r.path("/cfg/sub/presets.json");
        assert_eq!(load_presets(&p), [None, None, None]);
        r.write("/cfg/sub/presets.json", "no json");
        assert_eq!(load_presets(&p), [None, None, None]);
        r.write("/cfg/sub/presets.json", r##"[null, {"kind":"aura","color":"#010203","mode":"static","speed":"med","zone":"all","leds":[]}]"##);
        let l = load_presets(&p);
        assert!(l[0].is_none() && l[2].is_none());
        assert_eq!(l[1].as_ref().unwrap().color, "#010203");
        let p2 = r.path("/new/dir/presets.json");
        save_presets(&l, &p2).unwrap();
        assert_eq!(load_presets(&p2), l);
        assert!(save_presets(&l, &r.path("/cfg/sub/presets.json/x")).is_err());
    }

    #[test]
    fn load_preset_ignores_bad_fields_and_clamps_led_index() {
        let _r = FakeRoot::new();
        let mut a = AppState::new();
        a.cmd_runner = |c| Ok(c.to_string());
        a.global_rgb = [1, 2, 3];
        a.led_rgb[0] = [4, 5, 6];
        a.mode_idx = 2;
        a.presets[0] = Some(RgbPreset {
            kind: "aura".into(),
            color: "nope".into(),
            mode: "?".into(),
            speed: "?".into(),
            zone: "?".into(),
            leds: vec!["#ffffff".into(); 7],
        });
        a.load_preset(5);
        assert_eq!((a.global_rgb, a.led_rgb[0], a.mode_idx), ([1, 2, 3], [4, 5, 6], 2));
        a.presets[0].as_mut().unwrap().leds = vec!["bad".into(), "#0a0b0c".into(), "#0a0b0c".into(), "#0a0b0c".into(),
            "#0a0b0c".into(), "#0a0b0c".into(), "#0a0b0c".into(), "#0a0b0c".into()];
        a.load_preset(0);
        assert_eq!((a.led_rgb[0], a.led_rgb[7]), ([4, 5, 6], [10, 11, 12]));
        a.aura_target = AuraTarget::Led(42);
        assert_eq!(a.current_rgb(), a.led_rgb[7]);
        *a.current_rgb_mut() = [7, 7, 7];
        assert_eq!(a.led_rgb[7], [7, 7, 7]);
        a.presets_path = std::path::PathBuf::from("/proc/not/writable.json");
        a.save_preset(9);
        assert!(a.status_is_err && a.status_msg.starts_with("✗ Error saving preset"));
        assert!(a.presets[2].is_some());
    }

    #[test]
    fn parses_rules_reply_and_polls_only_with_daemon() {
        assert_eq!(parse_active_rule("active: juego\nrule juego: ..."), Some("juego".into()));
        assert_eq!(parse_active_rule("active: none\n"), None);
        assert_eq!(parse_active_rule("garbage"), None);

        fn ok(_: &Command) -> Result<String, String> {
            Ok("active: low battery\nx".into())
        }
        fn err(_: &Command) -> Result<String, String> {
            Err("no daemon".into())
        }
        let _r = FakeRoot::new();
        let mut a = AppState::new();
        a.rules_runner = ok;
        a.daemon_online = false;
        a.refresh_rule();
        assert_eq!(a.active_rule, None, "not queried without a daemon");
        a.daemon_online = true;
        a.refresh_rule();
        assert_eq!(a.active_rule.as_deref(), Some("low battery"));
        a.rules_runner = err;
        a.refresh_rule();
        assert_eq!(a.active_rule, None);
    }

    #[test]
    fn telemetry_feeds_monitor_history_from_sysfs() {
        let r = FakeRoot::new();
        r.write("/sys/class/hwmon/hwmon1/name", "k10temp\n")
            .write("/sys/class/hwmon/hwmon1/temp1_input", "71000\n")
            .write("/sys/class/hwmon/hwmon2/name", "amdgpu\n")
            .write("/sys/class/hwmon/hwmon2/temp1_input", "55000\n")
            .write("/sys/class/power_supply/BAT0/status", "Discharging\n")
            .write("/sys/class/power_supply/BAT0/power_now", "20000000\n")
            .write("/sys/class/power_supply/BAT0/energy_now", "40000000\n");
        let mut a = AppState::new();
        a.sample_monitor();
        assert_eq!((a.monitor.cpu.tail(5), a.monitor.gpu.tail(5), a.monitor.power.tail(5)), (&[71][..], &[55][..], &[200][..]));
        assert_eq!(a.bat_power.as_ref().and_then(|p| p.minutes_left), Some(120));
    }
}
