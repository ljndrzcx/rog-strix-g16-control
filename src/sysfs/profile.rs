use std::io;

use super::{read_trimmed, sys_path, write_value};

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
    let raw = read_trimmed(sys_path(PROFILE_PATH))?;
    PlatformProfile::from_str(&raw).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Perfil desconocido en sysfs: '{raw}'"),
        )
    })
}

pub fn read_choices() -> Vec<String> {
    read_trimmed(sys_path(CHOICES_PATH))
        .map(|s| s.split_whitespace().map(String::from).collect())
        .unwrap_or_default()
}

pub fn set_profile(profile: PlatformProfile) -> io::Result<()> {
    write_value(sys_path(PROFILE_PATH), profile.as_str())
}

pub fn cycle_profile() -> io::Result<PlatformProfile> {
    let next = read_profile().unwrap_or(PlatformProfile::Balanced).next();
    set_profile(next)?;
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sysfs::fake::FakeRoot;
    use PlatformProfile::*;

    #[test]
    fn names_aliases_and_cycle() {
        for p in [Quiet, Balanced, Performance] {
            assert_eq!(PlatformProfile::from_str(p.as_str()), Some(p));
        }
        assert_eq!(Quiet.as_str(), "quiet");
        assert_eq!(Balanced.as_str(), "balanced");
        assert_eq!(Performance.as_str(), "performance");
        assert_eq!(PlatformProfile::from_str(" Silent "), Some(Quiet));
        assert_eq!(PlatformProfile::from_str("TURBO"), Some(Performance));
        assert_eq!(PlatformProfile::from_str("low-power"), None);
        assert_eq!((Quiet.next(), Balanced.next(), Performance.next()), (Balanced, Performance, Quiet));
    }

    #[test]
    fn read_profile_and_choices() {
        let r = FakeRoot::new();
        assert!(read_profile().is_err());
        assert!(read_choices().is_empty());
        r.write(PROFILE_PATH, "performance\n")
            .write(CHOICES_PATH, "quiet balanced performance\n");
        assert_eq!(read_profile().unwrap(), Performance);
        assert_eq!(read_choices(), ["quiet", "balanced", "performance"]);
        r.write(PROFILE_PATH, "custom\n");
        let e = read_profile().unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidData);
        assert!(e.to_string().contains("'custom'"));
    }

    #[test]
    fn set_and_cycle_profile_write_sysfs() {
        let r = FakeRoot::new();
        r.write(PROFILE_PATH, "performance\n");
        set_profile(Balanced).unwrap();
        assert_eq!(r.read(PROFILE_PATH), "balanced\n");
        assert_eq!(cycle_profile().unwrap(), Performance);
        assert_eq!(r.read(PROFILE_PATH), "performance\n");
        assert_eq!(cycle_profile().unwrap(), Quiet);
        // Perfil ilegible: parte de Balanced.
        r.write(PROFILE_PATH, "???\n");
        assert_eq!(cycle_profile().unwrap(), Performance);
    }

    #[test]
    fn cycle_profile_propagates_write_error() {
        let _r = FakeRoot::new(); // sin /sys/firmware/acpi: la escritura falla
        assert!(cycle_profile().is_err());
        assert!(set_profile(Quiet).is_err());
    }
}
