use std::io;

use super::{read_trimmed, write_value};

const PROFILE_PATH: &str = "/sys/firmware/acpi/platform_profile";
const CHOICES_PATH: &str = "/sys/firmware/acpi/platform_profile_choices";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlatformProfile {
    Quiet,
    Balanced,
    Performance,
}

impl PlatformProfile {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Quiet => "quiet",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "quiet" | "silent" => Some(Self::Quiet),
            "balanced" => Some(Self::Balanced),
            "performance" | "turbo" => Some(Self::Performance),
            _ => None,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Quiet => Self::Balanced,
            Self::Balanced => Self::Performance,
            Self::Performance => Self::Quiet,
        }
    }
}

pub fn read_profile() -> io::Result<PlatformProfile> {
    let raw = read_trimmed(PROFILE_PATH)?;
    PlatformProfile::from_str(&raw).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Perfil desconocido en sysfs: '{raw}'"),
        )
    })
}

pub fn read_choices() -> Vec<String> {
    read_trimmed(CHOICES_PATH)
        .map(|s| s.split_whitespace().map(String::from).collect())
        .unwrap_or_default()
}

pub fn set_profile(profile: PlatformProfile) -> io::Result<()> {
    write_value(PROFILE_PATH, profile.as_str())
}

pub fn cycle_profile() -> io::Result<PlatformProfile> {
    let next = read_profile().unwrap_or(PlatformProfile::Balanced).next();
    set_profile(next)?;
    Ok(next)
}
