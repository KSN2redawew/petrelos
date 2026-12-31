// SPDX-License-Identifier: GPL-3.0-or-later
//! Puts PetrelOS into a prebuilt kernel and packs an image for `fastboot boot`.

mod cpio;
mod kernel;
mod modules;
mod ramdisk;
mod rename;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

use cpio::Entry;

const USAGE: &str = "\
usage:
  petrel-image inspect --kernel Image
  petrel-image empty --kernel Image --drop FILE --out Image
  petrel-image build --kernel Image --init petrel-init --modules LIST --deny LIST --out boot.img
                     [--cmdline TEXT] [--kernel-out Image] [--system DIR --start FILE]
                     [--allow MODULE] [--ramdisk DIR]

inspect  shows the module layer built into the kernel
empty    takes one file out of that layer, which leaves its place as room
build    replaces it with PetrelOS and packs a boot image (header v4, no patch level, no signature).
         With --system and --start it brings programs and starts them by itself. --allow lifts one
         rule that the deny list marks for this. --ramdisk takes a folder of files that do not fit into
         the kernel: they go into the image's own ramdisk, at the same places";

const LAYER_MODULES: &str = "lib/modules/";
/// Where the modules go. Not /lib/modules: the phone's own ramdisk has the stock kernel's there.
const MODULES: &str = "petrel/modules/";

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_default();
    let mut options = BTreeMap::new();
    while let Some(flag) = args.next() {
        let name = flag
            .strip_prefix("--")
            .with_context(|| format!("unexpected argument {flag}\n{USAGE}"))?;
        let value = args
            .next()
            .with_context(|| format!("--{name} needs a value\n{USAGE}"))?;
        options.insert(name.to_owned(), value);
    }
    match command.as_str() {
        "inspect" => inspect(&options),
        "build" => build(&options),
        "empty" => empty(&options),
        _ => bail!("{USAGE}"),
    }
}

fn required<'a>(options: &'a BTreeMap<String, String>, name: &str) -> Result<&'a str> {
    options
        .get(name)
        .map(String::as_str)
        .with_context(|| format!("--{name} is missing\n{USAGE}"))
}

fn read(path: &str) -> Result<Vec<u8>> {
    fs::read(path).with_context(|| format!("cannot read {path}"))
}

fn inspect(options: &BTreeMap<String, String>) -> Result<()> {
    let image = read(required(options, "kernel")?)?;
    let layer = kernel::find_layer(&image)?;
    let archive = kernel::unpack_layer(&image, layer)?;
    println!(
        "initramfs at {:#x}: {} bytes compressed, {} unpacked",
        layer.offset,
        layer.size,
        archive.len()
    );
    for entry in cpio::read(&archive)? {
        println!("{:06o} {:>9} {}", entry.mode, entry.data.len(), entry.name);
    }
    Ok(())
}

fn empty(options: &BTreeMap<String, String>) -> Result<()> {
    let mut image = read(required(options, "kernel")?)?;
    let drop = required(options, "drop")?;
    let layer = kernel::find_layer(&image)?;
    let mut entries = cpio::read(&kernel::unpack_layer(&image, layer)?)?;
    let before = entries.len();
    entries.retain(|entry| entry.name != drop);
    ensure!(entries.len() + 1 == before, "the layer has no {drop}");
    let packed = kernel::replace_layer(&mut image, layer, &cpio::write(&entries)?)?;
    let out = required(options, "out")?;
    fs::write(out, &image).with_context(|| format!("cannot write {out}"))?;
    println!("{out}: the layer takes {packed} of {} bytes", layer.room());
    Ok(())
}

