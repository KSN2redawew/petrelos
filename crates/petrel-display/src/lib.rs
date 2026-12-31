// SPDX-License-Identifier: GPL-3.0-or-later
//! The phone's screen, through the kernel's DRM/KMS interface.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::time::Duration;

use drm::buffer::{Buffer as _, DrmFourcc};
use drm::control::atomic::AtomicModeReq;
use drm::control::dumbbuffer::DumbMapping;
use drm::control::{
    AtomicCommitFlags, Device as _, Event, Mode, ModeTypeFlags, PlaneType, connector, crtc,
    framebuffer, plane, property,
};
use drm::{ClientCapability, Device as _};

/// One on screen, one queued, one to draw into.
const BUFFERS: usize = 3;

struct Card(File);

impl AsFd for Card {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}
impl drm::Device for Card {}
impl drm::control::Device for Card {}

struct Buffer {
    framebuffer: framebuffer::Handle,
    memory: DumbMapping<'static>,
}

pub struct Screen {
    card: Card,
    crtc: crtc::Handle,
    plane: plane::Handle,
    connector: connector::Handle,
    mode: Mode,
    buffers: Vec<Buffer>,
    stride: usize,
    next: usize,
    properties: Properties,
    /// A frame was handed to the kernel and is not on the screen yet.
    pending: bool,
    last_flip: Duration,
}

/// Memory to draw a frame into: rows of `stride` pixels, each 0x00RRGGBB.
///
/// Writing is fast, reading is slow. It holds what was drawn into this buffer before, not the frame
/// on the screen: `index` tells the buffers apart.
pub struct Frame<'a> {
    pub pixels: &'a mut [u8],
    pub width: usize,
    pub height: usize,
    /// In bytes.
    pub stride: usize,
    pub index: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Which {
    /// The phone's own panel.
    BuiltIn,
    /// Whatever is connected, for tests on a virtual display.
    Any,
}

