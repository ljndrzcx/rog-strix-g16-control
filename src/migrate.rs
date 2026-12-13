//! `rogctl migrate-asusctl`: lectura best effort de `/etc/asusd/*.ron` y propuesta de config propia.
//! Formato contrastado con el código de asusctl (rama main, 2026-12): `asusd.ron` (`Config`) y
//! `fan_curves.ron` (`FanCurveConfig` > `profiles` > `CurveData`), escritos con `to_string_pretty`
//! sin nombres de struct; los `[u8; 8]` salen como tuplas `(..)`. Lo que no se reconoce se informa y se salta.

use std::fs;
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::sysfs::sys_path;

pub const DEFAULT_CONFIG: &str = "/etc/rog-g614/config.toml";
/// Tope por archivo: un `.ron` legítimo pesa pocos KiB.
const MAX_RON: u64 = 1 << 20;
const EXAMPLE: &str = include_str!("../config.example.toml");

/// Lo que se pudo recuperar de asusctl.
#[derive(Debug, Default, PartialEq)]
pub struct Found {
    pub charge_limit: Option<u8>,
    pub ac_profile: Option<String>,
    pub bat_profile: Option<String>,
    /// `(canal, "t:p,...")` con la potencia ya en porcentaje; solo informativo.
    pub curves: Vec<(String, String, String)>,
    pub notes: Vec<String>,
}

/// Valor de `key: valor,` (quita comentarios `//`, `Some(..)` y comillas); `None` si la clave no aparece.
fn find_value(text: &str, key: &str) -> Option<String> {
    for line in text.lines() {
        // `(` inicial: el struct RON puede abrir en la misma línea que la primera clave.
        let line = line.split("//").next().unwrap_or("").trim_start_matches(|c: char| c == '(' || c.is_whitespace()).trim_end();
        let Some(rest) = line.strip_prefix(key) else { continue };
        let Some(rest) = rest.trim_start().strip_prefix(':') else { continue };
        let v = rest.trim().trim_end_matches(',').trim();
        let v = v.strip_prefix("Some(").and_then(|x| x.strip_suffix(')')).unwrap_or(v);
        return Some(v.trim().trim_matches('"').to_string());
    }
    None
}

fn profile_name(v: &str) -> Option<String> {
    let l = v.to_ascii_lowercase();
    ["quiet", "balanced", "performance"].contains(&l.as_str()).then_some(l)
}

/// Lista `(a, b, ...)` (RON de `[u8; 8]`) o `[a, b, ...]` tras `key:`; `None` si falta o hay algo que no es un número.
fn int_list(block: &str, key: &str) -> Option<Vec<u32>> {
    let i = block.find(&format!("{key}:"))? + key.len() + 1;
    let rest = block[i..].trim_start();
    let close = match rest.chars().next()? { '(' => ')', '[' => ']', _ => return None };
    let rest = &rest[1..];
    let inner = &rest[..rest.find(close)?];
    inner.split(',').map(str::trim).filter(|s| !s.is_empty()).map(|s| s.parse().ok()).collect()
}

