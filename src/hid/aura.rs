use std::io;

use super::raw::{discover_asus_hid, open_role, AsusHidRole, FeatureIo, HidRawHandle};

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

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Static => "static",
            Self::Breathe => "breathe",
            Self::RainbowCycle => "cycle",
            Self::RainbowWave => "wave",
            Self::Pulse => "pulse",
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

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Med => "med",
            Self::High => "high",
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

    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Key1 => "key1",
            Self::Key2 => "key2",
            Self::Key3 => "key3",
            Self::Key4 => "key4",
            Self::Lightbar => "lightbar",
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

/// `rrggbb` en minúsculas: la forma que acepta `from_hex` y que viaja por el socket.
impl std::fmt::Display for Rgb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:02x}{:02x}{:02x}", self.r, self.g, self.b)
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
    build_lamparray_multi_chunk(entries, true)
}

/// Como `build_lamparray_multi_update`, pero `complete=false` deja `UpdateComplete` apagado: el
/// firmware espera más bloques antes de mostrar el cambio. Se usan los 8 primeros de `entries`.
pub fn build_lamparray_multi_chunk(entries: &[(u16, Rgb, u8)], complete: bool) -> [u8; 51] {
    let mut pkt = [0u8; 51];
    let count = entries.len().min(8);
    pkt[0] = 0x04;
    pkt[1] = count as u8;
    pkt[2] = u8::from(complete); // 0x01 = UpdateComplete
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
    lamparray_leds(&open_role(AsusHidRole::LampArray)?, count)
}

fn lamparray_leds(dev: &dyn FeatureIo, count: u16) -> io::Result<Vec<LampLedInfo>> {
    let mut out = Vec::new();
    for id in 0..count.min(32) {
        let id_b = id.to_le_bytes();
        dev.send_feature(&[0x02, id_b[0], id_b[1]])?;
        // Report 0x03: 1(ID) + 2(LampId) + 5*4(X,Y,Z,Latency,Purpose) + 6*1(counts/flags) = 29 bytes
        let mut resp = [0u8; 29];
        let n = dev.get_feature(0x03, &mut resp)?;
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

/// Aplica colores independientes a cualquier número de LEDs vía `LampMultiUpdateReport` (0x04),
/// en bloques de 8 (lo que admite el reporte) con `UpdateComplete` solo en el último.
pub fn set_lamparray_multi(entries: &[(u16, Rgb, u8)]) -> io::Result<usize> {
    if entries.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Sin LEDs para actualizar"));
    }
    lamparray_multi(&open_role(AsusHidRole::LampArray)?, entries)
}

fn lamparray_multi(dev: &dyn FeatureIo, entries: &[(u16, Rgb, u8)]) -> io::Result<usize> {
    dev.send_feature(&build_lamparray_control(false))?;
    let chunks = entries.len().div_ceil(8);
    for (i, chunk) in entries.chunks(8).enumerate() {
        dev.send_feature(&build_lamparray_multi_chunk(chunk, i + 1 == chunks))?;
    }
    Ok(entries.len())
}

#[derive(Debug, Clone)]
pub struct LampArrayInfo {
    pub lamp_count: u16,
    pub raw_prefix: Vec<u8>,
}

/// Lee `LampArrayAttributesReport` (Report ID `0x01`) en la interfaz `0002`.
pub fn probe_lamparray() -> io::Result<LampArrayInfo> {
    lamparray_info(&open_role(AsusHidRole::LampArray)?)
}

fn lamparray_info(dev: &dyn FeatureIo) -> io::Result<LampArrayInfo> {
    // Report ID 0x01: 1 byte ID + 2 bytes LampCount + 5*4 bytes atributos = 23 bytes
    let mut buf = [0u8; 23];
    let n = dev.get_feature(0x01, &mut buf)?;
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
/// Sin interfaz LampArray no hay nada que liberar: devuelve Ok.
pub fn set_lamparray_autonomous(autonomous: bool) -> io::Result<()> {
    if let Some(dev) = discover_asus_hid()
        .into_iter()
        .find(|d| d.role == AsusHidRole::LampArray)
    {
        HidRawHandle::open(&dev.hidraw_path)?.send_feature(&build_lamparray_control(autonomous))?;
    }
    Ok(())
}

/// Aplica brillo de teclado (0..=3) directamente vía Report ID `0x5a` (sin depender de `asus::kbd_backlight`).
pub fn set_kbd_brightness(level: u8) -> io::Result<()> {
    let dev = open_role(AsusHidRole::AuraNKey)?;
    let _ = set_lamparray_autonomous(true);
    kbd_brightness(&dev, level)
}

fn kbd_brightness(dev: &dyn FeatureIo, level: u8) -> io::Result<()> {
    let _ = dev.send_feature(&build_init_5a_packet());
    dev.send_feature(&build_brightness_packet(level))?;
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
    let dev = open_role(AsusHidRole::AuraNKey)?;
    let _ = set_lamparray_autonomous(true);
    aura_effect(&dev, &build_aura_mode_packet(zone, mode, c1, c2, speed))
}

fn aura_effect(dev: &dyn FeatureIo, mode_pkt: &[u8; REPORT_LEN]) -> io::Result<()> {
    let _ = dev.send_feature(&build_init_5a_packet());
    dev.send_feature(mode_pkt)?;
    dev.send_feature(&build_aura_set_packet())?;
    dev.send_feature(&build_aura_apply_packet())?;
    Ok(())
}

/// Alternativa directa por HID LampArray (`0x59`): pinta todos los LEDs físicos a un color sólido.
pub fn set_lamparray_solid(color: Rgb, intensity: u8) -> io::Result<u16> {
    lamparray_solid(&open_role(AsusHidRole::LampArray)?, color, intensity)
}

fn lamparray_solid(dev: &dyn FeatureIo, color: Rgb, intensity: u8) -> io::Result<u16> {
    let lamp_count = lamparray_info(dev)?.lamp_count;
    if lamp_count == 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "LampArray reportó 0 LEDs"));
    }
    dev.send_feature(&build_lamparray_control(false))?;
    dev.send_feature(&build_lamparray_range_update(0, lamp_count - 1, color, intensity))?;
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

