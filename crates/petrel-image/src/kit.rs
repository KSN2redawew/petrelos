// SPDX-License-Identifier: GPL-3.0-or-later
//! Makes an image for the phone on the cable. The kernel, the drivers and our programs come from the
//! kit beside this program. The firmware comes from the phone itself, because nobody may pass it on.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

use crate::cpio::Entry;
use crate::phone::{self, Adb, Want};
use crate::{Parts, SYSTEM, collect, make};

/// Without these nothing can be drawn.
const GPU: &[Want] = &[Want {
    from: "/vendor/firmware",
    names: "gen70900_sqe.fw gmu_gen70900.bin gen70900_zap.mbn gen70900_aqe.fw",
    to: "",
    must: &[
        "gen70900_sqe.fw",
        "gmu_gen70900.bin",
        "gen70900_zap.mbn",
        "gen70900_aqe.fw",
    ],
}];

/// A part that an image can do without.
struct Extra {
    name: &'static str,
    /// Its drivers are in `modules-NAME.txt`, and the start file gets `extra NAME`.
    group: &'static str,
    files: &'static [Want],
}

const EXTRAS: [Extra; 3] = [
    Extra {
        name: "Battery level",
        group: "battery",
        files: &[Want {
            from: "/vendor/firmware_mnt/image",
            names: "adsp.mdt adsp.b* adsp_dtb.mdt adsp_dtb.b*",
            to: "",
            must: &["adsp.mdt", "adsp.b00", "adsp_dtb.mdt", "adsp_dtb.b00"],
        }],
    },
    Extra {
        name: "Wi-Fi",
        group: "wifi",
        files: &[
            Want {
                from: "/vendor/firmware_mnt/image/kiwi",
                names: "amss20.bin phy_ucode20.elf qdss_trace_config_v2.cfg Data20.msc",
                to: "kiwi/",
                must: &["amss20.bin", "phy_ucode20.elf", "qdss_trace_config_v2.cfg"],
            },
            Want {
                from: "/odm/etc/wifi/kiwi",
                names: "bdwlan.* regdb.bin",
                to: "kiwi/",
                must: &["bdwlan.elf", "regdb.bin"],
            },
            Want {
                from: "/vendor/etc/wifi/kiwi_v2",
                names: "WCNSS_qcom_cfg.ini",
                to: "wlan/",
                must: &["WCNSS_qcom_cfg.ini"],
            },
        ],
    },
    Extra {
        name: "Bluetooth",
        group: "bluetooth",
        files: &[Want {
            from: "/vendor/bt_firmware/image",
            names: "hmtbt* hmtnv*",
            to: "bt/",
            must: &["hmtbtfw20.tlv", "hmtnv20.bin"],
        }],
    },
];

pub fn mine(options: &BTreeMap<String, String>) -> Result<()> {
    let program = std::env::current_exe()?;
    let here = program.parent().context("no folder")?;
    let kit = options.get("kit").map_or(here.join("kit"), PathBuf::from);
    let text = |name: &str| {
        let path = kit.join(name);
        fs::read_to_string(&path).with_context(|| {
            let path = path.display();
            format!("cannot read {path}. Unpack the whole kit, and run the program from there")
        })
    };
    let mut modules = text("modules-phone.txt")?;
    let mut start = text("start-phone.txt")?;
    let deny = text("modules-deny.txt")?;

    let beside = here.join(format!("adb{}", std::env::consts::EXE_SUFFIX));
    let adb = match options.get("adb") {
        Some(adb) => adb.clone(),
        None if beside.exists() => beside.to_string_lossy().into_owned(),
        None => "adb".to_owned(),
    };
    println!(
        "Looking for the phone. It is only read: nothing on it changes, and it does not restart."
    );
    let mut phone = Adb(adb);
    phone.check()?;
    println!("Copying the graphics firmware");
    let mut firmware = phone::copy(&mut phone, GPU)?;
    let (mut with, mut without) = (Vec::new(), Vec::new());
    for extra in EXTRAS {
        println!("Copying the firmware for: {}", extra.name);
        match phone::copy(&mut phone, extra.files) {
            Ok(mut files) => {
                if extra.group == "wifi" {
                    enable_11d(&mut files);
                }
                firmware.extend(files);
                modules += &format!("\n{}", text(&format!("modules-{}.txt", extra.group))?);
                start += &format!("\nextra {}", extra.group);
                with.push(extra);
            }
            Err(why) => without.push((extra, why)),
        }
    }
    start += "\n";

    let mut cmdline = "petrel.failsafe=180".to_owned();
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let (clock, zone) = phone::clock(&mut phone, now.cast_signed());
    for (name, value) in [("clock", clock), ("zone", zone)] {
        if let Some(value) = value {
            cmdline += &format!(" petrel.{name}={value}");
        }
    }
    cmdline += " op13_hold_reboot=0 op13_deadline=0";

    let mut system = Vec::new();
    collect(&kit.join("system"), SYSTEM, &mut system)?;
    let apps = apps(&here.join("apps"))?;
    system.extend(place(firmware));
    system.extend(
        (apps.iter())
            .map(|(name, data)| Entry::file(&format!("{SYSTEM}/{name}"), 0o644, data.clone())),
    );

    println!("Making the image");
    let bytes = |name: &str| {
        fs::read(kit.join(name)).with_context(|| format!("cannot read {name} of the kit"))
    };
    let battery = with.iter().any(|extra| extra.group == "battery");
    let made = make(Parts {
        kernel: bytes("Image")?,
        init: bytes("petrel-init")?,
        modules: &modules,
        deny: &deny,
        // The way to the audio processor, which looks after the battery.
        allow: battery.then_some("smp2p"),
        system: Some((system, start)),
        cmdline: &cmdline,
    })?;
    let out = options
        .get("out")
        .map_or(here.join("petrelos.img"), PathBuf::from);
    fs::write(&out, &made.image).with_context(|| format!("cannot write {}", out.display()))?;

    println!("\nDone: {}", out.display());
    for extra in &with {
        println!("  {}: in it", extra.name);
    }
    for (extra, why) in &without {
        println!("  {}: NOT in it, because {why:#}", extra.name);
    }
    for (name, _) in &apps {
        println!("  {name}: in Downloads");
    }
    println!("{}", NEXT.replace("IMAGE", &out.display().to_string()));
    Ok(())
}

