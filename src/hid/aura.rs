use std::io;

use super::raw::{discover_asus_hid, AsusHidRole, HidRawHandle};

pub const REPORT_LEN: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuraMode {
    Static = 0x00,
    Breathe = 0x01,
    RainbowCycle = 0x02,
    RainbowWave = 0x03,
    Pulse = 0x0a,
}

impl AuraMode {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "static" => Some(Self::Static),
            "breathe" => Some(Self::Breathe),
            "cycle" | "rainbow-cycle" | "rainbow" => Some(Self::RainbowCycle),
            "wave" | "rainbow-wave" => Some(Self::RainbowWave),
            "pulse" => Some(Self::Pulse),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuraSpeed {
    Low = 0xe1,
    Med = 0xeb,
    High = 0xf5,
}

impl AuraSpeed {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" | "slow" => Some(Self::Low),
            "med" | "medium" | "normal" => Some(Self::Med),
            "high" | "fast" => Some(Self::High),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuraZone {
    All = 0x00,
    Key1 = 0x01,
    Key2 = 0x02,
    Key3 = 0x03,
    Key4 = 0x04,
    Lightbar = 0x05,
}

impl AuraZone {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "all" => Some(Self::All),
            "key1" | "1" => Some(Self::Key1),
            "key2" | "2" => Some(Self::Key2),
            "key3" | "3" => Some(Self::Key3),
            "key4" | "4" => Some(Self::Key4),
            "lightbar" | "bar" => Some(Self::Lightbar),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub fn from_hex(hex: &str) -> Result<Self, String> {
        let s = hex.trim().trim_start_matches('#');
        // Solo ASCII hex: con UTF-8, `&s[0..2]` cae en mitad de un carácter y hace panic.
        if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("Color inválido '{hex}': esperado RRGGBB (ej. ff0033)"));
        }
        let r = u8::from_str_radix(&s[0..2], 16).map_err(|_| format!("Hex inválido '{hex}'"))?;
        let g = u8::from_str_radix(&s[2..4], 16).map_err(|_| format!("Hex inválido '{hex}'"))?;
        let b = u8::from_str_radix(&s[4..6], 16).map_err(|_| format!("Hex inválido '{hex}'"))?;
        Ok(Self { r, g, b })
    }
}

/// Construye el paquete handshake `0x5a` ("ZASUS Tech.Inc.").
pub fn build_init_5a_packet() -> [u8; REPORT_LEN] {
    let mut pkt = [0u8; REPORT_LEN];
    let magic = b"ZASUS Tech.Inc.";
    pkt[..magic.len()].copy_from_slice(magic);
    pkt
}

/// Construye el paquete `0x5a` de brillo del teclado (niveles 0..=3).
pub fn build_brightness_packet(level: u8) -> [u8; REPORT_LEN] {
    let mut pkt = [0u8; REPORT_LEN];
    pkt[0] = 0x5a;
    pkt[1] = 0xba;
    pkt[2] = 0xc5;
    pkt[3] = 0xc4;
    pkt[4] = level.min(3);
    pkt
}

/// Construye el paquete `0x5d` de modo y color Aura.
pub fn build_aura_mode_packet(
    zone: AuraZone,
    mode: AuraMode,
    c1: Rgb,
    c2: Rgb,
    speed: AuraSpeed,
) -> [u8; REPORT_LEN] {
    let mut pkt = [0u8; REPORT_LEN];
    pkt[0] = 0x5d;
    pkt[1] = 0xb3;
    pkt[2] = zone as u8;
    pkt[3] = mode as u8;
    pkt[4] = c1.r;
    pkt[5] = c1.g;
    pkt[6] = c1.b;
    pkt[7] = speed as u8;
    pkt[8] = 0x00; // direction
    pkt[9] = 0x00;
    pkt[10] = c2.r;
    pkt[11] = c2.g;
    pkt[12] = c2.b;
    pkt
}

