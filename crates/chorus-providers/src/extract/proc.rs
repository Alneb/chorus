//! Reading a process tree's memory from `/proc` (Linux), for the supervisor's memory cap.
//!
//! The sidecar may run under bwrap, whose own pid is the one chorusd spawned; Python is its
//! child (or grandchild). So the cap is measured over the whole tree: the spawned pid and every
//! descendant (`/proc/<pid>/task/<tid>/children`), summing `VmRSS`. On a system without `/proc`
//! the reading is `None` and the cap is not enforced (logged once by the supervisor).

use std::path::Path;

/// Resident memory of `pid` and all its descendants, in bytes.
pub fn rss_of_tree(pid: u32) -> Option<u64> {
    let mut total = 0u64;
    let mut stack = vec![pid];
    let mut seen = 0usize;
    while let Some(p) = stack.pop() {
        seen += 1;
        if seen > 256 {
            break; // a runaway fork bomb is the memory cap's problem, not this walk's
        }
        total += rss_of(p)?;
        stack.extend(children(p));
    }
    Some(total)
}

fn rss_of(pid: u32) -> Option<u64> {
    let status = std::fs::read_to_string(Path::new("/proc").join(pid.to_string()).join("status")).ok()?;
    Some(parse_vm_rss(&status).unwrap_or(0))
}

/// `VmRSS:   123456 kB` → bytes. Kernel threads and zombies have no such line (0).
fn parse_vm_rss(status: &str) -> Option<u64> {
    let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024)
}

fn children(pid: u32) -> Vec<u32> {
    let Ok(tasks) = std::fs::read_dir(Path::new("/proc").join(pid.to_string()).join("task")) else {
        return Vec::new();
    };
    tasks
        .flatten()
        .filter_map(|t| std::fs::read_to_string(t.path().join("children")).ok())
        .flat_map(|s| s.split_whitespace().filter_map(|n| n.parse().ok()).collect::<Vec<u32>>())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vm_rss_and_reads_this_process() {
        assert_eq!(parse_vm_rss("Name:\tx\nVmRSS:\t  2048 kB\n"), Some(2048 * 1024));
        assert_eq!(parse_vm_rss("Name:\tx\n"), None);
        if Path::new("/proc/self/status").exists() {
            let me = std::process::id();
            assert!(rss_of_tree(me).is_some_and(|b| b > 1024 * 1024), "a test binary uses more than 1 MiB");
        }
    }
}