fn build(options: &BTreeMap<String, String>) -> Result<()> {
    let mut image = read(required(options, "kernel")?)?;
    let init = read(required(options, "init")?)?;
    check_init(&init)?;
    let wanted = String::from_utf8(read(required(options, "modules")?)?)?;
    let deny = String::from_utf8(read(required(options, "deny")?)?)?;
    let deny = modules::DenyList::parse(&deny, options.get("allow").map(String::as_str))?;
    let out = PathBuf::from(required(options, "out")?);
    let cmdline = options.get("cmdline").map_or("", String::as_str);

    let layer = kernel::find_layer(&image)?;
    let mut old: BTreeMap<String, Vec<u8>> = cpio::read(&kernel::unpack_layer(&image, layer)?)?
        .into_iter()
        .filter_map(|entry| {
            let name = entry.name.strip_prefix(LAYER_MODULES)?.to_owned();
            Some((name, entry.data))
        })
        .collect();
    let text = |name: &str| -> Result<String> {
        let data = old
            .get(name)
            .with_context(|| format!("the kernel's layer has no {name}"))?;
        Ok(String::from_utf8(data.clone())?)
    };
    let available = modules::Available::new(
        old.keys().filter(|name| name.ends_with(".ko")).cloned(),
        &text("modules.dep")?,
        &text("modules.softdep")?,
        &text("modules.load")?,
        &text("k618_batch.load")?,
    );
    let module_options = text("modules.options")?;
    let groups = modules::groups(&wanted)?;
    let mut renames = modules::renames(&wanted)?;
    let mut idle = modules::idle(&wanted);

    let mut entries = vec![
        Entry::dir("dev"),
        // The kernel opens the console before init runs, when nothing has filled /dev yet.
        Entry::char_device("dev/console", 0o600, 5, 1),
        Entry::char_device("dev/null", 0o666, 1, 3),
        Entry::file("init", 0o755, init),
        Entry::dir("petrel"),
        Entry::dir(MODULES.trim_end_matches('/')),
    ];
    if let Some(folder) = options.get("system") {
        entries.push(Entry::dir("petrel/system"));
        let mut files: Vec<_> = fs::read_dir(folder)
            .with_context(|| format!("cannot read {folder}"))?
            .collect::<Result<_, _>>()?;
        files.sort_by_key(|file| file.file_name());
        for file in files {
            let name = file.file_name().into_string().ok().context("file name")?;
            let data = fs::read(file.path()).with_context(|| format!("cannot read {name}"))?;
            entries.push(Entry::file(&format!("petrel/system/{name}"), 0o755, data));
        }
        let steps = read(required(options, "start")?)?;
        entries.push(Entry::file("petrel/start", 0o644, steps));
    }
    deny.check(&available)?;
    let mut done = BTreeSet::new();
    for (group, chosen) in &groups {
        let mut load = String::new();
        for line in modules::marked(&wanted, group) {
            // petrel-init does this before it loads anything of the group.
            writeln!(load, "{line}")?;
        }
        for module in available.select(chosen, &deny)? {
            if done.contains(&module) {
                continue; // an earlier group has it
            }
            let file = &available.files[&module];
            let mut data = old.remove(file).context("module listed twice")?;
            for rename in renames.extract_if(.., |rename| rename.module == module) {
                rename.apply(&mut data)?;
                println!("{file}: changed ({rename}), signature removed");
            }
            entries.push(Entry::file(&format!("{MODULES}{file}"), 0o644, data));
            load += file;
            if idle.remove(&module) {
                // petrel-init keeps devices away from its drivers.
                load += " idle";
            }
            load.push('\n');
            done.insert(module);
        }
        let name = if group.is_empty() {
            format!("{MODULES}load")
        } else {
            format!("{MODULES}load.{group}")
        };
        entries.push(Entry::file(&name, 0o644, load.into_bytes()));
    }
    if let Some(rename) = renames.first() {
        bail!("{} is to be changed, but not in the image", rename.module);
    }
    if let Some(module) = idle.first() {
        bail!("{module} is to be idle, but not in the image");
    }
    entries.push(Entry::file(
        &format!("{MODULES}options"),
        0o644,
        module_options.into_bytes(),
    ));

    // Checked once more on the result itself: this list is what keeps the phone's data safe.
    for entry in &entries {
        ensure!(
            !(entry.name.ends_with(".ko") && deny.denies(&modules::canonical(&entry.name))),
            "{} is denied",
            entry.name
        );
    }

    let ramdisk = match options.get("ramdisk") {
        Some(folder) => ramdisk::pack(Path::new(folder))?,
        None => Vec::new(),
    };
    let archive = cpio::write(&entries)?;
    let packed = kernel::replace_layer(&mut image, layer, &archive)?;
    if let Some(path) = options.get("kernel-out") {
        fs::write(path, &image).with_context(|| format!("cannot write {path}"))?;
    }
    fs::write(&out, boot_image(&image, &ramdisk, cmdline)?)
        .with_context(|| format!("cannot write {}", out.display()))?;
    println!(
        "{}: {} modules, initramfs {} bytes compressed (room for {}), ramdisk {} bytes",
        out.display(),
        done.len(),
        packed,
        layer.room(),
        ramdisk.len()
    );
    Ok(())
}