impl Screen {
    /// Takes over the screen, in its largest mode with a refresh rate of at most `hertz`.
    pub fn open(which: Which, hertz: u32) -> io::Result<Self> {
        let mut problem = io::Error::other("there is no graphics device");
        let mut cards: Vec<_> = fs::read_dir("/dev/dri")?
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("card"))
            .map(|entry| entry.path())
            .collect();
        cards.sort();
        for path in cards {
            let card = File::options().read(true).write(true).open(&path);
            match card.and_then(|card| Self::on_card(Card(card), which, hertz)) {
                Ok(screen) => return Ok(screen),
                Err(error) => {
                    problem = io::Error::new(error.kind(), format!("{}: {error}", path.display()));
                }
            }
        }
        Err(problem)
    }

    fn on_card(card: Card, which: Which, hertz: u32) -> io::Result<Self> {
        card.set_client_capability(ClientCapability::UniversalPlanes, true)?;
        card.set_client_capability(ClientCapability::Atomic, true)?;
        let resources = card.resource_handles()?;

        let mut found = None;
        for &handle in resources.connectors() {
            let info = card.get_connector(handle, true)?;
            // This phone's driver also has "virtual" connectors, which claim to be connected.
            let built_in = matches!(
                info.interface(),
                connector::Interface::DSI | connector::Interface::EmbeddedDisplayPort
            );
            if info.state() == connector::State::Connected
                && (built_in || which == Which::Any)
                && let Some(mode) = choose(info.modes(), hertz)
            {
                found = Some((info, mode));
                break;
            }
        }
        let (connector, mode) = found.ok_or_else(|| io::Error::other("no screen is connected"))?;

        // The bootloader's logo already runs through one of the CRTCs: stay on it.
        let current = connector
            .current_encoder()
            .and_then(|encoder| card.get_encoder(encoder).ok()?.crtc());
        let mut possible = Vec::new();
        for &encoder in connector.encoders() {
            let filter = card.get_encoder(encoder)?.possible_crtcs();
            possible.extend(resources.filter_crtcs(filter));
        }
        let crtc = current
            .or_else(|| possible.first().copied())
            .ok_or_else(|| io::Error::other("the screen has no CRTC"))?;
        let plane = primary_plane(&card, &resources, crtc)?;

        let (width, height) = mode.size();
        let size = (u32::from(width), u32::from(height));
        let mut buffers = Vec::new();
        let mut stride = 0;
        for _ in 0..BUFFERS {
            let buffer = card.create_dumb_buffer(size, DrmFourcc::Xrgb8888, 32)?;
            stride = buffer.pitch() as usize;
            let framebuffer = card.add_framebuffer(&buffer, 24, 32)?;
            // Kept until the program ends, when the kernel frees it.
            let memory = card.map_dumb_buffer(Box::leak(Box::new(buffer)))?;
            buffers.push(Buffer {
                framebuffer,
                memory,
            });
        }
        let properties = Properties {
            connector: names(&card, connector.handle())?,
            crtc: names(&card, crtc)?,
            plane: names(&card, plane)?,
        };
        Ok(Self {
            card,
            crtc,
            plane,
            connector: connector.handle(),
            mode,
            buffers,
            stride,
            next: 0,
            properties,
            pending: false,
            last_flip: Duration::ZERO,
        })
    }

    pub fn size(&self) -> (usize, usize) {
        let (width, height) = self.mode.size();
        (width.into(), height.into())
    }

    pub fn refresh_rate(&self) -> u32 {
        self.mode.vrefresh()
    }

    /// The modes the screen has, for diagnosis.
    pub fn modes(&self) -> io::Result<Vec<(u16, u16, u32)>> {
        let info = self.card.get_connector(self.connector, false)?;
        let modes = info.modes().iter();
        Ok(modes
            .map(|mode| (mode.size().0, mode.size().1, mode.vrefresh()))
            .collect())
    }

    /// Switches the screen to our picture. Everything after this goes through `show`.
    pub fn start(&mut self, draw: impl FnOnce(Frame)) -> io::Result<()> {
        draw(self.frame());
        let mode = self.card.create_property_blob(&self.mode)?;
        let mut request = AtomicModeReq::new();
        let names = &self.properties;
        let crtc = property::Value::CRTC(Some(self.crtc));
        request.add_property(self.connector, get(&names.connector, "CRTC_ID")?, crtc);
        request.add_property(self.crtc, get(&names.crtc, "MODE_ID")?, mode);
        let on = property::Value::Boolean(true);
        request.add_property(self.crtc, get(&names.crtc, "ACTIVE")?, on);

        let (width, height) = self.mode.size();
        let (width, height) = (u64::from(width), u64::from(height));
        request.add_property(self.plane, get(&names.plane, "CRTC_ID")?, crtc);
        for (name, value) in [
            ("SRC_X", 0),
            ("SRC_Y", 0),
            ("SRC_W", width << 16), // 16.16 fixed point
            ("SRC_H", height << 16),
            ("CRTC_X", 0),
            ("CRTC_Y", 0),
            ("CRTC_W", width),
            ("CRTC_H", height),
        ] {
            let value = property::Value::UnsignedRange(value);
            request.add_property(self.plane, get(&names.plane, name)?, value);
        }
        self.commit(request, AtomicCommitFlags::ALLOW_MODESET)
    }

    /// Draws a frame and queues it for the next refresh. The one before must be on the screen.
    pub fn show(&mut self, draw: impl FnOnce(Frame)) -> io::Result<()> {
        if self.pending {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        draw(self.frame());
        self.commit(AtomicModeReq::new(), AtomicCommitFlags::empty())
    }

    fn frame(&mut self) -> Frame<'_> {
        let (width, height) = self.size();
        Frame {
            pixels: self.buffers[self.next].memory.as_mut(),
            width,
            height,
            stride: self.stride,
            index: self.next,
        }
    }

    fn commit(&mut self, mut request: AtomicModeReq, flags: AtomicCommitFlags) -> io::Result<()> {
        let framebuffer = property::Value::Framebuffer(Some(self.buffers[self.next].framebuffer));
        let name = get(&self.properties.plane, "FB_ID")?;
        request.add_property(self.plane, name, framebuffer);
        let flags = flags | AtomicCommitFlags::PAGE_FLIP_EVENT | AtomicCommitFlags::NONBLOCK;
        self.card.atomic_commit(flags, request)?;
        self.pending = true;
        self.next = (self.next + 1) % self.buffers.len();
        Ok(())
    }

    /// Reads the kernel's messages, waiting for one if there is none. Returns when the queued frame
    /// reached the screen (on the monotonic clock), if it did.
    pub fn shown(&mut self) -> io::Result<Option<Duration>> {
        let mut time = None;
        for event in self.card.receive_events()? {
            if let Event::PageFlip(flip) = event {
                self.pending = false;
                // The phone's driver gives every frame the same time. Then the time the message
                // arrived has to do.
                time = Some(if flip.duration > self.last_flip {
                    flip.duration
                } else {
                    now()
                });
                self.last_flip = self.last_flip.max(flip.duration);
            }
        }
        Ok(time)
    }
}