/// Curvas `CurveData` (`(fan: CPU, pwm: (..), temp: (..), enabled: ..)`, pwm 0..255); cada `fan:` abre una.
/// El perfil es la última clave `nombre: [` anterior (`balanced`, `performance`, `quiet`…).
fn parse_curves(text: &str, out: &mut Found, file: &str) {
    let starts: Vec<usize> = text.match_indices("fan:").map(|(i, _)| i).collect();
    for (k, &at) in starts.iter().enumerate() {
        let block = &text[at..starts.get(k + 1).copied().unwrap_or(text.len())];
        let profile = text[..at]
            .rfind(": [")
            .map(|p| text[..p].rsplit(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or(""))
            .filter(|n| !n.is_empty())
            .map_or_else(|| "?".to_string(), str::to_ascii_lowercase);
        let fan: String = block["fan:".len()..].trim_start().chars().take_while(char::is_ascii_alphanumeric).collect();
        let fan = fan.to_ascii_lowercase();
        match (int_list(block, "pwm"), int_list(block, "temp")) {
            (Some(pwm), Some(temp)) if pwm.len() == 8 && temp.len() == 8 && ["cpu", "gpu", "mid"].contains(&fan.as_str()) => {
                let spec: Vec<String> = temp.iter().zip(&pwm).map(|(t, p)| format!("{t}:{}", (p.min(&255) * 100 + 127) / 255)).collect();
                out.curves.push((profile, fan, spec.join(",")));
            }
            _ => out.notes.push(format!("{file}: curva de ventilador no reconocida, se salta")),
        }
    }
}

/// Extrae lo reconocible de un `.ron`; nunca falla.
pub fn parse_ron(text: &str, file: &str, out: &mut Found) {
    if let Some(v) = find_value(text, "charge_control_end_threshold") {
        match v.parse::<u8>() {
            Ok(n) if (40..=100).contains(&n) => out.charge_limit = Some(n),
            _ => out.notes.push(format!("{file}: charge_control_end_threshold = '{v}' fuera de 40..100, se salta")),
        }
    }
    // `platform_profile_*` es el nombre actual en asusctl; `platform_policy_*` se acepta por si alguna versión lo usó.
    for (keys, slot) in [(["platform_policy_on_ac", "platform_profile_on_ac"], 0), (["platform_policy_on_battery", "platform_profile_on_battery"], 1)] {
        if let Some(v) = keys.iter().find_map(|k| find_value(text, k)) {
            match profile_name(&v) {
                Some(p) if slot == 0 => out.ac_profile = Some(p),
                Some(p) => out.bat_profile = Some(p),
                None => out.notes.push(format!("{file}: perfil '{v}' sin equivalente (quiet/balanced/performance), se salta")),
            }
        }
    }
    if text.contains("fan:") && text.contains("pwm:") {
        parse_curves(text, out, file);
    }
}

/// Lee `/etc/asusd/*.ron` (vía `sys_path`, ordenados, ignorando > 1 MiB).
pub fn read_asusd() -> Found {
    let mut out = Found::default();
    let dir = sys_path("/etc/asusd");
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .map(|d| d.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "ron")).collect())
        .unwrap_or_default();
    files.sort();
    if files.is_empty() {
        out.notes.push("no hay archivos /etc/asusd/*.ron".into());
    }
    for p in files {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if fs::metadata(&p).map_or(true, |m| m.len() > MAX_RON) {
            out.notes.push(format!("{name}: ilegible o mayor de 1 MiB, se salta"));
            continue;
        }
        match fs::read_to_string(&p) {
            Ok(t) => parse_ron(&t, &name, &mut out),
            Err(e) => out.notes.push(format!("{name}: {e}, se salta")),
        }
    }
    out
}

/// Pone `key = value` en `base`: reemplaza la línea si existe (antes de `[[rule]]`) o la inserta antes de la primera regla.
fn set_key(base: &str, key: &str, value: &str) -> String {
    let mut lines: Vec<String> = base.lines().map(String::from).collect();
    let first_rule = lines.iter().position(|l| l.trim_start().starts_with('[')).unwrap_or(lines.len());
    let is_key = |l: &String| l.trim_start().strip_prefix(key).is_some_and(|r| r.trim_start().starts_with('='));
    let new = format!("{key} = {value}");
    match lines[..first_rule].iter().position(is_key) {
        Some(i) => lines[i] = new,
        None => lines.insert(first_rule, new),
    }
    lines.join("\n") + "\n"
}

/// Config propuesta: la actual (o el ejemplo) con los valores recuperados aplicados.
pub fn propose(base: &str, f: &Found) -> String {
    let mut out = base.to_string();
    if let Some(n) = f.charge_limit {
        out = set_key(&out, "charge_limit", &n.to_string());
    }
    if let Some(p) = &f.ac_profile {
        out = set_key(&out, "ac_profile", &format!("\"{p}\""));
    }
    if let Some(p) = &f.bat_profile {
        out = set_key(&out, "bat_profile", &format!("\"{p}\""));
    }
    out
}

/// Diff línea a línea (LCS) solo con las líneas cambiadas: `- vieja` / `+ nueva`.
pub fn diff(old: &str, new: &str) -> String {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    if a.len().max(b.len()) > 2000 {
        return "(config demasiado larga para mostrar el diff)\n".into();
    }
    let mut l = vec![vec![0u16; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            l[i][j] = if a[i] == b[j] { l[i + 1][j + 1] + 1 } else { l[i + 1][j].max(l[i][j + 1]) };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, String::new());
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            (i, j) = (i + 1, j + 1);
        } else if i < a.len() && (j == b.len() || l[i + 1][j] >= l[i][j + 1]) {
            out.push_str(&format!("- {}\n", a[i]));
            i += 1;
        } else {
            out.push_str(&format!("+ {}\n", b[j]));
            j += 1;
        }
    }
    out
}

/// ¿La ruta es (o apunta a) `/nix/store`? En NixOS la config es de solo lectura.
fn in_nix_store(p: &Path) -> bool {
    let store = Path::new("/nix/store");
    p.starts_with(store)
        || fs::read_link(p).is_ok_and(|t| t.starts_with(store))
        || fs::canonicalize(p).is_ok_and(|c| c.starts_with(store))
}