const NEXT: &str = "
This image has your phone's firmware in it. It is for your phone only: do not share it.

To start it (the bootloader must be unlocked already):
  adb reboot bootloader
  fastboot boot \"IMAGE\"
Only \"fastboot boot\". Never flash it.

To get back to Android, restart the phone. If it hangs, hold Power and Volume Up until the logo
comes back. Everything you do in PetrelOS is gone then.";

/// Firmware with the folders it needs.
fn place(files: Vec<(String, Vec<u8>)>) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    for (name, data) in files {
        if let Some((folder, _)) = name.rsplit_once('/') {
            let folder = format!("{SYSTEM}/{folder}");
            if entries.iter().all(|entry| entry.name != folder) {
                entries.push(Entry::dir(&folder));
            }
        }
        entries.push(Entry::file(&format!("{SYSTEM}/{name}"), 0o644, data));
    }
    entries
}

fn enable_11d(files: &mut [(String, Vec<u8>)]) {
    const CONFIG: &str = "wlan/WCNSS_qcom_cfg.ini";
    const OFF: &str = "g11dSupportEnabled=0";
    const ON: &str = "g11dSupportEnabled=1";
    for (name, bytes) in files.iter_mut() {
        if name != CONFIG {
            continue;
        }
        if let Ok(text) = std::str::from_utf8(bytes)
            && text.contains(OFF)
        {
            *bytes = text.replace(OFF, ON).into_bytes();
        }
    }
}

/// Android apps that somebody put beside the program.
fn apps(folder: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    let mut apps = Vec::new();
    for file in folder.read_dir().into_iter().flatten() {
        let path = file?.path();
        let name = path.file_name().and_then(|name| name.to_str());
        if let Some(name) = name
            && path
                .extension()
                .is_some_and(|end| end.eq_ignore_ascii_case("apk"))
        {
            let data = fs::read(&path).with_context(|| format!("cannot read {name}"))?;
            let stem = &name[..name.len() - 4];
            apps.push((format!("{stem}.apk"), data));
        }
    }
    apps.sort();
    Ok(apps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firmware_folders_come_before_their_files() {
        let files = [("a", 1), ("kiwi/b", 2), ("kiwi/c", 3), ("bt/d", 4)];
        let files = files.map(|(name, byte)| (name.to_owned(), vec![byte]));
        let names: Vec<_> = place(files.into()).into_iter().map(|e| e.name).collect();
        let short: Vec<_> = (names.iter())
            .map(|name| name.strip_prefix("petrel/system/").unwrap())
            .collect();
        assert_eq!(short, ["a", "kiwi", "kiwi/b", "kiwi/c", "bt", "bt/d"]);
    }

    #[test]
    fn every_extra_has_its_drivers() {
        let boot = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../boot");
        for extra in EXTRAS {
            let list = fs::read_to_string(boot.join(format!("modules-{}.txt", extra.group)));
            assert!(list.unwrap().contains(&format!("\n[{}]\n", extra.group)));
        }
    }

    #[test]
    fn wifi_enables_11d_for_5ghz() {
        let mut files = vec![(
            "wlan/WCNSS_qcom_cfg.ini".to_owned(),
            b"gDot11Mode=0\ng11dSupportEnabled=0\nEND\n".to_vec(),
        )];
        enable_11d(&mut files);
        assert_eq!(
            files[0].1,
            b"gDot11Mode=0\ng11dSupportEnabled=1\nEND\n".to_vec()
        );
    }
}
