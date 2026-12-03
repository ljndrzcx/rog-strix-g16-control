use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{read_trimmed, write_value};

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
    let entries = fs::read_dir("/sys/class/hwmon").ok()?;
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
    for idx in 1..=3 {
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

/// Lee la temperatura de CPU (`k10temp` Tctl) si existe.
pub fn read_cpu_temp_c() -> Option<f32> {
    let hwmon = find_hwmon("k10temp")?;
    let raw = read_trimmed(hwmon.join("temp1_input")).ok()?;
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
        points: points.try_into().expect("8 points"),
    })
}

pub fn read_fan_curve(channel: FanChannel) -> io::Result<FanCurve> {
    let hwmon = find_hwmon("asus_custom_fan_curve").ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "hwmon asus_custom_fan_curve no encontrado")
    })?;
    read_fan_curve_from(&hwmon, channel)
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
        points: points.try_into().expect("8 points"),
    })
}

pub fn write_fan_curve(curve: &FanCurve) -> io::Result<()> {
    let hwmon = find_hwmon("asus_custom_fan_curve").ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "hwmon asus_custom_fan_curve no encontrado")
    })?;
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

/// Activa las curvas personalizadas almacenadas en el EC para los 3 ventiladores (`enable = 1`).
/// `asus-wmi` resetea `pwm{1,2,3}_enable` a `2` cada vez que cambia `platform_profile`.
pub fn enable_custom_curves() -> io::Result<()> {
    let hwmon = find_hwmon("asus_custom_fan_curve").ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "hwmon asus_custom_fan_curve no encontrado")
    })?;
    for ch in 1..=3 {
        write_value(hwmon.join(format!("pwm{ch}_enable")), "1")?;
    }
    Ok(())
}

/// Devuelve los 3 ventiladores al control automático de fábrica del EC (`enable = 2`).
pub fn reset_fans_auto() -> io::Result<()> {
    let hwmon = find_hwmon("asus_custom_fan_curve").ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "hwmon asus_custom_fan_curve no encontrado")
    })?;
    for ch in 1..=3 {
        write_value(hwmon.join(format!("pwm{ch}_enable")), "2")?;
    }
    Ok(())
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
