// SPDX-License-Identifier: GPL-3.0-or-later
//! Reads from the kernel how busy the processor is and how much memory is used.

use std::fs;

use crate::Health;

/// Remembers the last time, because the kernel only counts up.
#[derive(Default)]
pub struct Meter {
    /// For each core: how long it worked, and how long it was there at all.
    last: Vec<(u64, u64)>,
}

impl Meter {
    /// How busy each core was since the last call, and the memory. The rest stays empty.
    pub fn measure(&mut self) -> Health {
        let now = cores(&fs::read_to_string("/proc/stat").unwrap_or_default());
        let busy = |(i, &(busy, all)): (usize, &(u64, u64))| {
            let (before, all_before) = self.last.get(i).copied().unwrap_or((0, 0));
            let passed = all.saturating_sub(all_before).max(1);
            (busy.saturating_sub(before) as f32 / passed as f32).clamp(0.0, 1.0)
        };
        let cores = now.iter().enumerate().map(busy).collect();
        self.last = now;
        Health {
            cores,
            memory: memory(&fs::read_to_string("/proc/meminfo").unwrap_or_default()),
            ..Health::default()
        }
    }
}

fn cores(stat: &str) -> Vec<(u64, u64)> {
    let lines = stat.lines().filter(|line| {
        let core = line.strip_prefix("cpu");
        core.is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
    });
    lines
        .map(|line| {
            let times = line.split_whitespace().skip(1).take(8);
            let times: Vec<u64> = times.map(|time| time.parse().unwrap_or(0)).collect();
            let all = times.iter().sum();
            // Idle, and idle because it waits for storage.
            let idle: u64 = times.iter().skip(3).take(2).sum();
            (all - idle, all)
        })
        .collect()
}

/// Used and all, in gigabytes.
fn memory(info: &str) -> Option<(f32, f32)> {
    let line = |name: &str| -> Option<f32> {
        let line = info.lines().find_map(|line| line.strip_prefix(name))?;
        let kilobytes: f32 = line.split_whitespace().next()?.parse().ok()?;
        Some(kilobytes / 1024.0 / 1024.0)
    };
    let all = line("MemTotal:")?;
    Some((all - line("MemAvailable:")?, all))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_from_the_kernel() {
        let stat = "cpu  9 9 9 9 9 9 9 0 0 0\ncpu0 10 0 5 80 5 0 0 0 0 0\ncpu1 1 1 1 1 1 1 1 1 5 5\nintr 5\n";
        assert_eq!(cores(stat), [(15, 100), (6, 8)]);
        let info = "MemTotal:       16777216 kB\nMemFree: 1 kB\nMemAvailable:   12582912 kB\n";
        assert_eq!(memory(info), Some((4.0, 16.0)));
        assert_eq!(memory(""), None);
    }
}
