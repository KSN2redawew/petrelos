// SPDX-License-Identifier: GPL-3.0-or-later
//! Checks `Screen::open_for_images` on a virtual screen (vkms), with pictures and fences from
//! another virtual device (vgem). Needs root, for the screen's checksums in debugfs.

use std::error::Error;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::time::Duration;

use drm::buffer::{Buffer as _, DrmFourcc};
use drm::control::Device as _;
use petrel_display::{Fences, Image, Screen, Turn, Which};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::ioctl::{self, opcode};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

struct Card(File);

impl AsFd for Card {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}
impl drm::Device for Card {}
impl drm::control::Device for Card {}

/// vgem's fence on a buffer: `struct drm_vgem_fence_attach`.
#[repr(C)]
struct Attach {
    handle: u32,
    flags: u32,
    fence: u32,
    pad: u32,
}

/// `struct drm_vgem_fence_signal`.
#[repr(C)]
struct Signal {
    fence: u32,
    flags: u32,
}

/// `struct dma_buf_export_sync_file`.
#[repr(C)]
struct Export {
    flags: u32,
    file: i32,
}

struct Picture {
    memory: OwnedFd,
    handle: u32,
    stride: u32,
}

fn colour(x: usize, y: usize, kind: usize) -> [u8; 4] {
    let (x, y) = (x + kind * 40, y + kind * 20);
    [(x / 3) as u8, (y / 2) as u8, ((x ^ y) / 5) as u8, 0]
}

fn paint(pixels: &mut [u8], stride: usize, width: usize, kind: usize) {
    for (y, row) in pixels.chunks_mut(stride).enumerate() {
        for (x, pixel) in row.chunks_exact_mut(4).take(width).enumerate() {
            pixel.copy_from_slice(&colour(x, y, kind));
        }
    }
}

/// A picture in vgem's memory, with longer rows than the screen needs. It starts at byte 0: vkms
/// counts an offset twice, and Linux 7.1 then reads past the end and crashes.
fn picture(vgem: &Card, (width, height): (usize, usize), kind: usize) -> Result<Picture> {
    let size = (width as u32 + 64, height as u32);
    let mut buffer = vgem.create_dumb_buffer(size, DrmFourcc::Xrgb8888, 32)?;
    let stride = buffer.pitch();
    let mut map = vgem.map_dumb_buffer(&mut buffer)?;
    map.as_mut().fill(0xff);
    paint(map.as_mut(), stride as usize, width, kind);
    drop(map);
    Ok(Picture {
        memory: vgem.buffer_to_prime_fd(buffer.handle(), drm::CLOEXEC)?,
        handle: buffer.handle().into(),
        stride,
    })
}

/// A fence that is signalled by hand, as a sync file. It hangs on the given picture.
fn fence(vgem: &Card, picture: &Picture) -> Result<(u32, OwnedFd)> {
    let mut attach = Attach {
        handle: picture.handle,
        flags: 1, // a fence for writing
        fence: 0,
        pad: 0,
    };
    // SAFETY: the number and the type are those of DRM_IOCTL_VGEM_FENCE_ATTACH.
    unsafe {
        const ATTACH: ioctl::Opcode = opcode::read_write::<Attach>(b'd', 0x41);
        ioctl::ioctl(vgem, ioctl::Updater::<ATTACH, _>::new(&mut attach))?;
    }
    let mut export = Export { flags: 1, file: -1 }; // what a reader has to wait for
    // SAFETY: the number and the type are those of DMA_BUF_IOCTL_EXPORT_SYNC_FILE.
    unsafe {
        const EXPORT: ioctl::Opcode = opcode::read_write::<Export>(b'b', 2);
        ioctl::ioctl(
            &picture.memory,
            ioctl::Updater::<EXPORT, _>::new(&mut export),
        )?;
    }
    // SAFETY: the kernel has just made this file for us.
    let file = unsafe { OwnedFd::from_raw_fd(export.file) };
    Ok((attach.fence, file))
}

fn signal(vgem: &Card, fence: u32) -> Result<()> {
    const SIGNAL: ioctl::Opcode = opcode::write::<Signal>(b'd', 0x42);
    let signal = Signal { fence, flags: 0 };
    // SAFETY: the number and the type are those of DRM_IOCTL_VGEM_FENCE_SIGNAL.
    unsafe { ioctl::ioctl(vgem, ioctl::Setter::<SIGNAL, _>::new(signal))? };
    Ok(())
}

