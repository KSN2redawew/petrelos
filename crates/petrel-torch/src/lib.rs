// SPDX-License-Identifier: GPL-3.0-or-later
//! The light next to the camera, as a torch.
//!
//! The driver has no time limit for it and leaves it on when the program dies or the phone
//! restarts: whoever restarts the phone must drop the `Torch` first.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Two of the four lights. They are the ones behind `SWITCH`.
const LIGHTS: [&str; 2] = ["led:torch_0", "led:torch_3"];
const SWITCH: &str = "led:switch_0";
/// For each light, in milliamperes. The driver allows 500, but it cannot ask for the battery's state
/// in PetrelOS, so this stays far below.
const CURRENT: &str = "40";

/// The torch. Dropping it switches it off.
pub struct Torch {
    leds: PathBuf,
    on: bool,
}

impl Torch {
    /// Fails if the driver is not there. The torch is off afterwards.
    pub fn open() -> io::Result<Self> {
        Self::open_in(Path::new("/sys/class/leds"))
    }

    fn open_in(leds: &Path) -> io::Result<Self> {
        let mut torch = Self {
            leds: leds.to_owned(),
            on: false,
        };
        // A program that died may have left it on.
        torch.set(false)?;
        Ok(torch)
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    pub fn set(&mut self, on: bool) -> io::Result<()> {
        if on {
            self.on = true;
            // The lights only shine once their switch is on.
            let result = LIGHTS
                .iter()
                .try_for_each(|light| self.write(light, CURRENT))
                .and_then(|()| self.write(SWITCH, "1"));
            if result.is_err() {
                let _ = self.set(false);
            }
            return result;
        }
        // Every one is tried, even if another fails.
        let results = [SWITCH, LIGHTS[0], LIGHTS[1]].map(|led| self.write(led, "0"));
        results.into_iter().collect::<io::Result<()>>()?;
        self.on = false;
        Ok(())
    }

    fn write(&self, led: &str, value: &str) -> io::Result<()> {
        // Never makes a file: in /sys it is there or not.
        let file = self.leds.join(led).join("brightness");
        let mut file = fs::OpenOptions::new().write(true).open(file)?;
        io::Write::write_all(&mut file, value.as_bytes())
    }
}

impl Drop for Torch {
    fn drop(&mut self) {
        if self.on {
            let _ = self.set(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Leds(PathBuf);

    impl Leds {
        fn new(name: &str, leds: &[&str]) -> Self {
            let name = format!("petrel-torch-{name}-{}", std::process::id());
            let root = std::env::temp_dir().join(name);
            for led in leds {
                fs::create_dir_all(root.join(led)).unwrap();
                fs::write(root.join(led).join("brightness"), "7").unwrap();
            }
            Self(root)
        }

        /// The files are written from the start and never cut, so only the first digits count.
        fn first(&self, led: &str) -> char {
            let text = fs::read_to_string(self.0.join(led).join("brightness")).unwrap();
            text.chars().next().unwrap()
        }

        fn all(&self) -> [char; 3] {
            [LIGHTS[0], LIGHTS[1], SWITCH].map(|led| self.first(led))
        }
    }

    impl Drop for Leds {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn goes_on_and_off() {
        let leds = Leds::new("works", &[LIGHTS[0], LIGHTS[1], SWITCH]);
        let mut torch = Torch::open_in(&leds.0).unwrap();
        assert_eq!((leds.all(), torch.is_on()), (['0', '0', '0'], false));
        torch.set(true).unwrap();
        assert_eq!((leds.all(), torch.is_on()), (['4', '4', '1'], true));
        torch.set(false).unwrap();
        assert_eq!((leds.all(), torch.is_on()), (['0', '0', '0'], false));
        torch.set(true).unwrap();
        drop(torch);
        assert_eq!(leds.all(), ['0', '0', '0']);
    }

    #[test]
    fn needs_all_its_parts() {
        let leds = Leds::new("none", &[]);
        assert!(Torch::open_in(&leds.0).is_err());
        let leds = Leds::new("part", &LIGHTS);
        assert!(Torch::open_in(&leds.0).is_err());
        assert_eq!(leds.first(LIGHTS[0]), '0');
    }

    #[test]
    fn a_half_way_start_is_undone() {
        let leds = Leds::new("half", &[LIGHTS[0], LIGHTS[1], SWITCH]);
        let mut torch = Torch::open_in(&leds.0).unwrap();
        fs::remove_dir_all(leds.0.join(SWITCH)).unwrap();
        assert!(torch.set(true).is_err());
        assert_eq!(leds.first(LIGHTS[0]), '0');
        assert_eq!(leds.first(LIGHTS[1]), '0');
        assert!(torch.is_on(), "nobody knows, so it is tried again");
    }
}
