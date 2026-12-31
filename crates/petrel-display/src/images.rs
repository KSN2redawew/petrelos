// SPDX-License-Identifier: GPL-3.0-or-later
//! Shows pictures that something else drew, such as the GPU, right from their memory.

use std::io;
use std::os::fd::{AsRawFd, BorrowedFd};

use drm::buffer::{self, DrmFourcc, DrmModifier, PlanarBuffer};
use drm::control::atomic::AtomicModeReq;
use drm::control::{AtomicCommitFlags, Device as _, FbCmd2Flags, plane, property};

use crate::{Properties, Screen, Which};

/// A picture as big as the screen, in a dma-buf.
pub struct Image<'a> {
    pub memory: BorrowedFd<'a>,
    /// The pixel format and the layout of the memory, as DRM names them.
    pub fourcc: u32,
    pub modifier: u64,
    /// In bytes.
    pub stride: u32,
    pub offset: u32,
}

/// How the display is told to wait until a picture is finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fences {
    /// The kernel's own way, the property `IN_FENCE_FD`.
    Standard,
    /// Qualcomm's own property. Its driver has the standard one too, but in this phone's version
    /// throws the fence away without a word (`msm_dma_resv_get_excl` always returns nothing).
    Qualcomm,
    /// Not at all: only finished pictures may be shown.
    None,
}

impl Fences {
    pub(crate) fn of(properties: &Properties) -> Self {
        if properties.plane.contains_key("input_fence") {
            Self::Qualcomm
        } else if properties.plane.contains_key("IN_FENCE_FD") {
            Self::Standard
        } else {
            Self::None
        }
    }
}

impl Screen {
    /// Like `open`, for pictures from `import` instead of memory to draw into.
    pub fn open_for_images(which: Which, hertz: u32) -> io::Result<Self> {
        Self::open_with(which, hertz, 0)
    }

    pub fn fences(&self) -> Fences {
        self.fences
    }

    /// The pairs of format and modifier that the screen takes, as far as the driver tells.
    pub fn formats(&self) -> io::Result<Vec<(u32, u64)>> {
        let info = self.card.get_plane(self.plane)?;
        // Without a modifier all drivers take plain rows of pixels, modifier 0.
        let mut formats: Vec<_> = info.formats().iter().map(|&format| (format, 0)).collect();
        for (&handle, &value) in &self.card.get_properties(self.plane)? {
            let name = self.card.get_property(handle)?;
            match name.name().to_bytes() {
                _ if value == 0 => {}
                b"IN_FORMATS" => {
                    formats.extend(standard_formats(&self.card.get_property_blob(value)?));
                }
                b"capabilities" => {
                    let text = self.card.get_property_blob(value)?;
                    formats.extend(qualcomm_formats(&String::from_utf8_lossy(&text)));
                }
                _ => {}
            }
        }
        formats.sort_unstable();
        formats.dedup();
        Ok(formats)
    }

    /// Makes a picture known to the display. The memory stays in use until the screen is closed.
    /// The number returned is for `start_image` and `show_image`.
    pub fn import(&mut self, image: &Image) -> io::Result<usize> {
        let step = |name: &'static str| {
            move |error: io::Error| io::Error::new(error.kind(), format!("{name}: {error}"))
        };
        let format = DrmFourcc::try_from(image.fourcc).map_err(io::Error::other)?;
        // Old drivers know no modifiers. Plain rows are what they expect without one.
        if !self.modifiers && image.modifier != 0 {
            return Err(io::Error::other("the display takes no layout modifiers"));
        }
        let handle = self
            .card
            .prime_fd_to_buffer(image.memory)
            .map_err(step("DRM_IOCTL_PRIME_FD_TO_HANDLE"))?;
        let (width, height) = self.mode.size();
        let buffer = Imported {
            handle,
            format,
            size: (width.into(), height.into()),
            modifier: self.modifiers.then_some(image.modifier),
            stride: image.stride,
            offset: image.offset,
        };
        let flags = match self.modifiers {
            true => FbCmd2Flags::MODIFIERS,
            false => FbCmd2Flags::empty(),
        };
        let framebuffer = self.card.add_planar_framebuffer(&buffer, flags);
        let framebuffer = framebuffer.map_err(step("DRM_IOCTL_MODE_ADDFB2"));
        // The framebuffer has its own hold on the memory.
        let closed = self.card.close_buffer(handle);
        self.images.push(framebuffer?);
        closed.map_err(step("DRM_IOCTL_GEM_CLOSE"))?;
        Ok(self.images.len() - 1)
    }

    /// Switches the screen on with an imported picture. The display waits for the fence, a sync
    /// file, before it shows the picture. Everything after this goes through `show_image`.
    pub fn start_image(&mut self, image: usize, fence: Option<BorrowedFd>) -> io::Result<()> {
        let request = self.switch_on()?;
        self.commit_image(request, AtomicCommitFlags::ALLOW_MODESET, image, fence)
    }

    /// Queues an imported picture for the next refresh. The one before must be on the screen, and
    /// this one must not: `turned` tells when a picture is free again.
    pub fn show_image(&mut self, image: usize, fence: Option<BorrowedFd>) -> io::Result<()> {
        if self.queued.is_some() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.commit_image(
            AtomicModeReq::new(),
            AtomicCommitFlags::empty(),
            image,
            fence,
        )
    }

    fn commit_image(
        &mut self,
        mut request: AtomicModeReq,
        flags: AtomicCommitFlags,
        image: usize,
        fence: Option<BorrowedFd>,
    ) -> io::Result<()> {
        let framebuffer = *self
            .images
            .get(image)
            .ok_or_else(|| io::Error::other("there is no such picture"))?;
        if let Some(fence) = fence {
            set_fence(
                &mut request,
                self.fences,
                &self.properties,
                self.plane,
                fence,
            )?;
        }
        self.commit(request, flags, framebuffer, image)
    }
}