#[cfg(test)]
mod device_tests {
    use super::*;
    use crate::hid::raw::tests::{hid, AURA_DESC, LAMP_DESC};
    use crate::sysfs::fake::{FakeRoot, XorShift};
    use std::cell::RefCell;

    /// Dispositivo HID que registra lo enviado y responde get_feature con bytes fijos.
    #[derive(Default)]
    struct FakeDev {
        sent: RefCell<Vec<Vec<u8>>>,
        calls: std::cell::Cell<usize>,
        reply: Vec<u8>,
        fail_send_at: Option<usize>,
    }

    impl FeatureIo for FakeDev {
        fn send_feature(&self, r: &[u8]) -> io::Result<usize> {
            let call = self.calls.replace(self.calls.get() + 1);
            if self.fail_send_at == Some(call) {
                return Err(io::Error::other("send"));
            }
            self.sent.borrow_mut().push(r.to_vec());
            Ok(r.len())
        }
        fn get_feature(&self, id: u8, buf: &mut [u8]) -> io::Result<usize> {
            let n = self.reply.len().min(buf.len());
            buf[..n].copy_from_slice(&self.reply[..n]);
            buf[0] = id;
            Ok(n)
        }
    }

    fn dev(reply: &[u8]) -> FakeDev {
        FakeDev { reply: reply.to_vec(), ..Default::default() }
    }

