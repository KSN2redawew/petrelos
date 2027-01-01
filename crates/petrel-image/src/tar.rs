// SPDX-License-Identifier: GPL-3.0-or-later
//! Just enough of the tar format for what Android's own `tar` sends: plain files with short names.

use anyhow::{Context, Result, ensure};

const BLOCK: usize = 512;

fn number(field: &[u8]) -> Result<usize> {
    let text = std::str::from_utf8(field)?.trim_matches(['\0', ' ']);
    usize::from_str_radix(text, 8).context("tar: a number is broken")
}

/// The files with their names. They must be plain names, so that none leads to another folder.
pub fn read(archive: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    let mut files = Vec::new();
    let mut at = 0;
    loop {
        let header = archive.get(at..at + BLOCK).context("tar: it is cut off")?;
        if header.iter().all(|&byte| byte == 0) {
            return Ok(files);
        }
        // The checksum is made with spaces in its own place.
        let sum: usize = header.iter().map(|&byte| usize::from(byte)).sum();
        let own: usize = header[148..156].iter().map(|&byte| usize::from(byte)).sum();
        ensure!(
            number(&header[148..156])? == sum - own + 8 * usize::from(b' '),
            "tar: a checksum is wrong"
        );
        let name = header[..100].split(|&byte| byte == 0).next();
        let name = std::str::from_utf8(name.unwrap_or_default())?;
        let plain = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
        ensure!(
            !name.is_empty() && !name.starts_with('.') && name.chars().all(plain),
            "tar: {name:?} is not a plain name"
        );
        ensure!(
            matches!(header[156], b'0' | 0),
            "tar: {name} is not a plain file"
        );
        let size = number(&header[124..136])?;
        let data = at + BLOCK;
        let bytes = data
            .checked_add(size)
            .and_then(|end| archive.get(data..end));
        let bytes = bytes.with_context(|| format!("tar: {name} is cut off"))?;
        files.push((name.to_owned(), bytes.to_vec()));
        at = data + size.next_multiple_of(BLOCK);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// One file as `tar` writes it.
    pub fn entry(name: &str, kind: u8, data: &[u8]) -> Vec<u8> {
        let mut out = vec![0; BLOCK];
        out[..name.len()].copy_from_slice(name.as_bytes());
        out[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
        out[148..156].fill(b' ');
        out[156] = kind;
        let sum: usize = out.iter().map(|&byte| usize::from(byte)).sum();
        out[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        out.extend_from_slice(data);
        out.resize(out.len().next_multiple_of(BLOCK), 0);
        out
    }

    #[test]
    fn files_and_what_is_wrong_with_others() {
        let mut archive = entry("adsp.mdt", b'0', &[7; 600]);
        archive.extend(entry("empty.bin", b'0', &[]));
        let whole = [&archive[..], &[0; 1024]].concat();
        let files = read(&whole).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0], ("adsp.mdt".to_owned(), vec![7; 600]));
        assert!(files[1].1.is_empty());
        assert!(read(&archive).is_err(), "the end is missing");
        assert!(read(&archive[..700]).is_err(), "a file is cut off");
        let mut broken = whole.clone();
        broken[3] ^= 1;
        assert!(read(&broken).is_err());
        for name in ["../evil", "/etc/evil", "a/b", ".hidden", ""] {
            let bad = [&entry(name, b'0', b"x")[..], &[0; 1024]].concat();
            assert!(read(&bad).is_err(), "{name:?}");
        }
        let link = [&entry("link", b'2', b"")[..], &[0; 1024]].concat();
        assert!(read(&link).is_err());
    }
}
