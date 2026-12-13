//! Capacidades del equipo: qué expone realmente este portátil ROG/TUF.
//! Se detectan del kernel en cada consulta (barato: solo `read_dir`/`exists`), nunca se asumen por modelo.

use crate::hid::raw::{discover_asus_hid, AsusHidRole};
use crate::input::evdev::discover_asus_inputs;
use crate::sysfs::{armoury, battery, fans, profile, BoardInfo};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capabilities {
    pub board: String,
    pub profiles: Vec<String>,
    pub charge_limit: bool,
    /// Atributos de `asus-armoury` disponibles (PPT, TGP, MUX…).
    pub armoury: Vec<String>,
    /// Ventiladores con curva personalizada (`cpu`, `gpu`, `mid`).
    pub fan_curves: Vec<String>,
    pub cpu_temp: bool,
    /// Interfaz HID con informes Aura `0x5d`.
    pub aura: bool,
    /// Interfaz HID LampArray (LEDs individuales).
    pub lamparray: bool,
    /// Nodos evdev del N-KEY (teclas M4/M5/Copilot).
    pub hotkeys: bool,
}

impl Capabilities {
    pub fn detect() -> Self {
        let hid = discover_asus_hid();
        let has_role = |r| hid.iter().any(|d| d.role == r);
        Self {
            board: BoardInfo::read().board_name,
            profiles: profile::read_choices(),
            charge_limit: battery::charge_limit_path().is_some(),
            armoury: armoury::read_all().into_iter().map(|a| a.name).collect(),
            fan_curves: fans::curve_channels().into_iter().map(|c| c.label().to_string()).collect(),
            cpu_temp: fans::read_cpu_temp_c().is_some(),
            aura: has_role(AsusHidRole::AuraNKey),
            lamparray: has_role(AsusHidRole::LampArray),
            hotkeys: discover_asus_inputs().iter().any(|d| d.vendor == "0b05"),
        }
    }

    /// Texto `clave=valor` por línea; las listas van separadas por comas. Lo consumen `rogctl caps` y la TUI.
    pub fn to_text(&self) -> String {
        let yn = |b: bool| if b { "yes" } else { "no" };
        format!(
            "board={}\nprofiles={}\ncharge_limit={}\narmoury={}\nfan_curves={}\ncpu_temp={}\naura={}\nlamparray={}\nhotkeys={}\n",
            self.board,
            self.profiles.join(","),
            yn(self.charge_limit),
            self.armoury.join(","),
            self.fan_curves.join(","),
            yn(self.cpu_temp),
            yn(self.aura),
            yn(self.lamparray),
            yn(self.hotkeys),
        )
    }

    /// Inverso de `to_text`; claves desconocidas se ignoran para que un daemon más nuevo no rompa clientes viejos.
    pub fn from_text(text: &str) -> Self {
        let mut c = Self {
            board: String::new(),
            profiles: vec![],
            charge_limit: false,
            armoury: vec![],
            fan_curves: vec![],
            cpu_temp: false,
            aura: false,
            lamparray: false,
            hotkeys: false,
        };
        let list = |v: &str| v.split(',').filter(|s| !s.is_empty()).map(String::from).collect();
        for (k, v) in text.lines().filter_map(|l| l.split_once('=')) {
            match k {
                "board" => c.board = v.to_string(),
                "profiles" => c.profiles = list(v),
                "charge_limit" => c.charge_limit = v == "yes",
                "armoury" => c.armoury = list(v),
                "fan_curves" => c.fan_curves = list(v),
                "cpu_temp" => c.cpu_temp = v == "yes",
                "aura" => c.aura = v == "yes",
                "lamparray" => c.lamparray = v == "yes",
                "hotkeys" => c.hotkeys = v == "yes",
                _ => {}
            }
        }
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid::raw::tests::{hid, AURA_DESC};
    use crate::protocol::tests::laptop;
    use crate::sysfs::fake::FakeRoot;

    #[test]
    fn bare_machine_has_nothing() {
        let _r = FakeRoot::new();
        let c = Capabilities::detect();
        assert_eq!(c, Capabilities::from_text("board=unknown"));
        assert_eq!(Capabilities::from_text(&c.to_text()), c);
    }

    #[test]
    fn g614pr_fixture_detects_its_features() {
        let r = laptop();
        hid(&r, "0003:0B05:19B6.0001", AURA_DESC, Some("hidraw3"));
        let c = Capabilities::detect();
        assert_eq!(c.board, "G614PR");
        assert_eq!(c.profiles, ["quiet", "balanced", "performance"]);
        assert!(c.charge_limit && c.aura && !c.lamparray && !c.hotkeys && !c.cpu_temp);
        assert_eq!(c.armoury, ["boot_sound", "gpu_mux_mode", "ppt_pl1_spl"]);
        assert_eq!(c.fan_curves, ["cpu", "gpu", "mid"]);
        let text = c.to_text();
        assert!(text.contains("fan_curves=cpu,gpu,mid\n") && text.contains("aura=yes\n"));
        assert_eq!(Capabilities::from_text(&text), c);
        assert_eq!(Capabilities::from_text(&format!("{text}futuro=1\nsin_igual\n")), c);
    }

    #[test]
    fn missing_hardware_reports_unsupported() {
        let _r = FakeRoot::new();
        let err = crate::protocol::tests::run("fan set cpu 30:0,45:0,55:10,65:25,75:45,82:65,88:85,93:100").unwrap_err();
        assert!(err.starts_with("no soportado en este equipo"), "{err}");
        assert!(crate::protocol::tests::run("caps").unwrap().contains("aura=no\n"));
    }
}