    #[test]
    fn enums_parse_aliases() {
        for (s, m) in [("static", AuraMode::Static), ("Breathe", AuraMode::Breathe), ("rainbow", AuraMode::RainbowCycle),
            ("rainbow-cycle", AuraMode::RainbowCycle), ("cycle", AuraMode::RainbowCycle), ("wave", AuraMode::RainbowWave),
            ("rainbow-wave", AuraMode::RainbowWave), (" pulse ", AuraMode::Pulse)] {
            assert_eq!(AuraMode::from_str(s), Some(m), "{s}");
        }
        assert_eq!(AuraMode::from_str("strobe"), None);
        for (s, v) in [("low", AuraSpeed::Low), ("slow", AuraSpeed::Low), ("med", AuraSpeed::Med), ("medium", AuraSpeed::Med),
            ("normal", AuraSpeed::Med), ("HIGH", AuraSpeed::High), ("fast", AuraSpeed::High)] {
            assert_eq!(AuraSpeed::from_str(s), Some(v), "{s}");
        }
        assert_eq!(AuraSpeed::from_str("x"), None);
        for (s, z) in [("all", AuraZone::All), ("key1", AuraZone::Key1), ("1", AuraZone::Key1), ("key2", AuraZone::Key2),
            ("2", AuraZone::Key2), ("key3", AuraZone::Key3), ("3", AuraZone::Key3), ("key4", AuraZone::Key4),
            ("4", AuraZone::Key4), ("Lightbar", AuraZone::Lightbar), ("bar", AuraZone::Lightbar)] {
            assert_eq!(AuraZone::from_str(s), Some(z), "{s}");
        }
        assert_eq!(AuraZone::from_str("5"), None);
    }

    #[test]
    fn packet_builders_exact_bytes() {
        let init = build_init_5a_packet();
        assert_eq!(&init[..15], b"ZASUS Tech.Inc.");
        assert!(init[15..].iter().all(|&b| b == 0));
        assert_eq!(build_brightness_packet(2)[4], 2);
        assert_eq!(build_brightness_packet(3)[4], 3);
        let c1 = Rgb { r: 1, g: 2, b: 3 };
        let c2 = Rgb { r: 4, g: 5, b: 6 };
        let m = build_aura_mode_packet(AuraZone::Lightbar, AuraMode::Pulse, c1, c2, AuraSpeed::High);
        assert_eq!(&m[..13], &[0x5d, 0xb3, 0x05, 0x0a, 1, 2, 3, 0xf5, 0, 0, 4, 5, 6]);
        assert!(m[13..].iter().all(|&b| b == 0));
        assert_eq!(&build_aura_set_packet()[..3], &[0x5d, 0xb5, 0]);
        assert_eq!(&build_aura_apply_packet()[..3], &[0x5d, 0xb4, 0]);
        assert_eq!(build_lamparray_control(true), [0x06, 0x01]);
        assert_eq!(build_lamparray_control(false), [0x06, 0x00]);
        assert_eq!(build_lamparray_range_update(0x0102, 0x0304, c1, 9), [0x05, 0x01, 2, 1, 4, 3, 1, 2, 3, 9]);
        let nine: Vec<_> = (0..9u16).map(|i| (i + 0x100, c1, i as u8)).collect();
        let p = build_lamparray_multi_update(&nine);
        assert_eq!(p[1], 8);
        assert_eq!(&p[3..5], &[0x00, 0x01]);
        assert_eq!(&p[17..19], &[0x07, 0x01]);
        assert_eq!(&p[47..51], &[1, 2, 3, 7]);
    }

    #[test]
    fn lamparray_info_parses_count_and_prefix() {
        let i = lamparray_info(&dev(&[0, 8, 0, 0xaa, 0xbb])).unwrap();
        assert_eq!(i.lamp_count, 8);
        assert_eq!(i.raw_prefix, [1, 8, 0, 0xaa, 0xbb]);
        let short = lamparray_info(&dev(&[0, 8])).unwrap();
        assert_eq!(short.lamp_count, 0);
        assert_eq!(short.raw_prefix.len(), 2);
        let three = lamparray_info(&dev(&[0, 0x34, 0x12])).unwrap();
        assert_eq!(three.lamp_count, 0x1234);
        let big = lamparray_info(&dev(&[0u8; 40])).unwrap();
        assert_eq!(big.raw_prefix.len(), 23);
    }

