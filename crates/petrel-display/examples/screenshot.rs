// SPDX-License-Identifier: GPL-3.0-or-later
//! Copies the picture that is on the screen into a file, as rows of blue, green, red and one unused
//! byte. It only looks: the program that draws goes on and does not notice.
//!
//!   screenshot FILE

use std::error::Error;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::{AsFd, BorrowedFd};

use drm::control::Device as _;
use drm::{ClientCapability, Device as _};
use rustix::mm::{MapFlags, ProtFlags, mmap, munmap};

struct Card(File);

impl AsFd for Card {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}
impl drm::Device for Card {}
impl drm::control::Device for Card {}

fn main() -> Result<(), Box<dyn Error>> {
    let path = std::env::args().nth(1).ok_or("usage: screenshot FILE")?;
    let card = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/dri/card0")?;
    let card = Card(card);
    card.set_client_capability(ClientCapability::UniversalPlanes, true)?;
    let mut shown = None;
    for plane in card.plane_handles()? {
        shown = shown.or(card.get_plane(plane)?.framebuffer());
    }
    let shown = shown.ok_or("the screen shows nothing")?;
    let picture = card.get_planar_framebuffer(shown)?;
    let modifier = picture.modifier().map_or(0, u64::from);
    if modifier != 0 {
        return Err(format!("the picture has the layout {modifier:#x}").into());
    }
    let (width, height) = picture.size();
    let stride = picture.pitches()[0] as usize;
    let offset = picture.offsets()[0] as usize;
    let buffer = picture.buffers()[0].ok_or("only root may look")?;
    let memory = card.buffer_to_prime_fd(buffer, 0)?;
    card.close_buffer(buffer)?;
    let length = offset + stride * height as usize;
    let mut file = File::create(&path)?;
    // SAFETY: a new mapping, which nothing else uses, and which is only read as plain bytes.
    unsafe {
        let start = mmap(
            std::ptr::null_mut(),
            length,
            ProtFlags::READ,
            MapFlags::SHARED,
            &memory,
            0,
        )?;
        let bytes = std::slice::from_raw_parts(start.cast::<u8>(), length);
        for row in bytes[offset..].chunks(stride) {
            file.write_all(&row[..width as usize * 4])?;
        }
        munmap(start, length)?;
    }
    println!("{width}x{height} {:?}", picture.pixel_format());
    Ok(())
}