/// A static AArch64 program: anything else would leave the phone without a working PID 1.
fn check_init(elf: &[u8]) -> Result<()> {
    ensure!(
        elf.get(..6) == Some(b"\x7fELF\x02\x01"),
        "init is not a 64-bit ELF file"
    );
    ensure!(
        elf.get(18..20) == Some(&183_u16.to_le_bytes()),
        "init is not an AArch64 program"
    );
    let number = |at: usize, len: usize| -> Result<usize> {
        let raw = elf.get(at..at + len).context("init is truncated")?;
        let mut bytes = [0; 8];
        bytes[..len].copy_from_slice(raw);
        Ok(usize::try_from(u64::from_le_bytes(bytes))?)
    };
    let (table, size, count) = (number(32, 8)?, number(54, 2)?, number(56, 2)?);
    for index in 0..count {
        const PT_INTERP: usize = 3;
        ensure!(
            number(table + index * size, 4)? != PT_INTERP,
            "init is dynamically linked"
        );
    }
    Ok(())
}

/// Android boot image, header version 4. OS version and patch level stay 0: a patch level newer
/// than the ROM's would move the phone's keystore forward (docs/safety.md).
fn boot_image(kernel: &[u8], ramdisk: &[u8], cmdline: &str) -> Result<Vec<u8>> {
    const PAGE: usize = 4096;
    const HEADER_SIZE: u32 = 1584;
    const CMDLINE_SIZE: usize = 1536;

    ensure!(
        cmdline.len() < CMDLINE_SIZE,
        "the command line is longer than {CMDLINE_SIZE} bytes"
    );
    let mut out = Vec::with_capacity(kernel.len() + ramdisk.len() + 3 * PAGE);
    out.extend_from_slice(b"ANDROID!");
    for field in [
        u32::try_from(kernel.len())?,
        u32::try_from(ramdisk.len())?,
        0, // OS version and patch level
        HEADER_SIZE,
        0,
        0,
        0,
        0,
        4, // header version
    ] {
        out.extend_from_slice(&field.to_le_bytes());
    }
    out.extend_from_slice(cmdline.as_bytes());
    out.resize(HEADER_SIZE as usize, 0); // the last field, the signature size, is 0
    out.resize(PAGE, 0);
    for part in [kernel, ramdisk] {
        out.extend_from_slice(part);
        out.resize(out.len().next_multiple_of(PAGE), 0);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boot_image_layout() {
        let image = boot_image(&[9; 5000], &[], "petrel.failsafe=60").unwrap();
        assert_eq!(image.len(), 4096 * 3);
        assert_eq!(image[8..12], 5000_u32.to_le_bytes());
        assert_eq!(image[16..20], [0; 4], "no OS version or patch level");
        assert_eq!(image[40..44], 4_u32.to_le_bytes());
        assert_eq!(&image[44..62], b"petrel.failsafe=60");
        assert_eq!(image[4096..4096 + 5000], [9; 5000]);
        assert!(boot_image(&[], &[], &"x".repeat(1536)).is_err());

        let both = boot_image(&[9; 5000], &[7; 10], "").unwrap();
        assert_eq!(both.len(), 4096 * 4);
        assert_eq!(both[12..16], 10_u32.to_le_bytes());
        assert_eq!(
            both[4096 * 3..4096 * 3 + 11],
            [7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 0]
        );
    }

    #[test]
    fn init_must_be_a_static_aarch64_program() {
        let mut elf = vec![0; 120];
        elf[..6].copy_from_slice(b"\x7fELF\x02\x01");
        elf[18] = 183;
        elf[32] = 64; // program headers
        elf[54] = 56;
        elf[56] = 1;
        elf[64] = 1; // PT_LOAD
        check_init(&elf).unwrap();
        elf[64] = 3; // PT_INTERP
        assert!(check_init(&elf).is_err());
        elf[18] = 62;
        assert!(check_init(&elf).is_err());
        assert!(check_init(b"#!/bin/sh").is_err());
    }
}