pub fn build_aura_set_packet() -> [u8; REPORT_LEN] {
    let mut pkt = [0u8; REPORT_LEN];
    pkt[0] = 0x5d;
    pkt[1] = 0xb5;
    pkt
}

pub fn build_aura_apply_packet() -> [u8; REPORT_LEN] {
    let mut pkt = [0u8; REPORT_LEN];
    pkt[0] = 0x5d;
    pkt[1] = 0xb4;
    pkt
}

/// Paquete HID LampArray `LampArrayControlReport` (Report ID `0x06`).
/// `autonomous = true` devuelve el control RGB al firmware Aura (`0x5d`).
/// `autonomous = false` habilita control directo por host (LampArray `0x05`).
pub fn build_lamparray_control(autonomous: bool) -> [u8; 2] {
    [0x06, if autonomous { 0x01 } else { 0x00 }]
}

/// Paquete HID LampArray `LampRangeUpdateReport` (Report ID `0x05`) para pintar un rango de LEDs.
/// Layout del descriptor `0003:0B05:19B6.0002`:
/// [0]=0x05, [1]=flags (0x01=UpdateComplete), [2..4]=start_id (u16 LE), [4..6]=end_id (u16 LE),
/// [6]=R, [7]=G, [8]=B, [9]=Intensity (0xff).
pub fn build_lamparray_range_update(start_id: u16, end_id: u16, color: Rgb, intensity: u8) -> [u8; 10] {
    let s = start_id.to_le_bytes();
    let e = end_id.to_le_bytes();
    [0x05, 0x01, s[0], s[1], e[0], e[1], color.r, color.g, color.b, intensity]
}

/// Paquete HID LampArray `LampMultiUpdateReport` (Report ID `0x04`) para pintar hasta 8 LEDs
/// con colores independientes en una sola operación (teclado + lightbar).
/// Layout exacto del descriptor `0003:0B05:19B6.0002` (51 bytes):
/// [0]=0x04, [1]=lamp_count (1..=8), [2]=flags (0x01=UpdateComplete),
/// [3..19]=8*u16 LE lamp_ids, [19..51]=8*(R,G,B,Intensity).
pub fn build_lamparray_multi_update(entries: &[(u16, Rgb, u8)]) -> [u8; 51] {
    let mut pkt = [0u8; 51];
    let count = entries.len().min(8);
    pkt[0] = 0x04;
    pkt[1] = count as u8;
    pkt[2] = 0x01; // UpdateComplete
    for (i, &(lamp_id, color, intensity)) in entries.iter().take(8).enumerate() {
        let id_bytes = lamp_id.to_le_bytes();
        pkt[3 + i * 2] = id_bytes[0];
        pkt[3 + i * 2 + 1] = id_bytes[1];
        let base = 19 + i * 4;
        pkt[base] = color.r;
        pkt[base + 1] = color.g;
        pkt[base + 2] = color.b;
        pkt[base + 3] = intensity;
    }
    pkt
}

#[derive(Debug, Clone)]
pub struct LampLedInfo {
    pub id: u16,
    pub x_mm: f32,
    pub y_mm: f32,
    pub z_mm: f32,
    pub purpose: u32,
}

