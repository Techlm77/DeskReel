//! What this process uses, from the kernel's own figures.

use std::time::Duration;

pub struct Usage {
    pub processor: Duration,
    pub memory_kib: u64,
    pub open_files: usize,
}

pub fn now() -> Usage {
    // SAFETY: the clock exists on every Linux, and the call only writes into `time`
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut time) };
    // PSS: what is shared with others counts in parts, so the figure is what would come back
    let maps = std::fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default();
    Usage {
        processor: Duration::new(time.tv_sec as u64, time.tv_nsec as u32),
        memory_kib: value(&maps, "Pss:"),
        // one of them is the folder itself
        open_files: std::fs::read_dir("/proc/self/fd").map_or(0, |d| d.count().saturating_sub(1)),
    }
}

fn value(text: &str, name: &str) -> u64 {
    let line = text.lines().find(|l| l.starts_with(name));
    line.and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse().ok()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernel_answers() {
        assert_eq!(value("Rss:  9 kB\nPss:   1234 kB\nPss_Anon: 7 kB\n", "Pss:"), 1234);
        assert_eq!(value("", "Pss:"), 0);
        let usage = now();
        assert!(usage.memory_kib > 100 && usage.open_files >= 3);
    }
}