    #[test]
    fn lamparray_leds_parse_positions() {
        let mut reply = vec![0u8; 29];
        reply[3..7].copy_from_slice(&1500u32.to_le_bytes());
        reply[7..11].copy_from_slice(&2000u32.to_le_bytes());
        reply[11..15].copy_from_slice(&250u32.to_le_bytes());
        reply[19..23].copy_from_slice(&0x0aa1u32.to_le_bytes());
        let d = dev(&reply);
        let leds = lamparray_leds(&d, 2).unwrap();
        assert_eq!(leds.len(), 2);
        assert_eq!((leds[1].id, leds[1].x_mm, leds[1].y_mm, leds[1].z_mm, leds[1].purpose), (1, 1.5, 2.0, 0.25, 0x0aa1));
        assert_eq!(d.sent.borrow()[1], [0x02, 1, 0]);
        let exact = dev(&reply[..23]);
        assert_eq!(lamparray_leds(&exact, 1).unwrap().len(), 1);
        let short = dev(&reply[..22]);
        assert!(lamparray_leds(&short, 3).unwrap().is_empty());
        let many = dev(&reply);
        assert_eq!(lamparray_leds(&many, 40).unwrap().len(), 32);
        let failing = FakeDev { fail_send_at: Some(0), ..dev(&reply) };
        assert!(lamparray_leds(&failing, 1).is_err());
    }

    /// Dispositivo que contesta `get_feature` con bytes y longitud aleatorios, incluso mayor que el buffer.
    struct FuzzDev(RefCell<XorShift>);

    impl FeatureIo for FuzzDev {
        fn send_feature(&self, r: &[u8]) -> io::Result<usize> {
            Ok(r.len())
        }
        fn get_feature(&self, id: u8, buf: &mut [u8]) -> io::Result<usize> {
            let mut rng = self.0.borrow_mut();
            // Mezcla ceros (cuenta 0), 0xff y ruido para tocar los bordes de `lamp_count`.
            let fill = rng.below(3);
            for b in buf.iter_mut() {
                *b = match fill { 0 => 0, 1 => 0xff, _ => rng.next_u64() as u8 };
            }
            buf[0] = id;
            Ok(rng.below(buf.len() + 8))
        }
    }

    #[test]
    fn fuzz_hid_replies_never_panic() {
        let dev = FuzzDev(RefCell::new(XorShift(0xD1B5_4A32_D192_ED03)));
        let c = Rgb { r: 1, g: 2, b: 3 };
        for _ in 0..20_000 {
            let info = lamparray_info(&dev).unwrap();
            assert!(info.raw_prefix.len() <= 23);
            for count in [0, 1, 7, 32, u16::MAX] {
                let leds = lamparray_leds(&dev, count).unwrap();
                assert!(leds.len() <= count.min(32) as usize);
            }
            // `lamp_count - 1` solo se evalúa con la cuenta > 0.
            match lamparray_solid(&dev, c, 9) {
                Ok(n) => assert!(n > 0),
                Err(e) => assert_eq!(e.kind(), io::ErrorKind::InvalidData),
            }
        }
    }

