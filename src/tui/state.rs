use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::protocol::DEFAULT_SOCKET;
use crate::sysfs::{armoury, battery, fans, profile, BoardInfo};

pub const AURA_MODES: &[&str] = &["static", "breathe", "cycle", "wave", "pulse"];
pub const AURA_SPEEDS: &[&str] = &["low", "med", "high"];
pub const AURA_ZONES: &[&str] = &["all", "key1", "key2", "key3", "key4", "lightbar"];

/// Nombres físicos verificados en el ASUS ROG Strix G16 (G614PR).
pub const LED_NAMES: [&str; 8] = [
    "L0 · Teclado Ext. Izq",
    "L1 · Teclado Med. Izq",
    "L2 · Teclado Med. Der",
    "L3 · Teclado Ext. Der",
    "L4 · Lightbar Der. 2",
    "L5 · Lightbar Izq. Ext",
    "L6 · Lightbar Der. 1",
    "L7 · Lightbar Izq",
];

pub const LED_SHORT: [&str; 8] = [
    "K-Izq", "K-MI ", "K-MD ", "K-Der",
    "B-Dr2", "B-IzE", "B-Dr1", "B-Izq",
];

/// Orden visual izquierda → derecha en el chasis:
/// Fila 0 = Teclado (0, 1, 2, 3), Fila 1 = Lightbar (5, 7, 6, 4).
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
}

