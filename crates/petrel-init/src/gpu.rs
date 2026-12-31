// SPDX-License-Identifier: GPL-3.0-or-later
//! Keeps the GPU within the speed that Android gives it on this phone.
//!
//! The driver does not know the chip's speed grade, because PetrelOS leaves the fuse driver out. It
//! could then offer one step more than this chip is made for. The GPU stays off until a program
//! opens its device, so the limit is in place before it can run.

use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

/// The highest frequency in Android on this phone, in hertz.
const FASTEST: u64 = 1_100_000_000;

pub fn limit() -> io::Result<String> {
    let driver = Path::new("/sys/class/kgsl/kgsl-3d0");
    let device = Path::new("/dev/kgsl-3d0");
    let start = Instant::now();
    while !(driver.join("max_pwrlevel").exists() && device.exists()) {
        if start.elapsed() > Duration::from_secs(10) {
            // It may still come, but then nobody would have limited it.
            return Err(io::Error::other(
                "the GPU's driver did not start; do not use the GPU",
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    limit_in(driver).map_err(|error| {
        // Without its device, no program can switch the GPU on.
        let blocked = match fs::remove_file(device) {
            Ok(()) => "the GPU is blocked".to_owned(),
            Err(error) => format!("AND IT COULD NOT BE BLOCKED ({error}); do not use the GPU"),
        };
        io::Error::other(format!("GPU speed limit: {error}; {blocked}"))
    })
}

/// Sets the fastest step that programs and the driver itself may choose. Steps count from 0, the
/// fastest one. `max_gpuclk` would be another way, but the driver ignores it while its governor is
/// off, and does not say so.
fn limit_in(driver: &Path) -> io::Result<String> {
    let text = fs::read_to_string(driver.join("gpu_available_frequencies"))?;
    let steps: Vec<u64> = text
        .split_whitespace()
        .map(|step| step.parse().map_err(io::Error::other))
        .collect::<io::Result<_>>()?;
    if !steps.is_sorted_by(|a, b| a >= b) {
        return Err(io::Error::other(format!("unexpected order: {text}")));
    }
    let wanted = steps
        .iter()
        .position(|&step| (1..=FASTEST).contains(&step))
        .ok_or_else(|| io::Error::other(format!("no step is slow enough: {text}")))?;
    let file = driver.join("max_pwrlevel");
    fs::write(&file, wanted.to_string())?;
    let set = fs::read_to_string(&file)?;
    if set.trim() != wanted.to_string() {
        return Err(io::Error::other(format!(
            "asked for step {wanted}, got {}",
            set.trim()
        )));
    }
    Ok(format!(
        "GPU: at most {} MHz, the driver offers {}",
        steps[wanted] / 1_000_000,
        steps[0] / 1_000_000
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(name: &str, steps: &str) -> (io::Result<String>, String) {
        let dir = std::env::temp_dir().join(format!("petrel-gpu-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("gpu_available_frequencies"), steps).unwrap();
        fs::write(dir.join("max_pwrlevel"), "0\n").unwrap();
        let result = limit_in(&dir);
        let level = fs::read_to_string(dir.join("max_pwrlevel")).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        (result, level)
    }

    #[test]
    fn leaves_out_what_is_too_fast() {
        let (result, level) = with("fast", "1200000000 1100000000 1050000000 160000000 \n");
        assert_eq!(
            (result.unwrap().as_str(), level.as_str()),
            ("GPU: at most 1100 MHz, the driver offers 1200", "1")
        );
        let (result, level) = with("fine", "1100000000 1050000000 \n");
        assert_eq!(
            (result.unwrap().as_str(), level.as_str()),
            ("GPU: at most 1100 MHz, the driver offers 1100", "0")
        );
    }

    #[test]
    fn refuses_what_it_does_not_understand() {
        for steps in [
            "",
            "0",
            "1200000000",
            "160000000 1200000000",
            "1100000000 x",
        ] {
            let (result, level) = with("odd", steps);
            assert!(result.is_err(), "{steps:?}");
            assert_eq!(level, "0\n");
        }
    }
}