/// Consulta `LampAttributesRequestReport` (0x02) + `LampAttributesResponseReport` (0x03)
/// para inspeccionar posición física (mm) y propósito de cada LED.
pub fn probe_lamparray_leds(count: u16) -> io::Result<Vec<LampLedInfo>> {
    let dev = discover_asus_hid()
        .into_iter()
        .find(|d| d.role == AsusHidRole::LampArray)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Interfaz LampArray (0b05:19b6) no encontrada"))?;
    let handle = HidRawHandle::open(&dev.hidraw_path)?;
    let mut out = Vec::new();
    for id in 0..count.min(32) {
        let id_b = id.to_le_bytes();
        handle.send_feature(&[0x02, id_b[0], id_b[1]])?;
        // Report 0x03: 1(ID) + 2(LampId) + 5*4(X,Y,Z,Latency,Purpose) + 6*1(counts/flags) = 29 bytes
        let mut resp = [0u8; 29];
        let n = handle.get_feature(0x03, &mut resp)?;
        if n >= 23 {
            let x = u32::from_le_bytes([resp[3], resp[4], resp[5], resp[6]]);
            let y = u32::from_le_bytes([resp[7], resp[8], resp[9], resp[10]]);
            let z = u32::from_le_bytes([resp[11], resp[12], resp[13], resp[14]]);
            let purpose = u32::from_le_bytes([resp[19], resp[20], resp[21], resp[22]]);
            out.push(LampLedInfo {
                id,
                x_mm: x as f32 / 1000.0,
                y_mm: y as f32 / 1000.0,
                z_mm: z as f32 / 1000.0,
                purpose,
            });
        }
    }
    Ok(out)
}

/// Aplica colores independientes a hasta 8 LEDs vía `LampMultiUpdateReport` (0x04).
pub fn set_lamparray_multi(entries: &[(u16, Rgb, u8)]) -> io::Result<usize> {
    if entries.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Sin LEDs para actualizar"));
    }
    let dev = discover_asus_hid()
        .into_iter()
        .find(|d| d.role == AsusHidRole::LampArray)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Interfaz LampArray (0b05:19b6) no encontrada"))?;
    let handle = HidRawHandle::open(&dev.hidraw_path)?;
    handle.send_feature(&build_lamparray_control(false))?;
    let pkt = build_lamparray_multi_update(entries);
    handle.send_feature(&pkt)?;
    Ok(entries.len().min(8))
}

#[derive(Debug, Clone)]
pub struct LampArrayInfo {
    pub lamp_count: u16,
    pub raw_prefix: Vec<u8>,
}

/// Lee `LampArrayAttributesReport` (Report ID `0x01`) en la interfaz `0002`.
pub fn probe_lamparray() -> io::Result<LampArrayInfo> {
    let dev = discover_asus_hid()
        .into_iter()
        .find(|d| d.role == AsusHidRole::LampArray)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Interfaz LampArray (0b05:19b6) no encontrada"))?;
    let handle = HidRawHandle::open(&dev.hidraw_path)?;
    // Report ID 0x01: 1 byte ID + 2 bytes LampCount + 5*4 bytes atributos = 23 bytes
    let mut buf = [0u8; 23];
    let n = handle.get_feature(0x01, &mut buf)?;
    let lamp_count = if n >= 3 {
        u16::from_le_bytes([buf[1], buf[2]])
    } else {
        0
    };
    Ok(LampArrayInfo {
        lamp_count,
        raw_prefix: buf[..n.min(23)].to_vec(),
    })
}

/// Cambia el modo autónomo de LampArray (`true` = modo Aura `0x5d`, `false` = modo LampArray host).
pub fn set_lamparray_autonomous(autonomous: bool) -> io::Result<()> {
    if let Some(dev) = discover_asus_hid()
        .into_iter()
        .find(|d| d.role == AsusHidRole::LampArray)
    {
        let handle = HidRawHandle::open(&dev.hidraw_path)?;
        let pkt = build_lamparray_control(autonomous);
        handle.send_feature(&pkt)?;
    }
    Ok(())
}

/// Aplica brillo de teclado (0..=3) directamente vía Report ID `0x5a` (sin depender de `asus::kbd_backlight`).
pub fn set_kbd_brightness(level: u8) -> io::Result<()> {
    let dev = discover_asus_hid()
        .into_iter()
        .find(|d| d.role == AsusHidRole::AuraNKey)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Interfaz Aura N-KEY (0b05:19b6) no encontrada"))?;
    let handle = HidRawHandle::open(&dev.hidraw_path)?;
    let _ = set_lamparray_autonomous(true);
    let _ = handle.send_feature(&build_init_5a_packet());
    handle.send_feature(&build_brightness_packet(level))?;
    Ok(())
}

