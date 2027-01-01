// SPDX-License-Identifier: GPL-3.0-or-later
//! Swaps the initramfs built into an uncompressed arm64 kernel `Image`, without relinking it.
//!
//! The kernel keeps the archive in `.init.ramfs`, followed at the next 8-byte boundary by its size
//! (`__initramfs_size`, usr/initramfs_data.S). A replacement that is not larger can therefore take
//! its place: write it, clear the rest, update the size. The size field stays where it was, so in an
//! image that was edited before, zeroes separate the two.

use std::io::Write;

use anyhow::{Context, Result, ensure};

const ZSTD_MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];
const CPIO_MAGIC: &[u8] = b"070701";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layer {
    pub offset: usize,
    pub size: usize,
    size_field: usize,
}

impl Layer {
    /// How large an archive may be here.
    pub fn room(&self) -> usize {
        self.size_field - self.offset
    }
}

pub fn find_layer(image: &[u8]) -> Result<Layer> {
    ensure!(
        image.get(56..60) == Some(b"ARMd"),
        "not an uncompressed arm64 kernel Image"
    );
    let mut found = None;
    let mut from = 0;
    while let Some(step) = image[from..]
        .windows(ZSTD_MAGIC.len())
        .position(|window| window == ZSTD_MAGIC)
    {
        let offset = from + step;
        from = offset + 1;
        let Some(layer) = layer_at(image, offset) else {
            continue;
        };
        ensure!(found.is_none(), "more than one built-in initramfs found");
        found = Some(layer);
    }
    found.context("no zstd-compressed built-in initramfs in this kernel")
}

fn layer_at(image: &[u8], offset: usize) -> Option<Layer> {
    use std::io::Read;

    let mut start = [0; CPIO_MAGIC.len()];
    zstd::stream::read::Decoder::new(&image[offset..])
        .ok()?
        .read_exact(&mut start)
        .ok()?;
    if start != CPIO_MAGIC {
        return None;
    }
    let size = zstd::zstd_safe::find_frame_compressed_size(&image[offset..]).ok()?;
    let after = (offset + size).next_multiple_of(8);
    let (words, _) = image.get(after..)?.as_chunks::<8>();
    let gap = words.iter().position(|word| *word != [0; 8])?;
    (u64::from_le_bytes(words[gap]) == size as u64).then_some(Layer {
        offset,
        size,
        size_field: after + gap * 8,
    })
}

pub fn unpack_layer(image: &[u8], layer: Layer) -> Result<Vec<u8>> {
    Ok(zstd::stream::decode_all(
        &image[layer.offset..layer.offset + layer.size],
    )?)
}

/// Keeps the window at 8 MiB, well under what the kernel's decompressor accepts. Several cores share the
/// work, but it stays one frame.
fn pack(archive: &[u8]) -> Result<Vec<u8>> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let mut encoder = zstd::stream::Encoder::new(Vec::new(), 19)?;
    encoder.window_log(23)?;
    encoder.multithread(cores.clamp(1, 8) as u32)?;
    encoder.write_all(archive)?;
    Ok(encoder.finish()?)
}

/// Takes about half a minute, and the largest window that the kernel accepts: 128 MiB.
fn pack_tightly(archive: &[u8]) -> Result<Vec<u8>> {
    let mut encoder = zstd::stream::Encoder::new(Vec::new(), 22)?;
    encoder.window_log(27)?;
    encoder.long_distance_matching(true)?;
    encoder.write_all(archive)?;
    Ok(encoder.finish()?)
}

pub fn replace_layer(image: &mut [u8], layer: Layer, archive: &[u8]) -> Result<usize> {
    let mut packed = pack(archive)?;
    if packed.len() > layer.room() {
        packed = pack_tightly(archive)?;
    }
    ensure!(
        packed.len() <= layer.room(),
        "the new initramfs is {} bytes compressed, and the kernel has room for {}",
        packed.len(),
        layer.room()
    );
    let room = &mut image[layer.offset..layer.size_field];
    room[..packed.len()].copy_from_slice(&packed);
    room[packed.len()..].fill(0);
    image[layer.size_field..layer.size_field + 8]
        .copy_from_slice(&(packed.len() as u64).to_le_bytes());
    Ok(packed.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpio::{self, Entry};

    fn image_with(archive: &[u8]) -> Vec<u8> {
        let packed = zstd::stream::encode_all(archive, 3).unwrap();
        let mut image = vec![0; 4096];
        image[56..60].copy_from_slice(b"ARMd");
        // A stray magic number that is not a frame must be skipped.
        image[100..104].copy_from_slice(&ZSTD_MAGIC);
        image.extend_from_slice(&packed);
        image.resize(image.len().next_multiple_of(8), 0);
        image.extend_from_slice(&(packed.len() as u64).to_le_bytes());
        image.extend_from_slice(b"the kernel goes on");
        image
    }

    #[test]
    fn replaces_only_the_layer() {
        let noise: Vec<u8> = (0..20_000_u32)
            .flat_map(|n| n.wrapping_mul(2_654_435_761).to_le_bytes())
            .collect();
        let old = cpio::write(&[Entry::file("old", 0o644, noise)]).unwrap();
        let new = cpio::write(&[Entry::file("init", 0o755, b"ours".to_vec())]).unwrap();
        let original = image_with(&old);
        let mut image = original.clone();
        let layer = find_layer(&image).unwrap();
        assert_eq!(unpack_layer(&image, layer).unwrap(), old);

        let size = replace_layer(&mut image, layer, &new).unwrap();
        assert_eq!(image.len(), original.len());
        assert_eq!(image[..layer.offset], original[..layer.offset]);
        assert_eq!(
            image[layer.size_field + 8..],
            original[layer.size_field + 8..]
        );
        let field = &image[layer.size_field..layer.size_field + 8];
        assert_eq!(field, (size as u64).to_le_bytes());
        let kept = &image[layer.offset..layer.offset + size];
        assert_eq!(zstd::stream::decode_all(kept).unwrap(), new);

        // The result can be read and edited again, and has lost no room.
        let again = find_layer(&image).unwrap();
        assert_eq!(unpack_layer(&image, again).unwrap(), new);
        assert_eq!(again.room(), layer.room());
        replace_layer(&mut image, again, &old).unwrap();
        assert_eq!(
            unpack_layer(&image, find_layer(&image).unwrap()).unwrap(),
            old
        );
    }

    #[test]
    fn refuses_a_layer_that_does_not_fit() {
        let small = cpio::write(&[Entry::dir("a")]).unwrap();
        let noise: Vec<u8> = (0..20_000_u32)
            .flat_map(|n| n.wrapping_mul(2_654_435_761).to_le_bytes())
            .collect();
        let large = cpio::write(&[Entry::file("b", 0o644, noise)]).unwrap();
        let mut image = image_with(&small);
        let layer = find_layer(&image).unwrap();
        assert!(replace_layer(&mut image, layer, &large).is_err());
    }
}
