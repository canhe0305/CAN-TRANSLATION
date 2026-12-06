use std::path::Path;

#[cfg(target_os = "macos")]
pub fn query_memory_bytes() -> (u64, u64) {
    // Minimal macOS sysctl hw.memsize query via libc-free std::process fallback or sysctl.
    let total = read_sysctl_u64("hw.memsize").unwrap_or(0);
    // Approximate available RAM conservatively on macOS if vm_stat isn't parsed.
    let avail = total / 2;
    (total, avail)
}

#[cfg(not(target_os = "macos"))]
pub fn query_memory_bytes() -> (u64, u64) {
    (0, 0)
}

#[cfg(target_os = "macos")]
fn read_sysctl_u64(name: &str) -> Option<u64> {
    let out = std::process::Command::new("sysctl")
        .args(["-n", name])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout).trim().parse::<u64>().ok()
}

pub fn query_available_disk_bytes(path: &Path) -> u64 {
    let target = if path.exists() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("/"))
    };
    let Ok(out) = std::process::Command::new("df")
        .arg("-k")
        .arg(&target)
        .output()
    else {
        return 0;
    };
    if !out.status.success() {
        return 0;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .nth(1)
        .and_then(|line| line.split_whitespace().nth(3))
        .and_then(|kb| kb.parse::<u64>().ok())
        .map(|kb| kb * 1024)
        .unwrap_or(0)
}