/// Aplica modo/color Aura vía Report ID `0x5d`, liberando primero LampArray (`AutonomousMode=1`).
pub fn set_aura_effect(
    zone: AuraZone,
    mode: AuraMode,
    c1: Rgb,
    c2: Rgb,
    speed: AuraSpeed,
) -> io::Result<()> {
    let dev = discover_asus_hid()
        .into_iter()
        .find(|d| d.role == AsusHidRole::AuraNKey)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Interfaz Aura N-KEY (0b05:19b6) no encontrada"))?;
    let _ = set_lamparray_autonomous(true);
    let handle = HidRawHandle::open(&dev.hidraw_path)?;
    let _ = handle.send_feature(&build_init_5a_packet());
    handle.send_feature(&build_aura_mode_packet(zone, mode, c1, c2, speed))?;
    handle.send_feature(&build_aura_set_packet())?;
    handle.send_feature(&build_aura_apply_packet())?;
    Ok(())
}

/// Alternativa directa por HID LampArray (`0x59`): pinta todos los LEDs físicos a un color sólido.
pub fn set_lamparray_solid(color: Rgb, intensity: u8) -> io::Result<u16> {
    let dev = discover_asus_hid()
        .into_iter()
        .find(|d| d.role == AsusHidRole::LampArray)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Interfaz LampArray (0b05:19b6) no encontrada"))?;
    let handle = HidRawHandle::open(&dev.hidraw_path)?;
    let mut buf = [0u8; 23];
    let n = handle.get_feature(0x01, &mut buf)?;
    let lamp_count = if n >= 3 {
        u16::from_le_bytes([buf[1], buf[2]])
    } else {
        0
    };
    if lamp_count == 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "LampArray reportó 0 LEDs"));
    }
    handle.send_feature(&build_lamparray_control(false))?;
    let pkt = build_lamparray_range_update(0, lamp_count - 1, color, intensity);
    handle.send_feature(&pkt)?;
    Ok(lamp_count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_hex_rejects_non_ascii_without_panic() {
        // 6 bytes pero 4 caracteres: antes `&s[0..2]` hacía panic y tumbaba el daemon.
        assert!(Rgb::from_hex("aééb").is_err());
        assert!(Rgb::from_hex("+f+f+f").is_err());
        assert_eq!(Rgb::from_hex(" #0A0b0C ").unwrap(), Rgb { r: 10, g: 11, b: 12 });
    }

    #[test]
    fn parses_hex_and_builds_packets() {
        let c = Rgb::from_hex("#ff2288").unwrap();
        assert_eq!(c, Rgb { r: 0xff, g: 0x22, b: 0x88 });
        let b = build_brightness_packet(5);
        assert_eq!(&b[..5], &[0x5a, 0xba, 0xc5, 0xc4, 3]);
        let m = build_aura_mode_packet(AuraZone::All, AuraMode::Static, c, Rgb { r: 0, g: 0, b: 0 }, AuraSpeed::Med);
        assert_eq!(&m[..8], &[0x5d, 0xb3, 0x00, 0x00, 0xff, 0x22, 0x88, 0xeb]);
        let la = build_lamparray_range_update(0, 99, c, 0xff);
        assert_eq!(la, [0x05, 0x01, 0, 0, 99, 0, 0xff, 0x22, 0x88, 0xff]);
        let multi = build_lamparray_multi_update(&[(0, c, 0xff), (4, Rgb { r: 0, g: 255, b: 128 }, 0xff)]);
        assert_eq!(&multi[0..7], &[0x04, 2, 0x01, 0, 0, 4, 0]);
        assert_eq!(&multi[19..27], &[0xff, 0x22, 0x88, 0xff, 0, 255, 128, 0xff]);
    }
}
