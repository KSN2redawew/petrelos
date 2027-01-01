// SPDX-License-Identifier: GPL-3.0-or-later
//! The phone's screen, through the kernel's DRM/KMS interface.
//!
//! There are two ways to use it. `Screen::open` gives memory to draw into with the CPU, through
//! `start` and `show`. `Screen::open_for_images` shows pictures that the GPU drew: see `images.rs`.

mod images;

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
use drm::{ClientCapability, Device as _, DriverCapability};

pub use images::{Fences, Image};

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
    /// Pictures from elsewhere, see `images.rs`.
    images: Vec<framebuffer::Handle>,
    /// Whether the driver knows layout modifiers.
    modifiers: bool,
    fences: Fences,
    properties: Properties,
    /// The buffer or image that was handed to the kernel and is not on the screen yet.
    queued: Option<usize>,
    /// The one on the screen.
    visible: Option<usize>,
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

/// The screen now shows a queued frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn {
    /// When, on the monotonic clock.
    pub at: Duration,
    /// The buffer or image that is on the screen now.
    pub visible: usize,
    /// The one that was, if it can now be drawn into again.
    pub free: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Which {
    /// The phone's own panel.
    BuiltIn,
    /// A virtual screen (vkms), for tests. Never a real one, which may be in use.
    Virtual,
}

impl Screen {
    /// Takes over the screen, in its largest mode with a refresh rate of at most `hertz`.
    pub fn open(which: Which, hertz: u32) -> io::Result<Self> {
        Self::open_with(which, hertz, BUFFERS)
    }

    fn open_with(which: Which, hertz: u32, buffers: usize) -> io::Result<Self> {
        let mut problem = io::Error::other("there is no graphics device");
        let mut cards: Vec<_> = fs::read_dir("/dev/dri")?
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("card"))
            .map(|entry| entry.path())
            .collect();
        cards.sort();
        for path in cards {
            let card = File::options().read(true).write(true).open(&path);
            match card.and_then(|card| Self::on_card(Card(card), which, hertz, buffers)) {
                Ok(screen) => return Ok(screen),
                Err(error) => {
                    problem = io::Error::new(error.kind(), format!("{}: {error}", path.display()));
                }
            }
        }
        Err(problem)
    }

    fn on_card(card: Card, which: Which, hertz: u32, count: usize) -> io::Result<Self> {
        card.set_client_capability(ClientCapability::UniversalPlanes, true)?;
        card.set_client_capability(ClientCapability::Atomic, true)?;
        let resources = card.resource_handles()?;

        let mut found = None;
        for &handle in resources.connectors() {
            let info = card.get_connector(handle, true)?;
            // This phone's driver also has "virtual" connectors, which claim to be connected.
            let wanted = match which {
                Which::BuiltIn => matches!(
                    info.interface(),
                    connector::Interface::DSI | connector::Interface::EmbeddedDisplayPort
                ),
                Which::Virtual => info.interface() == connector::Interface::Virtual,
            };
            if info.state() == connector::State::Connected
                && wanted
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
        for _ in 0..count {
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
        let modifiers = card.get_driver_capability(DriverCapability::AddFB2Modifiers);
        Ok(Self {
            modifiers: modifiers.is_ok_and(|value| value == 1),
            fences: Fences::of(&properties),
            images: Vec::new(),
            card,
            crtc,
            plane,
            connector: connector.handle(),
            mode,
            buffers,
            stride,
            next: 0,
            properties,
            queued: None,
            visible: None,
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
        draw(self.frame()?);
        let request = self.switch_on()?;
        self.commit_buffer(request, AtomicCommitFlags::ALLOW_MODESET)
    }

    /// Switches the panel off while keeping the connector attached to its CRTC and encoder.
    ///
    /// Closing `/dev/dri/card0` clears `connector->encoder`; on Qualcomm's SDE driver, waking back
    /// up then sends the early `DRM_PANEL_EVENT_UNBLANK` notification to the secondary panel tag,
    /// leaving `oplus_bsp_synaptics_tcm2` (which resumes only on the early event) suspended.
    pub fn sleep(&mut self) -> io::Result<()> {
        while self.queued.is_some() {
            let _ = self.turned()?;
        }
        let mut request = AtomicModeReq::new();
        let active = property::Value::Boolean(false);
        request.add_property(self.crtc, get(&self.properties.crtc, "ACTIVE")?, active);
        self.card
            .atomic_commit(AtomicCommitFlags::ALLOW_MODESET, request)?;
        self.visible = None;
        Ok(())
    }

    /// A request that puts our mode and plane on the screen, still without a picture.
    fn switch_on(&self) -> io::Result<AtomicModeReq> {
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
        Ok(request)
    }

    /// Draws a frame and queues it for the next refresh. The one before must be on the screen.
    pub fn show(&mut self, draw: impl FnOnce(Frame)) -> io::Result<()> {
        if self.queued.is_some() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        draw(self.frame()?);
        self.commit_buffer(AtomicModeReq::new(), AtomicCommitFlags::empty())
    }

    fn frame(&mut self) -> io::Result<Frame<'_>> {
        let (width, height) = self.size();
        let buffer = self.buffers.get_mut(self.next);
        let buffer = buffer.ok_or_else(|| io::Error::other("the screen was opened for images"))?;
        Ok(Frame {
            pixels: buffer.memory.as_mut(),
            width,
            height,
            stride: self.stride,
            index: self.next,
        })
    }

    fn commit_buffer(
        &mut self,
        request: AtomicModeReq,
        flags: AtomicCommitFlags,
    ) -> io::Result<()> {
        let index = self.next;
        self.commit(request, flags, self.buffers[index].framebuffer, index)?;
        self.next = (index + 1) % self.buffers.len();
        Ok(())
    }

    fn commit(
        &mut self,
        mut request: AtomicModeReq,
        flags: AtomicCommitFlags,
        framebuffer: framebuffer::Handle,
        index: usize,
    ) -> io::Result<()> {
        let framebuffer = property::Value::Framebuffer(Some(framebuffer));
        let name = get(&self.properties.plane, "FB_ID")?;
        request.add_property(self.plane, name, framebuffer);
        let flags = flags | AtomicCommitFlags::PAGE_FLIP_EVENT | AtomicCommitFlags::NONBLOCK;
        self.card.atomic_commit(flags, request)?;
        self.queued = Some(index);
        Ok(())
    }

    /// Reads the kernel's messages, waiting for one if there is none. Returns when the queued frame
    /// reached the screen (on the monotonic clock), if it did.
    pub fn shown(&mut self) -> io::Result<Option<Duration>> {
        Ok(self.turned()?.map(|turn| turn.at))
    }

    /// Like `shown`, and tells which buffer or image is on the screen, and which one is free.
    pub fn turned(&mut self) -> io::Result<Option<Turn>> {
        let mut turn = None;
        for event in self.card.receive_events()? {
            if let Event::PageFlip(flip) = event {
                // The phone's driver gives every frame the same time. Then the time the message
                // arrived has to do.
                let at = if flip.duration > self.last_flip {
                    flip.duration
                } else {
                    now()
                };
                self.last_flip = self.last_flip.max(flip.duration);
                if let Some(visible) = self.queued.take() {
                    let before = self.visible.replace(visible);
                    turn = Some(Turn {
                        at,
                        visible,
                        free: before.filter(|&before| before != visible),
                    });
                }
            }
        }
        Ok(turn)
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