/// The next flip, if there is one within the time.
fn turn(screen: &mut Screen, limit: Duration) -> Result<Option<Turn>> {
    let limit = Timespec::try_from(limit)?;
    let mut sources = [PollFd::new(&*screen, PollFlags::IN)];
    if poll(&mut sources, Some(&limit))? == 0 {
        return Ok(None);
    }
    Ok(screen.turned()?)
}

fn must_turn(screen: &mut Screen) -> Result<Turn> {
    turn(screen, Duration::from_secs(2))?.ok_or_else(|| "no flip for 2 s".into())
}

/// The checksum of what the screen shows, once it is settled.
fn checksum() -> Result<String> {
    let mut found = None;
    for entry in fs::read_dir("/sys/kernel/debug/dri")?.flatten() {
        let path: PathBuf = entry.path().join("crtc-0/crc");
        if path.join("control").exists() {
            found = Some(path);
        }
    }
    let path = found.ok_or("no screen has checksums in /sys/kernel/debug/dri")?;
    fs::write(path.join("control"), "auto")?;
    let lines = BufReader::new(File::open(path.join("data"))?).lines();
    let line = lines.take(4).last().ok_or("no checksum")??;
    // The first word is the number of the frame.
    let sum = line.split_whitespace().last().ok_or("no checksum")?;
    Ok(sum.to_owned())
}

/// The checksums come from a worker that can lag behind the screen, so older ones may come first.
fn wait_for(expected: &str) -> Result<()> {
    let mut seen = Vec::new();
    for _ in 0..10 {
        let sum = checksum()?;
        if sum == expected {
            return Ok(());
        }
        seen.push(sum);
    }
    Err(format!("the screen looks wrong: {seen:?}, not {expected}").into())
}

fn vgem() -> Result<Card> {
    use drm::Device as _;
    for entry in fs::read_dir("/dev/dri")?.flatten() {
        if !entry.file_name().to_string_lossy().starts_with("card") {
            continue;
        }
        let card = Card(File::options().read(true).write(true).open(entry.path())?);
        if card.get_driver()?.name() == "vgem" {
            return Ok(card);
        }
    }
    Err("there is no vgem device; modprobe vgem".into())
}

fn main() -> Result<()> {
    // The same two pictures the old way, to know their checksums.
    let mut expected = Vec::new();
    for kind in 0..2 {
        let mut screen = Screen::open(Which::Virtual, 60)?;
        screen.start(|frame| paint(frame.pixels, frame.stride, frame.width, kind))?;
        must_turn(&mut screen)?;
        expected.push(checksum()?);
    }
    assert_ne!(expected[0], expected[1], "the checksum sees no difference");

    let vgem = vgem()?;
    let mut screen = Screen::open_for_images(Which::Virtual, 60)?;
    let pictures = [
        picture(&vgem, screen.size(), 0)?,
        picture(&vgem, screen.size(), 1)?,
    ];
    for picture in &pictures {
        screen.import(&Image {
            memory: picture.memory.as_fd(),
            fourcc: DrmFourcc::Xrgb8888 as u32,
            modifier: 0,
            stride: picture.stride,
            offset: 0,
        })?;
    }
    screen.start_image(0, None)?;
    let first = must_turn(&mut screen)?;
    assert_eq!((first.visible, first.free), (0, None));
    wait_for(&expected[0])?;
    println!("ok      an imported picture looks as it should");

    // The fence hangs on a picture that is never shown, so only the property can make this wait.
    assert_eq!(screen.fences(), Fences::Standard);
    let other = picture(&vgem, (64, 64), 0)?;
    let (number, file) = fence(&vgem, &other)?;
    screen.show_image(1, Some(file.as_fd()))?;
    assert!(file.as_raw_fd() > 0);
    drop(file);
    let early = turn(&mut screen, Duration::from_millis(300))?;
    assert_eq!(early, None, "the display did not wait for the fence");
    let refused = screen.show_image(0, None).map_err(|error| error.kind());
    assert_eq!(refused, Err(std::io::ErrorKind::WouldBlock));
    signal(&vgem, number)?;
    let second = must_turn(&mut screen)?;
    assert_eq!((second.visible, second.free), (1, Some(0)));
    wait_for(&expected[1])?;
    println!("ok      the display waits for the fence, and then shows the picture");

    screen.show_image(0, None)?;
    let third = turn(&mut screen, Duration::from_millis(300))?;
    let third = third.ok_or("the old fence is still in the way")?;
    assert_eq!((third.visible, third.free), (0, Some(1)));
    println!("ok      a fence counts for one picture only");
    Ok(())
}