    #[test]
    fn multi_solid_brightness_and_effect_send_sequences() {
        let c = Rgb { r: 9, g: 8, b: 7 };
        let d = dev(&[]);
        // 10 LEDs: dos bloques (8 + 2), UpdateComplete solo en el último; antes se perdían los 2 últimos.
        assert_eq!(lamparray_multi(&d, &[(0, c, 255); 10]).unwrap(), 10);
        let sent = d.sent.borrow();
        assert_eq!(sent.len(), 3);
        assert_eq!(sent[0], build_lamparray_control(false));
        assert_eq!(sent[1], build_lamparray_multi_chunk(&[(0, c, 255); 8], false));
        assert_eq!((sent[1][1], sent[1][2]), (8, 0));
        assert_eq!(sent[2], build_lamparray_multi_update(&[(0, c, 255); 2]));
        assert_eq!((sent[2][1], sent[2][2]), (2, 1));
        drop(sent);
        assert_eq!(lamparray_multi(&dev(&[]), &[(0, c, 1); 3]).unwrap(), 3);
        assert!(lamparray_multi(&FakeDev { fail_send_at: Some(1), ..dev(&[]) }, &[(0, c, 1)]).is_err());

        let s = dev(&[0, 8, 0]);
        assert_eq!(lamparray_solid(&s, c, 200).unwrap(), 8);
        assert_eq!(s.sent.borrow()[1], build_lamparray_range_update(0, 7, c, 200));
        assert_eq!(lamparray_solid(&dev(&[0, 0, 0]), c, 1).unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert!(lamparray_solid(&FakeDev { fail_send_at: Some(1), ..dev(&[0, 1, 0]) }, c, 1).is_err());

        let b = dev(&[]);
        kbd_brightness(&b, 1).unwrap();
        assert_eq!(*b.sent.borrow(), vec![build_init_5a_packet().to_vec(), build_brightness_packet(1).to_vec()]);
        assert!(kbd_brightness(&FakeDev { fail_send_at: Some(0), ..dev(&[]) }, 1).is_ok());
        assert!(kbd_brightness(&FakeDev { fail_send_at: Some(1), ..dev(&[]) }, 1).is_err());

        let e = dev(&[]);
        let mode = build_aura_mode_packet(AuraZone::All, AuraMode::Static, c, c, AuraSpeed::Med);
        aura_effect(&e, &mode).unwrap();
        let want: Vec<Vec<u8>> = vec![build_init_5a_packet().to_vec(), mode.to_vec(), build_aura_set_packet().to_vec(), build_aura_apply_packet().to_vec()];
        assert_eq!(*e.sent.borrow(), want);
        for at in 1..=3 {
            assert!(aura_effect(&FakeDev { fail_send_at: Some(at), ..dev(&[]) }, &mode).is_err());
        }
    }

    #[test]
    fn public_wrappers_need_the_device() {
        let r = FakeRoot::new();
        let c = Rgb { r: 1, g: 1, b: 1 };
        assert!(set_lamparray_autonomous(true).is_ok());
        assert_eq!(set_kbd_brightness(1).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(set_aura_effect(AuraZone::All, AuraMode::Static, c, c, AuraSpeed::Med).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(set_lamparray_solid(c, 1).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(probe_lamparray().unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(probe_lamparray_leds(1).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(set_lamparray_multi(&[]).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert_eq!(set_lamparray_multi(&[(0, c, 1)]).unwrap_err().kind(), io::ErrorKind::NotFound);
        // Con nodos presentes (archivos regulares) el ioctl falla: el error se propaga.
        hid(&r, "0003:0B05:19B6.0001", AURA_DESC, Some("hidraw3"));
        hid(&r, "0003:0B05:19B6.0002", LAMP_DESC, Some("hidraw4"));
        assert!(set_lamparray_autonomous(false).is_err());
        assert!(set_kbd_brightness(1).is_err());
        assert!(set_aura_effect(AuraZone::All, AuraMode::Static, c, c, AuraSpeed::Med).is_err());
        assert!(set_lamparray_solid(c, 1).is_err());
        assert!(probe_lamparray().is_err());
        assert!(set_lamparray_multi(&[(0, c, 1)]).is_err());
        assert!(probe_lamparray_leds(1).is_err());
        assert!(probe_lamparray_leds(0).unwrap().is_empty());
        std::fs::remove_file(r.path("/dev/hidraw4")).unwrap();
        assert!(set_lamparray_autonomous(true).is_err());
    }
}
