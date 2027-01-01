// SPDX-License-Identifier: GPL-3.0-or-later
//! What is asked of a phone that runs Android and is on the cable. Nothing here changes it: the
//! commands only read, and nothing restarts.

use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail, ensure};

use crate::tar;

/// Somebody who runs a command on the phone as root and returns what it prints.
pub trait Ask {
    fn ask(&mut self, command: &str) -> Result<Vec<u8>>;

    fn line(&mut self, command: &str) -> Result<String> {
        let answer = self.ask(command)?;
        Ok(String::from_utf8_lossy(&answer)
            .trim_matches(['\0', '\r', '\n', ' '])
            .to_owned())
    }
}

pub struct Adb(pub String);

impl Adb {
    fn run(&self, arguments: &[&str]) -> Result<std::process::Output> {
        Command::new(&self.0)
            .args(arguments)
            .stdin(Stdio::null())
            .output()
            .with_context(|| {
                format!(
                    "cannot run {}. Install Android's platform-tools, or put them beside this program",
                    self.0
                )
            })
    }

    /// Whether the right kind of phone is there, and lets us read.
    pub fn check(&mut self) -> Result<()> {
        let state = self.run(&["get-state"])?;
        if String::from_utf8_lossy(&state.stdout).trim() != "device" {
            let why = String::from_utf8_lossy(&state.stderr).into_owned();
            if why.contains("unauthorized") {
                bail!("the phone does not trust this PC yet: unlock it and allow USB debugging");
            } else if why.contains("more than one") {
                bail!("there is more than one device: leave only the phone connected");
            }
            bail!("no phone: connect it with Android running, and USB debugging switched on");
        }
        check(self)
    }
}

impl Ask for Adb {
    fn ask(&mut self, command: &str) -> Result<Vec<u8>> {
        debug_assert!(!command.contains('\''));
        let output = self.run(&["exec-out", &format!("su -c '{command}'")])?;
        ensure!(output.status.success(), "the phone did not answer");
        Ok(output.stdout)
    }
}

fn check(phone: &mut impl Ask) -> Result<()> {
    let user = phone.line("id -u")?;
    ensure!(
        user == "0",
        "no root: allow it for the shell in your root manager, and try again"
    );
    // The same for all regions and all ROMs.
    let model = phone.line("cat /proc/device-tree/model")?;
    ensure!(
        model.split([',', ' ']).any(|word| word == "giulia"),
        "this is not a OnePlus Ace 5 / 13R, and PetrelOS works on no other phone. It is: {model:?}"
    );
    Ok(())
}

/// Files of one folder of the phone.
pub struct Want {
    pub from: &'static str,
    /// As the phone's shell understands them.
    pub names: &'static str,
    /// The folder they go to, which ends with "/" if there is one.
    pub to: &'static str,
    /// These must be among them.
    pub must: &'static [&'static str],
}

/// Files of the phone's firmware, with the names that they have in PetrelOS.
pub fn copy(phone: &mut impl Ask, wants: &[Want]) -> Result<Vec<(String, Vec<u8>)>> {
    let mut all = Vec::new();
    for want in wants {
        let Want { from, names, .. } = want;
        let archive = phone.ask(&format!(
            "cd {from} && tar -chf - {names} 2>/dev/null; true"
        ))?;
        // What is missing is found below.
        let files = tar::read(&archive).with_context(|| format!("cannot copy from {from}"))?;
        for must in want.must {
            ensure!(
                files
                    .iter()
                    .any(|(name, data)| name == must && !data.is_empty()),
                "{from} has no {must}"
            );
        }
        let placed = files.into_iter();
        all.extend(placed.map(|(name, data)| (format!("{}{name}", want.to), data)));
    }
    Ok(all)
}

/// How far the phone's clock is behind the real time in seconds, and the local time's distance from
/// UTC in minutes. What cannot be found out is left out.
pub fn clock(phone: &mut impl Ask, now: i64) -> (Option<i64>, Option<i64>) {
    let counted = phone.line("cat /sys/class/rtc/rtc0/since_epoch").ok();
    let counted = counted.and_then(|text| text.parse::<i64>().ok());
    let zone = phone.line("date +%z").ok().and_then(|text| minutes(&text));
    (counted.map(|counted| now - counted), zone)
}

/// "+0530" is 330.
fn minutes(zone: &str) -> Option<i64> {
    let (sign, digits) = match zone.split_at_checked(1)? {
        ("+", digits) => (1, digits),
        ("-", digits) => (-1, digits),
        _ => return None,
    };
    let number = digits.parse::<u32>().ok().filter(|_| digits.len() == 4)?;
    Some(sign * i64::from(number / 100 * 60 + number % 100))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tar::tests::entry;

    struct Fake(Vec<(&'static str, Vec<u8>)>);

    impl Ask for Fake {
        fn ask(&mut self, command: &str) -> Result<Vec<u8>> {
            let found = self.0.iter().find(|(of, _)| command.starts_with(of));
            Ok(found.context("no answer")?.1.clone())
        }
    }

    #[test]
    fn only_a_oneplus_ace5_with_root() {
        let phone = |user: &str, model: &str| {
            Fake(vec![
                ("id -u", user.into()),
                ("cat /proc/device-tree/model", model.into()),
            ])
        };
        let right = "Qualcomm Technologies, Inc. Pineapple MTP,giulia\0";
        check(&mut phone("0\n", right)).unwrap();
        assert!(check(&mut phone("2000\n", right)).is_err());
        for wrong in [
            "Qualcomm Technologies, Inc. Pineapple MTP,other\0",
            "",
            "giulian",
        ] {
            assert!(check(&mut phone("0\n", wrong)).is_err(), "{wrong}");
        }
    }

    #[test]
    fn firmware_gets_its_place_and_must_be_complete() {
        let archive = [&entry("a.bin", b'0', b"one")[..], &[0; 1024]].concat();
        let mut phone = Fake(vec![("cd /x && tar", archive)]);
        let want = |must| Want {
            from: "/x",
            names: "*",
            to: "kiwi/",
            must,
        };
        let files = copy(&mut phone, &[want(&["a.bin"])]).unwrap();
        assert_eq!(files, [("kiwi/a.bin".to_owned(), b"one".to_vec())]);
        assert!(copy(&mut phone, &[want(&["b.bin"])]).is_err());
    }

    #[test]
    fn clocks_and_zones() {
        let mut phone = Fake(vec![
            ("cat /sys/class/rtc", b"1000\n".to_vec()),
            ("date", b"-0330\n".to_vec()),
        ]);
        assert_eq!(clock(&mut phone, 5000), (Some(4000), Some(-210)));
        assert_eq!(clock(&mut Fake(Vec::new()), 5000), (None, None));
        assert_eq!(minutes("+0530"), Some(330));
        for wrong in ["", "0530", "+53", "+ab00", "é"] {
            assert_eq!(minutes(wrong), None, "{wrong:?}");
        }
    }
}
