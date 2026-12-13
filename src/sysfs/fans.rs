use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{read_trimmed, sys_path, write_value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FanChannel {
    Cpu = 1,
    Gpu = 2,
    Mid = 3,
}

impl FanChannel {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "cpu" | "1" => Some(Self::Cpu),
            "gpu" | "2" => Some(Self::Gpu),
            "mid" | "3" => Some(Self::Mid),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Gpu => "gpu",
            Self::Mid => "mid",
        }
    }
}

#[derive(Debug, Clone)]
pub struct FanReading {
    pub label: String,
    pub rpm: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurvePoint {
    pub temp_c: u8,
    pub pwm: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FanCurve {
    pub channel: FanChannel,
    pub enabled: bool,
    pub points: [CurvePoint; 8],
}

/// Busca un dispositivo hwmon por su archivo `name`.
pub fn find_hwmon(target_name: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(sys_path("/sys/class/hwmon")).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if let Ok(name) = read_trimmed(p.join("name")) {
            if name == target_name {
                return Some(p);
            }
        }
    }
    None
}

/// Lee RPM actuales de los ventiladores en `hwmon` (`asus`).
pub fn read_fan_rpms() -> Vec<FanReading> {
    let Some(hwmon) = find_hwmon("asus") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for idx in 1..=8 {
        let input_path = hwmon.join(format!("fan{idx}_input"));
        if let Ok(rpm_s) = read_trimmed(&input_path) {
            if let Ok(rpm) = rpm_s.parse::<u32>() {
                let label = read_trimmed(hwmon.join(format!("fan{idx}_label")))
                    .unwrap_or_else(|_| format!("fan{idx}"));
                out.push(FanReading { label, rpm });
            }
        }
    }
    out
}

/// Lee la temperatura de CPU: `k10temp` (Tctl, AMD) o `coretemp` (Package, Intel).
pub fn read_cpu_temp_c() -> Option<f32> {
    let hwmon = find_hwmon("k10temp").or_else(|| find_hwmon("coretemp"))?;
    let raw = read_trimmed(hwmon.join("temp1_input")).ok()?;
    raw.parse::<f32>().ok().map(|m| m / 1000.0)
}

/// Temperatura de la GPU AMD (`amdgpu`): en Ryzen con NVIDIA es la iGPU, no la dGPU (NVIDIA propietario no expone hwmon).
pub fn read_gpu_temp_c() -> Option<f32> {
    let raw = read_trimmed(find_hwmon("amdgpu")?.join("temp1_input")).ok()?;
    raw.parse::<f32>().ok().map(|m| m / 1000.0)
}

/// Parsea una cadena de curva de 8 puntos con formato `temp:pct,temp:pct,...` (pct 0..=100).
pub fn parse_curve_spec(channel: FanChannel, spec: &str) -> Result<FanCurve, String> {
    let parts: Vec<&str> = spec.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    if parts.len() != 8 {
        return Err(format!(
            "La curva debe tener exactamente 8 puntos 'temp:pct' (recibidos: {})",
            parts.len()
        ));
    }
    let mut points = Vec::with_capacity(8);
    let mut prev_temp: u8 = 0;
    for (i, part) in parts.iter().enumerate() {
        let (t_s, p_s) = part
            .split_once(':')
            .ok_or_else(|| format!("Punto #{}: formato inválido '{}', esperado temp:pct", i + 1, part))?;
        let temp_c: u8 = t_s
            .trim()
            .parse()
            .map_err(|_| format!("Punto #{}: temperatura inválida '{}'", i + 1, t_s))?;
        let pct: u8 = p_s
            .trim()
            .trim_end_matches('%')
            .parse()
            .map_err(|_| format!("Punto #{}: porcentaje inválido '{}'", i + 1, p_s))?;
        if temp_c < 20 || temp_c > 110 {
            return Err(format!("Punto #{}: temperatura {}°C fuera de rango (20..=110)", i + 1, temp_c));
        }
        if i > 0 && temp_c < prev_temp {
            return Err(format!(
                "Punto #{}: las temperaturas deben ser crecientes ({} < {})",
                i + 1,
                temp_c,
                prev_temp
            ));
        }
        if pct > 100 {
            return Err(format!("Punto #{}: porcentaje {}% > 100%", i + 1, pct));
        }
        prev_temp = temp_c;
        let pwm = ((pct as u16 * 255 + 50) / 100) as u8;
        points.push(CurvePoint { temp_c, pwm });
    }
    Ok(FanCurve {
        channel,
        enabled: true,
        // Infalible: `parts.len() == 8` está comprobado arriba y cada vuelta añade un punto o retorna.
        points: points.try_into().expect("8 points"),
    })
}

/// Inverso exacto del `pct -> pwm` de `parse_curve_spec` para pct 0..=100.
pub fn pwm_to_pct(pwm: u8) -> u8 {
    ((pwm as u16 * 100 + 127) / 255) as u8
}

pub fn read_fan_curve(channel: FanChannel) -> io::Result<FanCurve> {
    read_fan_curve_from(&curve_hwmon()?, channel)
}

pub fn read_fan_curve_from(hwmon: &Path, channel: FanChannel) -> io::Result<FanCurve> {
    let ch = channel as u8;
    let enabled = read_trimmed(hwmon.join(format!("pwm{ch}_enable")))? == "1";
    let mut points = Vec::with_capacity(8);
    for idx in 1..=8 {
        let temp_c = read_trimmed(hwmon.join(format!("pwm{ch}_auto_point{idx}_temp")))?
            .parse::<u8>()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let pwm = read_trimmed(hwmon.join(format!("pwm{ch}_auto_point{idx}_pwm")))?
            .parse::<u8>()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        points.push(CurvePoint { temp_c, pwm });
    }
    Ok(FanCurve {
        channel,
        enabled,
        // Infalible: el bucle `1..=8` añade exactamente 8 puntos o sale antes con `?`.
        points: points.try_into().expect("8 points"),
    })
}

pub fn write_fan_curve(curve: &FanCurve) -> io::Result<()> {
    let hwmon = curve_hwmon()?;
    let ch = curve.channel as u8;
    for (idx, pt) in curve.points.iter().enumerate() {
        let n = idx + 1;
        write_value(
            hwmon.join(format!("pwm{ch}_auto_point{n}_temp")),
            &pt.temp_c.to_string(),
        )?;
        write_value(
            hwmon.join(format!("pwm{ch}_auto_point{n}_pwm")),
            &pt.pwm.to_string(),
        )?;
    }
    // Activar al final para que el EC aplique la curva completa en un paso.
    write_value(
        hwmon.join(format!("pwm{ch}_enable")),
        if curve.enabled { "1" } else { "2" },
    )
}

fn curve_hwmon() -> io::Result<PathBuf> {
    find_hwmon("asus_custom_fan_curve").ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "hwmon asus_custom_fan_curve no encontrado")
    })
}