/// Readable when `shown` has something to tell.
impl AsFd for Screen {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.card.as_fd()
    }
}

fn now() -> Duration {
    let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
}

struct Properties {
    connector: HashMap<String, property::Handle>,
    crtc: HashMap<String, property::Handle>,
    plane: HashMap<String, property::Handle>,
}

fn names(
    card: &Card,
    object: impl drm::control::ResourceHandle,
) -> io::Result<HashMap<String, property::Handle>> {
    let mut names = HashMap::new();
    for (&handle, _) in &card.get_properties(object)? {
        let info = card.get_property(handle)?;
        names.insert(info.name().to_string_lossy().into_owned(), handle);
    }
    Ok(names)
}

fn get(names: &HashMap<String, property::Handle>, name: &str) -> io::Result<property::Handle> {
    let missing = || io::Error::other(format!("the driver has no property {name}"));
    names.get(name).copied().ok_or_else(missing)
}

/// The CRTC's own primary plane. Drivers list the primary planes in the order of the CRTCs.
fn primary_plane(
    card: &Card,
    resources: &drm::control::ResourceHandles,
    crtc: crtc::Handle,
) -> io::Result<plane::Handle> {
    let mut primary = Vec::new();
    for handle in card.plane_handles()? {
        for (&property, &value) in &card.get_properties(handle)? {
            let info = card.get_property(property)?;
            if info.name().to_bytes() == b"type" && value == PlaneType::Primary as u64 {
                primary.push(handle);
            }
        }
    }
    let crtcs = resources.crtcs();
    let position = crtcs.iter().position(|&other| other == crtc);
    let usable = |handle: &plane::Handle| {
        card.get_plane(*handle).is_ok_and(|info| {
            let possible = resources.filter_crtcs(info.possible_crtcs());
            possible.contains(&crtc)
        })
    };
    position
        .and_then(|index| primary.get(index).copied())
        .filter(usable)
        .or_else(|| primary.iter().copied().find(usable))
        .ok_or_else(|| io::Error::other("the screen has no primary plane"))
}

fn choose(modes: &[Mode], hertz: u32) -> Option<Mode> {
    let key = |mode: &Mode| {
        let (width, height) = mode.size();
        (
            u32::from(width) * u32::from(height),
            mode.vrefresh(),
            mode.mode_type().contains(ModeTypeFlags::PREFERRED),
        )
    };
    let allowed = modes.iter().filter(|mode| mode.vrefresh() <= hertz);
    let slowest = || modes.iter().min_by_key(|mode| mode.vrefresh());
    allowed
        .max_by_key(|mode| key(mode))
        .or_else(slowest)
        .copied()
}