/// The kernel takes its own hold on the fence, so the caller may close the file after the commit.
/// Without a fence nothing needs to be set: neither property outlives its commit.
fn set_fence(
    request: &mut AtomicModeReq,
    fences: Fences,
    properties: &Properties,
    plane: plane::Handle,
    fence: BorrowedFd,
) -> io::Result<()> {
    let file = fence.as_raw_fd();
    let (name, value) = match fences {
        Fences::Standard => ("IN_FENCE_FD", property::Value::SignedRange(file.into())),
        // Here 0 means that there is no fence.
        Fences::Qualcomm if file > 0 => (
            "input_fence",
            property::Value::UnsignedRange(u64::from(file.unsigned_abs())),
        ),
        _ => return Err(io::Error::other("the display cannot wait for this fence")),
    };
    request.add_property(plane, crate::get(&properties.plane, name)?, value);
    Ok(())
}

/// A dma-buf's handle on this card, with what AddFB2 wants to know.
struct Imported {
    handle: buffer::Handle,
    format: DrmFourcc,
    size: (u32, u32),
    modifier: Option<u64>,
    stride: u32,
    offset: u32,
}

impl PlanarBuffer for Imported {
    fn size(&self) -> (u32, u32) {
        self.size
    }
    fn format(&self) -> DrmFourcc {
        self.format
    }
    fn modifier(&self) -> Option<DrmModifier> {
        self.modifier.map(DrmModifier::from)
    }
    fn pitches(&self) -> [u32; 4] {
        [self.stride, 0, 0, 0]
    }
    fn handles(&self) -> [Option<buffer::Handle>; 4] {
        [Some(self.handle), None, None, None]
    }
    fn offsets(&self) -> [u32; 4] {
        [self.offset, 0, 0, 0]
    }
}

/// Reads `struct drm_format_modifier_blob`: a header, a list of formats, and a list of modifiers
/// that each say with 64 bits which of the formats, from `offset` on, they apply to.
fn standard_formats(blob: &[u8]) -> Vec<(u32, u64)> {
    let u32_at = |at: usize| {
        let bytes = blob.get(at..)?.first_chunk()?;
        Some(u32::from_ne_bytes(*bytes))
    };
    let u64_at = |at: usize| {
        let bytes = blob.get(at..)?.first_chunk()?;
        Some(u64::from_ne_bytes(*bytes))
    };
    let field = |index: usize| u32_at(index * 4).unwrap_or(0) as usize;
    let (formats, formats_at, modifiers, modifiers_at) = (field(2), field(3), field(4), field(5));
    let mut found = Vec::new();
    for index in 0..modifiers {
        let at = modifiers_at.saturating_add(index.saturating_mul(24));
        let (Some(bits), Some(first), Some(modifier)) = (
            u64_at(at),
            u32_at(at.saturating_add(8)),
            u64_at(at.saturating_add(16)),
        ) else {
            break;
        };
        for bit in (0..64).filter(|bit| bits & (1 << bit) != 0) {
            let format = first as usize + bit;
            if format < formats
                && let Some(format) = u32_at(formats_at.saturating_add(format * 4))
            {
                found.push((format, modifier));
            }
        }
    }
    found
}

/// Reads the text that Qualcomm's driver describes a plane with. The line "pixel_formats=" lists
/// them as "AB24", or "AB24/5/1" with the modifier's vendor and value in hexadecimal.
fn qualcomm_formats(text: &str) -> Vec<(u32, u64)> {
    let list = text
        .lines()
        .find_map(|line| line.strip_prefix("pixel_formats="));
    let parse = |word: &str| {
        let mut parts = word.split('/');
        let format = u32::from_le_bytes(parts.next()?.as_bytes().try_into().ok()?);
        let modifier = match (parts.next(), parts.next()) {
            (None, _) => 0,
            (Some(vendor), Some(value)) => {
                let number = |text| u64::from_str_radix(text, 16).ok();
                number(vendor)? << 56 | number(value)?
            }
            _ => return None,
        };
        Some((format, modifier))
    };
    let words = list.into_iter().flat_map(str::split_whitespace);
    words.filter_map(parse).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const AB24: u32 = u32::from_le_bytes(*b"AB24");
    const XR24: u32 = u32::from_le_bytes(*b"XR24");

    #[test]
    fn reads_the_standard_list() {
        let mut blob = Vec::new();
        for field in [1, 0, 2, 24, 2, 32, XR24, AB24] {
            blob.extend_from_slice(&u32::to_ne_bytes(field));
        }
        for (bits, modifier) in [(0b11_u64, 0_u64), (0b10, 0x0500_0000_0000_0001)] {
            blob.extend_from_slice(&bits.to_ne_bytes());
            blob.extend_from_slice(&0_u64.to_ne_bytes()); // offset and padding
            blob.extend_from_slice(&modifier.to_ne_bytes());
        }
        let expected = [(XR24, 0), (AB24, 0), (AB24, 0x0500_0000_0000_0001)];
        assert_eq!(standard_formats(&blob), expected);
        for length in 0..blob.len() {
            standard_formats(&blob[..length]); // cut off anywhere, it must not panic
        }
    }

    #[test]
    fn reads_qualcomms_list() {
        let text = "max_linewidth=5120\npixel_formats=AB24 AB24/5/1 XR24 bad/x/1 NV12/5\nmore=1\n";
        let expected = [(AB24, 0), (AB24, 0x0500_0000_0000_0001), (XR24, 0)];
        assert_eq!(qualcomm_formats(text), expected);
        assert_eq!(qualcomm_formats("other=1\n"), []);
    }
}