/// Ventiladores con curva personalizada en este equipo (los TUF suelen tener 2, el G614PR 3).
pub fn curve_channels() -> Vec<FanChannel> {
    let Ok(hwmon) = curve_hwmon() else {
        return Vec::new();
    };
    [FanChannel::Cpu, FanChannel::Gpu, FanChannel::Mid]
        .into_iter()
        .filter(|&c| hwmon.join(format!("pwm{}_enable", c as u8)).exists())
        .collect()
}

fn set_all_enable(value: &str) -> io::Result<()> {
    let hwmon = curve_hwmon()?;
    for ch in curve_channels() {
        write_value(hwmon.join(format!("pwm{}_enable", ch as u8)), value)?;
    }
    Ok(())
}

/// Activa las curvas personalizadas almacenadas en el EC para cada ventilador (`enable = 1`).
/// `asus-wmi` resetea `pwmN_enable` a `2` cada vez que cambia `platform_profile`.
pub fn enable_custom_curves() -> io::Result<()> {
    set_all_enable("1")
}

/// Devuelve los ventiladores al control automático de fábrica del EC (`enable = 2`).
pub fn reset_fans_auto() -> io::Result<()> {
    set_all_enable("2")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_8_point_curve() {
        let spec = "30:0,45:0,55:10,65:25,75:45,82:65,88:85,93:100";
        let c = parse_curve_spec(FanChannel::Cpu, spec).unwrap();
        assert_eq!(c.points[0], CurvePoint { temp_c: 30, pwm: 0 });
        assert_eq!(c.points[7], CurvePoint { temp_c: 93, pwm: 255 });
    }

    #[test]
    fn rejects_non_monotonic_curve() {
        let spec = "30:0,50:10,45:20,65:30,75:40,82:60,88:80,93:100";
        assert!(parse_curve_spec(FanChannel::Cpu, spec).is_err());
    }
}

