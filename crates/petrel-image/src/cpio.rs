// SPDX-License-Identifier: GPL-3.0-or-later
//! The "newc" cpio format the kernel unpacks its initramfs from.

use anyhow::{Context, Result, bail, ensure};

const MAGIC: &[u8] = b"070701";
const HEADER: usize = 110;
const TRAILER: &str = "TRAILER!!!";

pub const DIR: u32 = 0o040_000;
pub const FILE: u32 = 0o100_000;
pub const CHAR: u32 = 0o020_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub mode: u32,
    /// Device number, for device nodes only.
    pub rdev: (u32, u32),
    pub data: Vec<u8>,
}

impl Entry {
    pub fn dir(name: &str) -> Self {
        Self {
            name: name.into(),
            mode: DIR | 0o755,
            rdev: (0, 0),
            data: Vec::new(),
        }
    }

    pub fn file(name: &str, perm: u32, data: Vec<u8>) -> Self {
        Self {
            name: name.into(),
            mode: FILE | perm,
            rdev: (0, 0),
            data,
        }
    }

    pub fn char_device(name: &str, perm: u32, major: u32, minor: u32) -> Self {
        Self {
            name: name.into(),
            mode: CHAR | perm,
            rdev: (major, minor),
            data: Vec::new(),
        }
    }
}

fn padding(len: usize) -> usize {
    len.wrapping_neg() & 3
}

pub fn read(archive: &[u8]) -> Result<Vec<Entry>> {
    let mut entries = Vec::new();
    let mut at = 0;
    loop {
        let header = archive
            .get(at..at + HEADER)
            .context("cpio: truncated header")?;
        ensure!(&header[..6] == MAGIC, "cpio: bad magic at {at:#x}");
        let field = |index: usize| -> Result<u32> {
            let raw = &header[6 + index * 8..14 + index * 8];
            Ok(u32::from_str_radix(std::str::from_utf8(raw)?, 16)?)
        };
        let (mode, size, name_size) = (field(1)?, field(6)? as usize, field(11)? as usize);
        let name_at = at + HEADER;
        ensure!(name_size > 0, "cpio: empty name at {at:#x}");
        let name = archive
            .get(name_at..name_at + name_size - 1)
            .context("cpio: truncated name")?;
        let name = std::str::from_utf8(name)?.to_owned();
        if name == TRAILER {
            return Ok(entries);
        }
        let data_at = name_at + name_size + padding(HEADER + name_size);
        let data = archive
            .get(data_at..data_at + size)
            .with_context(|| format!("cpio: {name} is truncated"))?
            .to_vec();
        entries.push(Entry {
            name,
            mode,
            rdev: (field(9)?, field(10)?),
            data,
        });
        at = data_at + size + padding(size);
    }
}

pub fn write(entries: &[Entry]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        if entry.name.is_empty() || entry.name.starts_with('/') {
            bail!("cpio: bad entry name {:?}", entry.name);
        }
        // Inode numbers only have to be unique, so that nothing is taken for a hard link.
        append(&mut out, u32::try_from(index)? + 1, entry)?;
    }
    append(
        &mut out,
        0,
        &Entry {
            name: TRAILER.into(),
            mode: 0,
            rdev: (0, 0),
            data: Vec::new(),
        },
    )?;
    out.resize(out.len().next_multiple_of(512), 0);
    Ok(out)
}

fn append(out: &mut Vec<u8>, inode: u32, entry: &Entry) -> Result<()> {
    let links = if entry.mode & DIR != 0 { 2 } else { 1 };
    let name_size = entry.name.len() + 1;
    let fields = [
        inode,
        entry.mode,
        0, // uid
        0, // gid
        links,
        0, // mtime: fixed, so that builds are reproducible
        u32::try_from(entry.data.len())?,
        0,
        0,
        entry.rdev.0,
        entry.rdev.1,
        u32::try_from(name_size)?,
        0,
    ];
    out.extend_from_slice(MAGIC);
    for field in fields {
        out.extend_from_slice(format!("{field:08x}").as_bytes());
    }
    out.extend_from_slice(entry.name.as_bytes());
    out.push(0);
    out.resize(out.len() + padding(HEADER + name_size), 0);
    out.extend_from_slice(&entry.data);
    out.resize(out.len() + padding(entry.data.len()), 0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let entries = vec![
            Entry::dir("dev"),
            Entry::char_device("dev/null", 0o666, 1, 3),
            Entry::file("init", 0o755, b"12345".to_vec()),
            Entry::file("empty", 0o644, Vec::new()),
        ];
        assert_eq!(read(&write(&entries).unwrap()).unwrap(), entries);
    }

    #[test]
    fn rejects_absolute_names_and_truncation() {
        assert!(write(&[Entry::dir("/dev")]).is_err());
        let archive = write(&[Entry::file("a", 0o644, vec![7; 1000])]).unwrap();
        assert!(read(&archive[..600]).is_err());
    }
}