impl ActiveTab {
    pub fn next(self) -> Self {
        match self {
            Self::Aura => Self::Power,
            Self::Power => Self::Fans,
            Self::Fans => Self::Aura,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Aura => Self::Fans,
            Self::Power => Self::Aura,
            Self::Fans => Self::Power,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuraTarget {
    Global,
    Led(usize), // 0..8
}

/// Formato 100% compatible con `~/.config/rog-g614/rgb_presets.json`.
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
    // Identidad y telemetría
    pub board: BoardInfo,
    pub daemon_online: bool,
    pub active_profile: String,
    pub bat_capacity: Option<u8>,
    pub bat_ac: Option<bool>,
    pub cpu_temp: Option<f32>,
    pub fan_rpms: [Option<u32>; 3], // CPU, GPU, MID

    // Navegación
    pub tab: ActiveTab,
    pub status_msg: String,
    pub status_is_err: bool,
    pub should_quit: bool,

    // --- Tab 1: Aura RGB & 8 LEDs ---
    // Filas seleccionables (0..=9):
    // 0: Brillo teclado (0..3)
    // 1: Target (Global Aura vs LED 0..7)
    // 2: Rojo (R)
    // 3: Verde (G)
    // 4: Azul (B)
    // 5: Modo Aura
    // 6: Velocidad Aura
    // 7: Zona Aura
    // 8: Presets rápidos de color
    // 9: Slots guardados (Preset 1 / 2 / 3)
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

    // Throttle de envío RGB en vivo (~65 ms)
    pub pending_rgb_cmd: Option<String>,
    pub last_rgb_sent: Instant,

    // --- Tab 2: Potencia, Batería y GPU MUX ---
    // Filas: 0 = Límite batería, 1..=5 = sliders armoury, 6 = Panel Overdrive, 7 = Boot Sound, 8 = GPU MUX
    pub power_row: usize,
    pub charge_limit: u8,
    pub sliders: Vec<PowerSlider>,
    pub panel_overdrive: bool,
    pub boot_sound: bool,
    pub gpu_mux_hybrid: bool,
    pub pending_reboot: bool,

    // --- Tab 3: Curvas de Ventilador ---
    pub fan_channel_idx: usize, // 0=cpu, 1=gpu, 2=mid
    pub fan_point_idx: usize,   // 0..8
    pub fan_points: [(u8, u8); 8], // (temp_c, pct 0..100)
}

impl AppState {
    pub fn new() -> Self {
        let board = BoardInfo::read();
        let presets = load_presets(&default_presets_path());

        let mut sliders = vec![
            PowerSlider { attr: "ppt_pl1_spl", label: "CPU PL1 (SPL)", unit: "W", value: 120, min: 30, max: 120, step: 5 },
            PowerSlider { attr: "ppt_pl2_sppt", label: "CPU PL2 (SPPT)", unit: "W", value: 140, min: 65, max: 145, step: 5 },
            PowerSlider { attr: "nv_tgp", label: "GPU TGP", unit: "W", value: 115, min: 65, max: 115, step: 5 },
            PowerSlider { attr: "nv_dynamic_boost", label: "Dynamic Boost", unit: "W", value: 25, min: 5, max: 25, step: 1 },
            PowerSlider { attr: "nv_temp_target", label: "GPU Temp Target", unit: "°C", value: 87, min: 75, max: 87, step: 1 },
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

        let mut app = Self {
            board,
            daemon_online: false,
            active_profile: "balanced".into(),
            bat_capacity: bat.capacity,
            bat_ac: bat.ac_online,
            cpu_temp: None,
            fan_rpms: [None, None, None],
            tab: ActiveTab::Aura,
            status_msg: "Listo. Usa Tab para cambiar pestaña, 1/2/3 para perfil, q para salir.".into(),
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
        };
        app.refresh_telemetry();
        app
    }

    pub fn refresh_telemetry(&mut self) {
        self.daemon_online = Path::new(DEFAULT_SOCKET).exists();
        if let Ok(p) = profile::read_profile() {
            self.active_profile = p.as_str().to_string();
        }
        let bat = battery::read_status();
        self.bat_capacity = bat.capacity;
        self.bat_ac = bat.ac_online;
        self.cpu_temp = fans::read_cpu_temp_c();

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

    pub fn aura_cmd(&self) -> String {
        let [r, g, b] = self.global_rgb;
        format!(
            "aura color {:02x}{:02x}{:02x} {} {} {}",
            r, g, b, AURA_MODES[self.mode_idx], AURA_SPEEDS[self.speed_idx], AURA_ZONES[self.zone_idx]
        )
    }

    pub fn leds_cmd(&self) -> String {
        let parts: Vec<String> = self
            .led_rgb
            .iter()
            .enumerate()
            .map(|(i, [r, g, b])| format!("{i}:{r:02x}{g:02x}{b:02x}"))
            .collect();
        format!("aura leds {}", parts.join(","))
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

    /// Envía el comando RGB pendiente si han pasado >= 65 ms desde el último envío.
    pub fn flush_live_rgb_if_due(&mut self) {
        if self.last_rgb_sent.elapsed() < Duration::from_millis(65) {
            return;
        }
        if let Some(cmd) = self.pending_rgb_cmd.take() {
            self.last_rgb_sent = Instant::now();
            self.run_cmd(&cmd);
        }
    }

    pub fn run_cmd(&mut self, cmd: &str) {
        match send_daemon_cmd(cmd) {
            Ok(msg) => {
                let first = msg.lines().next().unwrap_or(cmd);
                self.status_msg = format!("✓ {first}");
                self.status_is_err = false;
            }
            Err(err) => {
                self.status_msg = format!("✗ {err}");
                self.status_is_err = true;
            }
        }
    }

    pub fn set_profile(&mut self, name: &str) {
        self.run_cmd(&format!("profile set {name}"));
        self.refresh_telemetry();
    }

    pub fn save_preset(&mut self, slot: usize) {
        let slot = slot.min(2);
        let [r, g, b] = self.global_rgb;
        let preset = RgbPreset {
            kind: self.last_rgb_kind.clone(),
            color: format!("#{r:02x}{g:02x}{b:02x}"),
            mode: AURA_MODES[self.mode_idx].to_string(),
            speed: AURA_SPEEDS[self.speed_idx].to_string(),
            zone: AURA_ZONES[self.zone_idx].to_string(),
            leds: self
                .led_rgb
                .iter()
                .map(|[lr, lg, lb]| format!("#{lr:02x}{lg:02x}{lb:02x}"))
                .collect(),
        };
        self.presets[slot] = Some(preset);
        match save_presets(&self.presets, &default_presets_path()) {
            Ok(()) => {
                self.status_msg = format!("✓ Preset {} guardado ({}).", slot + 1, self.last_rgb_kind);
                self.status_is_err = false;
            }
            Err(e) => {
                self.status_msg = format!("✗ Error guardando preset: {e}");
                self.status_is_err = true;
            }
        }
    }

    pub fn load_preset(&mut self, slot: usize) {
        let slot = slot.min(2);
        let Some(preset) = self.presets[slot].clone() else {
            self.status_msg = format!("Preset {} vacío — pulsa 's' para guardar el RGB actual.", slot + 1);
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
        if let Some(idx) = AURA_MODES.iter().position(|&m| m == preset.mode) {
            self.mode_idx = idx;
        }
        if let Some(idx) = AURA_SPEEDS.iter().position(|&s| s == preset.speed) {
            self.speed_idx = idx;
        }
        if let Some(idx) = AURA_ZONES.iter().position(|&z| z == preset.zone) {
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
                self.run_cmd(&format!("aura lamparray {r:02x}{g:02x}{b:02x} 255"));
            }
            _ => {
                let cmd = self.aura_cmd();
                self.run_cmd(&cmd);
            }
        }
    }

    pub fn fan_channel(&self) -> fans::FanChannel {
        match self.fan_channel_idx {
            0 => fans::FanChannel::Cpu,
            1 => fans::FanChannel::Gpu,
            _ => fans::FanChannel::Mid,
        }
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
        let cmd = format!("fan set {} {}", self.fan_channel().label(), self.fan_curve_spec());
        self.run_cmd(&cmd);
    }

    pub fn apply_all_power(&mut self) {
        let cmds: Vec<String> = self
            .sliders
            .iter()
            .map(|s| format!("power set {} {}", s.attr, s.value))
            .collect();
        let mut errs = Vec::new();
        for c in cmds {
            if let Err(e) = send_daemon_cmd(&c) {
                errs.push(e);
            }
        }
        if errs.is_empty() {
            self.status_msg = "✓ Límites CPU/GPU aplicados.".into();
            self.status_is_err = false;
        } else {
            self.status_msg = format!("✗ {}", errs[0]);
            self.status_is_err = true;
        }
    }
}

pub fn send_daemon_cmd(cmd: &str) -> Result<String, String> {
    let mut stream = UnixStream::connect(DEFAULT_SOCKET)
        .map_err(|e| format!("Daemon no disponible ({e})"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    stream
        .write_all(format!("{}\n", cmd.trim()).as_bytes())
        .map_err(|e| e.to_string())?;
    let mut resp = String::new();
    stream.read_to_string(&mut resp).map_err(|e| e.to_string())?;
    let resp = resp.trim();
    if let Some(body) = resp.strip_prefix("OK") {
        Ok(body.trim().to_string())
    } else if let Some(body) = resp.strip_prefix("ERR") {
        Err(body.trim().to_string())
    } else {
        Ok(resp.to_string())
    }
}

pub fn default_presets_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".config/rog-g614/rgb_presets.json")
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
    let s = hex.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some([r, g, b])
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
        let pct = ((pt.pwm as u16 * 100 + 127) / 255) as u8;
        out[i] = (pt.temp_c, pct);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_rgb_presets_json() {
        let tmp = std::env::temp_dir().join("rog_g614_tui_presets_test.json");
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
}