#[cfg(test)]
mod fs_tests {
    use super::*;
    use crate::sysfs::fake::FakeRoot;

    const CURVE: &str = "/sys/class/hwmon/hwmon5";

    fn curve_hwmon(r: &FakeRoot) {
        r.write(&format!("{CURVE}/name"), "asus_custom_fan_curve\n");
        for ch in 1..=3 {
            r.write(&format!("{CURVE}/pwm{ch}_enable"), "2\n");
            for i in 1..=8 {
                r.write(&format!("{CURVE}/pwm{ch}_auto_point{i}_temp"), &format!("{}\n", 30 + i * 8));
                r.write(&format!("{CURVE}/pwm{ch}_auto_point{i}_pwm"), &format!("{}\n", i * 30));
            }
        }
    }

    #[test]
    fn channels_parse_and_label() {
        for (s, c, l) in [("CPU", FanChannel::Cpu, "cpu"), ("2", FanChannel::Gpu, "gpu"), ("mid", FanChannel::Mid, "mid")] {
            assert_eq!(FanChannel::from_str(s), Some(c));
            assert_eq!(c.label(), l);
        }
        assert_eq!(FanChannel::from_str("1"), Some(FanChannel::Cpu));
        assert_eq!(FanChannel::from_str("gpu"), Some(FanChannel::Gpu));
        assert_eq!(FanChannel::from_str("3"), Some(FanChannel::Mid));
        assert_eq!(FanChannel::from_str("4"), None);
        assert_eq!(FanChannel::Mid as u8, 3);
    }

    #[test]
    fn rpms_labels_and_cpu_temp() {
        let r = FakeRoot::new();
        assert!(read_fan_rpms().is_empty());
        assert_eq!(read_cpu_temp_c(), None);
        r.write("/sys/class/hwmon/hwmon0/name", "k10temp\n")
            .write("/sys/class/hwmon/hwmon0/temp1_input", "45500\n")
            .write("/sys/class/hwmon/hwmon1/name", "asus\n")
            .write("/sys/class/hwmon/hwmon1/fan1_input", "2100\n")
            .write("/sys/class/hwmon/hwmon1/fan1_label", "cpu_fan\n")
            .write("/sys/class/hwmon/hwmon1/fan2_input", "x\n")
            .write("/sys/class/hwmon/hwmon1/fan3_input", "1800\n");
        let f = read_fan_rpms();
        assert_eq!(f.len(), 2);
        assert_eq!((f[0].label.as_str(), f[0].rpm), ("cpu_fan", 2100));
        assert_eq!((f[1].label.as_str(), f[1].rpm), ("fan3", 1800));
        assert_eq!(read_cpu_temp_c(), Some(45.5));
        assert_eq!(find_hwmon("asus"), Some(r.path("/sys/class/hwmon/hwmon1")));
        assert_eq!(find_hwmon("nvme"), None);
    }

    #[test]
    fn curve_spec_boundaries_and_rounding() {
        let ok = |s: &str| parse_curve_spec(FanChannel::Gpu, s);
        let c = ok("20:0, 20:1,30:50,40:50%,50:99,60:100,70:100,110:100").unwrap();
        assert_eq!(c.channel, FanChannel::Gpu);
        assert!(c.enabled);
        let pwm: Vec<u8> = c.points.iter().map(|p| p.pwm).collect();
        assert_eq!(pwm, [0, 3, 128, 128, 252, 255, 255, 255]);
        assert_eq!(c.points[7].temp_c, 110);
        assert!(ok("30:0,40:0").unwrap_err().contains("recibidos: 2"));
        assert!(ok("30:0,40:0,50:0,60:0,70:0,80:0,90:0,100:0,105:0").unwrap_err().contains("recibidos: 9"));
        assert!(ok("19:0,40:0,50:0,60:0,70:0,80:0,90:0,100:0").unwrap_err().contains("Punto #1"));
        assert!(ok("20:0,40:0,50:0,60:0,70:0,80:0,90:0,111:0").unwrap_err().contains("Punto #8"));
        assert!(ok("20:0,40:0,50:101,60:0,70:0,80:0,90:0,100:0").unwrap_err().contains("101%"));
        assert!(ok("20:0,40-0,50:0,60:0,70:0,80:0,90:0,100:0").unwrap_err().contains("Punto #2"));
        assert!(ok("20:0,40:0,x:0,60:0,70:0,80:0,90:0,100:0").unwrap_err().contains("temperatura inválida"));
        assert!(ok("20:0,40:0,50:y,60:0,70:0,80:0,90:0,100:0").unwrap_err().contains("porcentaje inválido"));
        assert!(ok("20:0,40:0,39:0,60:0,70:0,80:0,90:0,100:0").unwrap_err().contains("(39 < 40)"));
    }

