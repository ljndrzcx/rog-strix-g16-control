//! Process scan via `/proc` (no subprocesses or `systemctl`).

use std::collections::HashSet;
use std::fs;

use crate::sysfs::sys_path;

/// `comm` names of live processes (scan of `/proc/<pid>/comm`).
pub fn scan_comms() -> HashSet<String> {
    let Ok(dir) = fs::read_dir(sys_path("/proc")) else {
        return HashSet::new();
    };
    dir.flatten()
        .filter(|e| e.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()))
        // A process that dies during the scan simply doesn't count.
        .filter_map(|e| fs::read_to_string(e.path().join("comm")).ok())
        .map(|c| c.trim_end_matches('\n').to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sysfs::fake::FakeRoot;

    #[test]
    fn scans_numeric_dirs_only() {
        let r = FakeRoot::new();
        r.write("/proc/10/comm", "asusd\n").write("/proc/11/comm", "bash\n").write("/proc/self/comm", "x\n");
        let c = scan_comms();
        assert!(c.contains("asusd") && c.contains("bash") && c.len() == 2);
    }
}
