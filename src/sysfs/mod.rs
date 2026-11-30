pub mod armoury;
pub mod battery;
pub mod fans;
pub mod profile;

use std::fs;
use std::io;
use std::path::Path;

/// Lee un archivo de sysfs y recorta espacios/saltos de línea.
pub fn read_trimmed(path: impl AsRef<Path>) -> io::Result<String> {
    Ok(fs::read_to_string(path)?.trim().to_string())
}

/// Escribe un valor en sysfs con salto de línea final.
pub fn write_value(path: impl AsRef<Path>, value: &str) -> io::Result<()> {
    fs::write(path, format!("{value}\n"))
}

/// Lee información DMI del equipo (modelo, placa, BIOS).
pub struct BoardInfo {
    pub product_name: String,
    pub board_name: String,
    pub bios_version: String,
}

impl BoardInfo {
    pub fn read() -> Self {
        Self {
            product_name: read_trimmed("/sys/class/dmi/id/product_name")
                .unwrap_or_else(|_| "unknown".into()),
            board_name: read_trimmed("/sys/class/dmi/id/board_name")
                .unwrap_or_else(|_| "unknown".into()),
            bios_version: read_trimmed("/sys/class/dmi/id/bios_version")
                .unwrap_or_else(|_| "unknown".into()),
        }
    }
}