    #[test]
    fn read_and_write_curves_through_hwmon() {
        let r = FakeRoot::new();
        assert_eq!(read_fan_curve(FanChannel::Cpu).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(enable_custom_curves().unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(reset_fans_auto().unwrap_err().kind(), io::ErrorKind::NotFound);
        curve_hwmon(&r);
        let c = read_fan_curve(FanChannel::Gpu).unwrap();
        assert!(!c.enabled);
        assert_eq!(c.points[0], CurvePoint { temp_c: 38, pwm: 30 });
        assert_eq!(c.points[7], CurvePoint { temp_c: 94, pwm: 240 });

        let mut w = parse_curve_spec(FanChannel::Mid, "30:0,45:0,55:10,65:25,75:45,82:65,88:85,93:100").unwrap();
        write_fan_curve(&w).unwrap();
        assert_eq!(read_fan_curve(FanChannel::Mid).unwrap(), w);
        assert_eq!(r.read(&format!("{CURVE}/pwm3_auto_point8_pwm")), "255\n");
        assert_eq!(r.read(&format!("{CURVE}/pwm1_enable")), "2\n");
        w.enabled = false;
        write_fan_curve(&w).unwrap();
        assert_eq!(r.read(&format!("{CURVE}/pwm3_enable")), "2\n");

        enable_custom_curves().unwrap();
        for ch in 1..=3 {
            assert_eq!(r.read(&format!("{CURVE}/pwm{ch}_enable")), "1\n");
        }
        reset_fans_auto().unwrap();
        for ch in 1..=3 {
            assert_eq!(r.read(&format!("{CURVE}/pwm{ch}_enable")), "2\n");
        }
        assert_eq!(curve_channels(), [FanChannel::Cpu, FanChannel::Gpu, FanChannel::Mid]);
        r.write(&format!("{CURVE}/pwm1_auto_point3_pwm"), "300\n");
        assert_eq!(read_fan_curve(FanChannel::Cpu).unwrap_err().kind(), io::ErrorKind::InvalidData);
        r.write(&format!("{CURVE}/pwm1_auto_point3_temp"), "-1\n");
        assert_eq!(read_fan_curve(FanChannel::Cpu).unwrap_err().kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn two_fan_machine_and_intel_temp() {
        let r = FakeRoot::new();
        assert!(curve_channels().is_empty());
        r.write(&format!("{CURVE}/name"), "asus_custom_fan_curve\n")
            .write(&format!("{CURVE}/pwm1_enable"), "2\n")
            .write(&format!("{CURVE}/pwm2_enable"), "2\n")
            .write("/sys/class/hwmon/hwmon2/name", "coretemp\n")
            .write("/sys/class/hwmon/hwmon2/temp1_input", "61000\n");
        assert_eq!(curve_channels(), [FanChannel::Cpu, FanChannel::Gpu]);
        enable_custom_curves().unwrap();
        assert_eq!(r.read(&format!("{CURVE}/pwm2_enable")), "1\n");
        assert!(!r.path(&format!("{CURVE}/pwm3_enable")).exists(), "no debe crear un 3.er ventilador");
        assert_eq!(read_cpu_temp_c(), Some(61.0));
    }

    #[test]
    fn gpu_temp_only_with_amdgpu_hwmon() {
        let r = FakeRoot::new();
        assert_eq!(read_gpu_temp_c(), None);
        r.write("/sys/class/hwmon/hwmon3/name", "amdgpu\n").write("/sys/class/hwmon/hwmon3/temp1_input", "47500\n");
        assert_eq!(read_gpu_temp_c(), Some(47.5));
    }
}
