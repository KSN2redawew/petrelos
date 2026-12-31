// SPDX-License-Identifier: GPL-3.0-or-later
//! The boot image's own ramdisk, for files that do not fit into the kernel's built-in one.
//!
//! The bootloader puts it behind the phone's ramdisks, and the kernel unpacks them all in one go.
//! Those are LZ4 in its legacy format, which has no end mark: whatever follows has to be the same.

use std::{fs, path::Path};

use anyhow::{Context, Result, bail};

use crate::cpio::{self, Entry};

const MAGIC: [u8; 4] = 0x184c_2102_u32.to_le_bytes();
const BLOCK: usize = 8 << 20;

/// Everything in a folder, at the same place on the phone.
pub fn pack(folder: &Path) -> Result<Vec<u8>> {
    let mut entries = Vec::new();
    collect(folder, "", &mut entries)?;
    if entries.is_empty() {
        bail!("{} is empty", folder.display());
    }
    compress(&cpio::write(&entries)?)
}

fn collect(folder: &Path, inside: &str, entries: &mut Vec<Entry>) -> Result<()> {
    let mut files: Vec<_> = fs::read_dir(folder)
        .with_context(|| format!("cannot read {}", folder.display()))?
        .collect::<Result<_, _>>()?;
    files.sort_by_key(fs::DirEntry::file_name);
    for file in files {
        let name = file.file_name().into_string().ok().context("file name")?;
        let name = format!("{inside}{name}");
        let kind = file.file_type()?;
        if kind.is_dir() {
            entries.push(Entry::dir(&name));
            collect(&file.path(), &format!("{name}/"), entries)?;
        } else if kind.is_file() {
            let data = fs::read(file.path()).with_context(|| format!("cannot read {name}"))?;
            entries.push(Entry::file(&name, 0o644, data));
        } else {
            bail!("{name} is neither a file nor a folder");
        }
    }
    Ok(())
}

fn compress(archive: &[u8]) -> Result<Vec<u8>> {
    let mut out = MAGIC.to_vec();
    for block in archive.chunks(BLOCK) {
        let packed = lz4_flex::block::compress(block);
        out.extend_from_slice(&u32::try_from(packed.len())?.to_le_bytes());
        out.extend_from_slice(&packed);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_come_back() {
        let archive: Vec<u8> = (0..BLOCK + 5000).map(|at| (at / 7 % 251) as u8).collect();
        let packed = compress(&archive).unwrap();
        let mut rest = packed.strip_prefix(&MAGIC).unwrap();
        let mut back = Vec::new();
        while let Some((size, after)) = rest.split_first_chunk() {
            let (block, after) = after.split_at(u32::from_le_bytes(*size) as usize);
            back.extend(lz4_flex::block::decompress(block, BLOCK).unwrap());
            rest = after;
        }
        assert_eq!(back, archive);
    }

    #[test]
    fn nothing_is_left_out_in_silence() {
        assert!(pack(Path::new("/nowhere")).is_err());
    }
}