fn nix_hint(f: &Found) -> String {
    let mut s = String::from("La config está en /nix/store (solo lectura); no se escribe. Opciones equivalentes en tu configuración de NixOS:\n");
    if let Some(n) = f.charge_limit {
        s.push_str(&format!("  services.rog-g614.chargeLimit = {n};\n"));
    }
    if let Some(p) = &f.ac_profile {
        s.push_str(&format!("  services.rog-g614.acProfile = \"{p}\";\n"));
    }
    if let Some(p) = &f.bat_profile {
        s.push_str(&format!("  services.rog-g614.batteryProfile = \"{p}\";\n"));
    }
    s
}

/// Ejecuta la migración. `Ok(informe)` o `Err(mensaje)`; solo escribe con `write`.
pub fn run(cfg_path: &str, write: bool) -> Result<String, String> {
    let found = read_asusd();
    let path = sys_path(cfg_path);
    let current = fs::read_to_string(&path).ok();
    let proposed = propose(current.as_deref().unwrap_or(EXAMPLE), &found);
    Config::parse(&proposed).map_err(|e| format!("la config propuesta no es válida: {e}"))?;

    let mut rep = String::from("== Recuperado de asusctl ==\n");
    let mut any = false;
    for (k, v) in [
        ("charge_limit", found.charge_limit.map(|n| n.to_string())),
        ("ac_profile", found.ac_profile.clone()),
        ("bat_profile", found.bat_profile.clone()),
    ] {
        if let Some(v) = v {
            any = true;
            rep.push_str(&format!("  {k} = {v}\n"));
        }
    }
    if !any {
        rep.push_str("  (nada reconocible)\n");
    }
    for n in &found.notes {
        rep.push_str(&format!("  aviso: {n}\n"));
    }
    if !found.curves.is_empty() {
        rep.push_str("== Curvas de ventilador (informativas: la config no las guarda; aplícalas con rogctl) ==\n");
        for (prof, fan, spec) in &found.curves {
            rep.push_str(&format!("  # perfil {prof}: rogctl fan set {fan} {spec}\n"));
        }
    }
    rep.push_str(&format!("== Config propuesta ({cfg_path}) ==\n{proposed}== Diff contra la actual ==\n"));
    let d = diff(current.as_deref().unwrap_or(""), &proposed);
    rep.push_str(if d.is_empty() { "(sin cambios)\n" } else { &d });

    if !write {
        rep.push_str("No se ha escrito nada. Usa --write para guardar (se copia antes a .bak).\n");
        return Ok(rep);
    }
    if in_nix_store(&path) {
        return Err(format!("{rep}{}", nix_hint(&found)));
    }
    if current.is_some() {
        let mut bak = path.clone().into_os_string();
        bak.push(".bak");
        fs::copy(&path, &bak).map_err(|e| format!("no se pudo crear la copia {}: {e} (¿sin root? usa sudo)", Path::new(&bak).display()))?;
    }
    fs::write(&path, &proposed).map_err(|e| format!("no se pudo escribir {cfg_path}: {e} (¿sin root? usa sudo)"))?;
    rep.push_str(&format!("Escrito {cfg_path}{}\n", if current.is_some() { " (copia en .bak)" } else { "" }));
    Ok(rep)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sysfs::fake::FakeRoot;

    // Con la forma que produce asusctl (`to_string_pretty`, sin nombres de struct; arrays como tuplas).
    const ASUSD: &str = "(\n    charge_control_end_threshold: 75,\n    platform_profile_on_ac: Performance,\n    platform_profile_on_battery: Quiet,\n    screenpad_gamma: Some(3.0),\n)\n";
    const ASUSD_OLD: &str = "(charge_control_end_threshold: 60,\n platform_policy_on_ac: Balanced,\n platform_profile_on_battery: LowPower,\n)";
    const CURVES: &str = "(\n    profiles: (\n        performance: [\n            (fan: CPU, pwm: (0, 0, 25, 51, 102, 153, 204, 255), temp: (30, 45, 55, 65, 75, 82, 88, 93), enabled: true),\n            (fan: GPU, pwm: (1, 2), temp: (30), enabled: true),\n        ],\n    ),\n    current: Performance,\n)\n";

    fn found(files: &[(&str, &str)]) -> Found {
        let r = FakeRoot::new();
        for (n, c) in files {
            r.write(&format!("/etc/asusd/{n}"), c);
        }
        read_asusd()
    }

    #[test]
    fn parses_known_keys_and_skips_unknown() {
        let f = found(&[("asusd.ron", ASUSD), ("otro.ron", ASUSD_OLD)]);
        // otro.ron va después y gana en charge_limit/AC; LowPower no tiene equivalente.
        assert_eq!((f.charge_limit, f.ac_profile.as_deref(), f.bat_profile.as_deref()), (Some(60), Some("balanced"), Some("quiet")));
        assert!(f.notes.iter().any(|n| n.contains("LowPower")), "{:?}", f.notes);
    }

    #[test]
    fn fan_curves_converted_and_bad_ones_skipped() {
        let f = found(&[("fan_curves.ron", CURVES)]);
        assert_eq!(f.curves, [("performance".into(), "cpu".into(), "30:0,45:0,55:10,65:20,75:40,82:60,88:80,93:100".into())]);
        assert!(f.notes.iter().any(|n| n.contains("no reconocida")));
    }

    #[test]
    fn garbage_and_oversized_files_are_skipped() {
        let big = format!("charge_control_end_threshold: 50,\n{}", " ".repeat(MAX_RON as usize + 1));
        let f = found(&[("a.ron", "\u{0}\u{1}}{{ ((("), ("b.ron", &big), ("c.txt", "charge_control_end_threshold: 55,")]);
        assert_eq!(f.charge_limit, None);
        assert!(f.notes.iter().any(|n| n.contains("1 MiB")));
        let f = found(&[("a.ron", "charge_control_end_threshold: 5,")]);
        assert!(f.charge_limit.is_none() && f.notes[0].contains("fuera de 40..100"));
    }

    #[test]
    fn propose_and_diff() {
        let base = "charge_limit = 80\nac_profile = \"quiet\"\n\n[[rule]]\nname = \"x\"\nac = true\nactions = [\"profile set quiet\"]\n";
        let f = Found { charge_limit: Some(70), bat_profile: Some("balanced".into()), ..Default::default() };
        let p = propose(base, &f);
        assert_eq!(p, "charge_limit = 70\nac_profile = \"quiet\"\n\nbat_profile = \"balanced\"\n[[rule]]\nname = \"x\"\nac = true\nactions = [\"profile set quiet\"]\n");
        assert_eq!(diff(base, &p), "- charge_limit = 80\n+ charge_limit = 70\n+ bat_profile = \"balanced\"\n");
        assert_eq!(diff(&p, &p), "");
        assert!(Config::parse(&p).is_ok());
    }

    #[test]
    fn dry_run_writes_nothing_and_write_makes_bak() {
        let r = FakeRoot::new();
        r.write("/etc/asusd/asusd.ron", ASUSD).write(DEFAULT_CONFIG, "charge_limit = 80\n");
        let rep = run(DEFAULT_CONFIG, false).unwrap();
        assert!(rep.contains("- charge_limit = 80") && rep.contains("+ charge_limit = 75") && rep.contains("No se ha escrito nada"), "{rep}");
        assert_eq!(r.read(DEFAULT_CONFIG), "charge_limit = 80\n");
        assert!(!r.path("/etc/rog-g614/config.toml.bak").exists());

        run(DEFAULT_CONFIG, true).unwrap();
        assert_eq!(r.read("/etc/rog-g614/config.toml.bak"), "charge_limit = 80\n");
        let c = Config::parse(&r.read(DEFAULT_CONFIG)).unwrap();
        assert_eq!(c.charge_limit, Some(75));
    }

    #[test]
    fn without_current_config_uses_example_as_base() {
        let r = FakeRoot::new();
        r.write("/etc/asusd/asusd.ron", ASUSD);
        run("/tmp-fake/c.toml", false).unwrap();
        r.mkdir("/tmp-fake");
        run("/tmp-fake/c.toml", true).unwrap();
        assert!(r.read("/tmp-fake/c.toml").contains("charge_limit = 75"));
        assert!(!r.path("/tmp-fake/c.toml.bak").exists());
    }

    #[test]
    fn nix_store_config_is_never_written() {
        let r = FakeRoot::new();
        r.write("/etc/asusd/asusd.ron", ASUSD).mkdir("/etc/rog-g614");
        std::os::unix::fs::symlink("/nix/store/aaaa-config.toml", r.path(DEFAULT_CONFIG)).unwrap();
        let e = run(DEFAULT_CONFIG, true).unwrap_err();
        assert!(e.contains("services.rog-g614.chargeLimit = 75;") && e.contains("acProfile = \"performance\""), "{e}");
        assert!(!r.path("/etc/rog-g614/config.toml.bak").exists());
    }

    #[test]
    fn write_failure_is_a_clear_error() {
        let r = FakeRoot::new();
        r.write("/etc/asusd/asusd.ron", ASUSD);
        let e = run("/no/existe/dir/c.toml", true).unwrap_err();
        assert!(e.contains("no se pudo escribir") && e.contains("sudo"), "{e}");
    }
}
