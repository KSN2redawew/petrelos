// SPDX-License-Identifier: GPL-3.0-or-later
//! Changes one constant string inside a kernel module, of the same length.
//!
//! For drivers that insist on a device PetrelOS leaves out on purpose. A driver asks for it by
//! name: under a name that the device tree does not have, it is told there is none, and goes on.

use anyhow::{Context, Result, bail, ensure};

#[derive(Debug, PartialEq, Eq)]
pub struct Rename {
    pub module: String,
    from: String,
    to: String,
}

impl std::fmt::Display for Rename {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} to {}", self.from, self.to)
    }
}

impl Rename {
    /// From the words after `@rename`: module, old string, new string.
    pub fn parse(words: &str) -> Result<Self> {
        let words: Vec<_> = words.split_whitespace().collect();
        let [module, from, to] = words[..] else {
            bail!("@rename needs a module, the old name and the new name");
        };
        ensure!(
            from.len() == to.len() && from != to,
            "{from} and {to} must differ, and have the same length"
        );
        Ok(Self {
            module: crate::modules::canonical(module),
            from: from.to_owned(),
            to: to.to_owned(),
        })
    }

    /// The string must be there exactly once, so that nothing else changes. The module's signature
    /// no longer fits afterwards and is taken off; this kernel also loads unsigned modules.
    pub fn apply(&self, module: &mut Vec<u8>) -> Result<()> {
        let whole = |name: &str| [b"\0", name.as_bytes(), b"\0"].concat();
        let (from, to) = (whole(&self.from), whole(&self.to));
        let constants = section(module, b".rodata")
            .with_context(|| format!("{} is not a kernel module", self.module))?;
        let found: Vec<_> = module[constants.clone()]
            .windows(from.len())
            .enumerate()
            .filter(|(_, window)| *window == from)
            .map(|(at, _)| constants.start + at)
            .collect();
        let [at] = found[..] else {
            bail!(
                "{} has the string {} {} times, not once",
                self.module,
                self.from,
                found.len()
            );
        };
        module[at..at + to.len()].copy_from_slice(&to);
        remove_signature(module)
    }
}

fn number(data: &[u8], at: usize, len: usize) -> Option<usize> {
    let mut bytes = [0; 8];
    bytes[..len].copy_from_slice(data.get(at..at.checked_add(len)?)?);
    usize::try_from(u64::from_le_bytes(bytes)).ok()
}

/// Where a section of a 64-bit little-endian ELF file is.
fn section(elf: &[u8], wanted: &[u8]) -> Option<std::ops::Range<usize>> {
    if elf.get(..6)? != b"\x7fELF\x02\x01" {
        return None;
    }
    let (table, size) = (number(elf, 40, 8)?, number(elf, 58, 2)?);
    let (count, names) = (number(elf, 60, 2)?, number(elf, 62, 2)?);
    let header = |index: usize| table.checked_add(index.checked_mul(size)?);
    let names = number(elf, header(names)?.checked_add(24)?, 8)?;
    for index in 0..count {
        let header = header(index)?;
        let name = elf.get(names.checked_add(number(elf, header, 4)?)?..)?;
        if name.split(|&byte| byte == 0).next()? == wanted {
            let start = number(elf, header + 24, 8)?;
            let end = start.checked_add(number(elf, header + 32, 8)?)?;
            return (end <= elf.len()).then_some(start..end);
        }
    }
    None
}

/// The signature is at the end of the file: its data, a header of 12 bytes that ends with the
/// data's length, and a marker (Linux, include/linux/module_signature.h).
fn remove_signature(module: &mut Vec<u8>) -> Result<()> {
    const MARKER: &[u8] = b"~Module signature appended~\n";
    let Some(rest) = module.strip_suffix(MARKER) else {
        return Ok(());
    };
    let length: [u8; 4] = rest
        .last_chunk()
        .copied()
        .context("the signature is broken")?;
    let signature = 12 + usize::try_from(u32::from_be_bytes(length))?;
    let end = rest
        .len()
        .checked_sub(signature)
        .context("the signature is broken")?;
    module.truncate(end);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An ELF file with the sections "", ".rodata" and ".names".
    fn module(constants: &[u8]) -> Vec<u8> {
        let names = b"\0.rodata\0.names\0";
        let table = 64 + constants.len() + names.len();
        let mut elf = vec![0; 64];
        elf[..6].copy_from_slice(b"\x7fELF\x02\x01");
        elf[40..48].copy_from_slice(&(table as u64).to_le_bytes());
        elf[58] = 64;
        elf[60] = 3;
        elf[62] = 2;
        elf.extend_from_slice(constants);
        elf.extend_from_slice(names);
        for (name, start, len) in [
            (0, 0, 0),
            (1, 64, constants.len()),
            (9, 64 + constants.len(), names.len()),
        ] {
            let mut header = [0; 64];
            header[0] = name;
            header[24..32].copy_from_slice(&(start as u64).to_le_bytes());
            header[32..40].copy_from_slice(&(len as u64).to_le_bytes());
            elf.extend_from_slice(&header);
        }
        elf
    }

    #[test]
    fn changes_only_the_whole_string() {
        let rename = Rename::parse("some-driver.ko fuse none").unwrap();
        assert_eq!(rename.module, "some_driver");
        let mut changed = module(b"a\0fuse_x\0my-fuse\0fuse\0");
        rename.apply(&mut changed).unwrap();
        assert_eq!(changed, module(b"a\0fuse_x\0my-fuse\0none\0"));
    }

    #[test]
    fn takes_the_signature_off() {
        let mut signed = module(b"\0fuse\0");
        signed.extend_from_slice(&[7; 300]);
        signed.extend_from_slice(&[0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 1, 44]); // 300 bytes
        signed.extend_from_slice(b"~Module signature appended~\n");
        Rename::parse("x fuse none")
            .unwrap()
            .apply(&mut signed)
            .unwrap();
        assert_eq!(signed, module(b"\0none\0"));
    }

    #[test]
    fn refuses_what_it_cannot_be_sure_of() {
        let rename = Rename::parse("x fuse none").unwrap();
        assert!(rename.apply(&mut module(b"\0fuse\0b\0fuse\0")).is_err());
        assert!(rename.apply(&mut module(b"\0other\0")).is_err());
        assert!(rename.apply(&mut b"#!/bin/sh".to_vec()).is_err());
        assert!(rename.apply(&mut Vec::new()).is_err());
        for words in ["x fuse longer", "x fuse fuse", "x fuse", "x a b c"] {
            assert!(Rename::parse(words).is_err(), "{words}");
        }
    }
}
