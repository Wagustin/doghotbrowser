use serde::Serialize;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct MemorySnapshot {
    pub rss_mb: u64,
    pub pss_mb: u64,
    pub cgroup_mb: u64,
    pub process_count: u32,
    #[serde(skip_serializing)]
    pub renderer_pss_mb: u64,
}

#[cfg(target_os = "linux")]
pub fn snapshot(root_pid: i32) -> MemorySnapshot {
    let mut snap = MemorySnapshot {
        cgroup_mb: read_cgroup_mb(),
        ..Default::default()
    };
    if root_pid <= 0 {
        return snap;
    }
    let pids = collect_tree(root_pid);
    snap.process_count = pids.len() as u32;
    let mut rss_kb: u64 = 0;
    let mut pss_kb: u64 = 0;
    let mut renderer_pss_kb: u64 = 0;
    for pid in pids {
        let (p, r) = read_proc_kb(pid);
        pss_kb = pss_kb.saturating_add(p);
        rss_kb = rss_kb.saturating_add(r);
        if is_renderer(pid) {
            renderer_pss_kb = renderer_pss_kb.saturating_add(p);
        }
    }
    snap.rss_mb = rss_kb / 1024;
    snap.pss_mb = pss_kb / 1024;
    snap.renderer_pss_mb = renderer_pss_kb / 1024;
    snap
}

#[cfg(not(target_os = "linux"))]
pub fn snapshot(_root_pid: i32) -> MemorySnapshot {
    MemorySnapshot::default()
}

#[cfg(target_os = "linux")]
pub(crate) fn collect_tree(root_pid: i32) -> Vec<i32> {
    use std::collections::{HashMap, HashSet};
    let mut by_ppid: HashMap<i32, Vec<i32>> = HashMap::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    for entry in entries.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<i32>() else {
            continue;
        };
        if let Some(ppid) = read_ppid(pid) {
            by_ppid.entry(ppid).or_default().push(pid);
        }
    }
    let mut seen = HashSet::new();
    let mut stack = vec![root_pid];
    let mut result = Vec::new();
    while let Some(pid) = stack.pop() {
        if !seen.insert(pid) {
            continue;
        }
        result.push(pid);
        if let Some(children) = by_ppid.get(&pid) {
            stack.extend(children.iter().copied());
        }
    }
    result
}

#[cfg(target_os = "linux")]
fn read_ppid(pid: i32) -> Option<i32> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("PPid:") {
            return rest.trim().parse().ok();
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn read_proc_kb(pid: i32) -> (u64, u64) {
    if let Ok(text) = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")) {
        let mut pss = 0;
        let mut rss = 0;
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("Pss:") {
                pss = parse_kb(rest);
            } else if let Some(rest) = line.strip_prefix("Rss:") {
                rss = parse_kb(rest);
            }
        }
        if rss > 0 || pss > 0 {
            return (pss, rss);
        }
    }
    if let Ok(statm) = std::fs::read_to_string(format!("/proc/{pid}/statm")) {
        let resident_pages: u64 = statm
            .split_whitespace()
            .nth(1)
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let kb = resident_pages.saturating_mul(4);
        return (kb, kb);
    }
    (0, 0)
}

#[cfg(target_os = "linux")]
fn parse_kb(rest: &str) -> u64 {
    rest.split_whitespace()
        .next()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

#[cfg(target_os = "linux")]
pub(crate) fn is_renderer(pid: i32) -> bool {
    std::fs::read(format!("/proc/{pid}/cmdline"))
        .map(|bytes| String::from_utf8_lossy(&bytes).contains("--type=renderer"))
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn read_cgroup_mb() -> u64 {
    std::fs::read_to_string("/sys/fs/cgroup/memory.current")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|bytes| bytes / (1024 * 1024))
        .unwrap_or(0)
}

/// Bytes in use, without the file cache the kernel can drop, and the limit.
/// `None` when there is no limit.
pub fn memory_used() -> Option<(u64, u64)> {
    let read = |name: &str| std::fs::read_to_string(format!("/sys/fs/cgroup/{name}")).ok();
    used_of(
        &read("memory.current")?,
        &read("memory.stat")?,
        &read("memory.max")?,
    )
}

fn used_of(current: &str, stat: &str, max: &str) -> Option<(u64, u64)> {
    let limit = max.trim().parse().ok()?;
    let cache = stat
        .lines()
        .find_map(|line| line.strip_prefix("inactive_file "))
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(0);
    Some((
        current.trim().parse::<u64>().ok()?.saturating_sub(cache),
        limit,
    ))
}

#[cfg(target_os = "linux")]
pub fn try_cgroup_reclaim(bytes: u64) {
    let _ = std::fs::write("/sys/fs/cgroup/memory.reclaim", bytes.to_string());
}

#[cfg(not(target_os = "linux"))]
pub fn try_cgroup_reclaim(_bytes: u64) {}

#[cfg(test)]
mod used_tests {
    #[test]
    fn the_file_cache_does_not_count() {
        let stat = "anon 5\ninactive_file 30\n";
        assert_eq!(super::used_of("100\n", stat, "200\n"), Some((70, 200)));
        assert_eq!(super::used_of("100", stat, "max\n"), None);
    }
}
