// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures to draw into: private ones, and ones in memory that the display reads too.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, FromRawFd, OwnedFd};
use std::sync::Arc;
use std::time::Duration;

use ash::vk;
use rustix::mm::{MapFlags, ProtFlags, mmap, munmap};

use crate::device::Inner;
use crate::{Error, Gpu, Result, Step};

/// The layout modifier of plain rows of pixels, `DRM_FORMAT_MOD_LINEAR`.
pub const LINEAR: u64 = 0;

/// A pixel format under its DRM name, which lists the channels from the highest bits down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Xrgb8888,
    Argb8888,
    /// Qualcomm's display takes compressed pictures only with red in the lowest byte.
    Xbgr8888,
    Abgr8888,
}

impl Format {
    pub const ALL: [Self; 4] = [
        Self::Xrgb8888,
        Self::Argb8888,
        Self::Xbgr8888,
        Self::Abgr8888,
    ];

    /// The code that DRM uses.
    pub const fn fourcc(self) -> u32 {
        u32::from_le_bytes(match self {
            Self::Xrgb8888 => *b"XR24",
            Self::Argb8888 => *b"AR24",
            Self::Xbgr8888 => *b"XB24",
            Self::Abgr8888 => *b"AB24",
        })
    }

    pub const fn vulkan(self) -> vk::Format {
        match self {
            Self::Xrgb8888 | Self::Argb8888 => vk::Format::B8G8R8A8_UNORM,
            Self::Xbgr8888 | Self::Abgr8888 => vk::Format::R8G8B8A8_UNORM,
        }
    }
}

/// A picture that only the GPU uses, with a view of all of it.
pub struct Image {
    inner: Arc<Inner>,
    raw: vk::Image,
    view: vk::ImageView,
    memory: vk::DeviceMemory,
    size: vk::Extent2D,
}

/// A picture that the GPU draws and another device reads, as a dma-buf.
pub struct SharedImage {
    image: Image,
    file: OwnedFd,
    format: Format,
    modifier: u64,
    layout: vk::SubresourceLayout,
}

const DMA_BUF: vk::ExternalMemoryHandleTypeFlags = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;

/// All of a simple picture.
const WHOLE: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: 1,
};

fn description(
    format: vk::Format,
    (width, height): (u32, u32),
    usage: vk::ImageUsageFlags,
) -> vk::ImageCreateInfo<'static> {
    vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(format)
        .extent(vk::Extent3D {
            width,
            height,
            depth: 1,
        })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .usage(usage)
}

impl Gpu {
    pub fn image(
        &self,
        format: vk::Format,
        size: (u32, u32),
        usage: vk::ImageUsageFlags,
    ) -> Result<Image> {
        let info = description(format, size, usage).tiling(vk::ImageTiling::OPTIMAL);
        self.make_image(&info, false)
    }

    /// The memory layouts, as DRM modifiers, that the GPU can draw into with `usage` and share as
    /// one plane. Linear is among them on every driver seen so far.
    pub fn modifiers(
        &self,
        format: Format,
        size: (u32, u32),
        usage: vk::ImageUsageFlags,
    ) -> Result<Vec<u64>> {
        if !self.shares_images() {
            return Err(Error::new(
                "list the shareable layouts",
                "the driver cannot share pictures",
            ));
        }
        let (instance, physical) = (self.instance(), self.physical_device());
        let list = |entries: &mut Vec<vk::DrmFormatModifierPropertiesEXT>| {
            let mut found = vk::DrmFormatModifierPropertiesListEXT::default();
            if !entries.is_empty() {
                found = found.drm_format_modifier_properties(entries);
            }
            let mut all = vk::FormatProperties2::default().push_next(&mut found);
            // SAFETY: the physical device is the instance's; the list has the length it claims.
            unsafe {
                instance.get_physical_device_format_properties2(
                    physical,
                    format.vulkan(),
                    &mut all,
                );
            }
            found.drm_format_modifier_count as usize
        };
        let count = list(&mut Vec::new());
        let mut entries = vec![vk::DrmFormatModifierPropertiesEXT::default(); count];
        let count = list(&mut entries).min(count);
        entries.truncate(count);

        let mut usable = Vec::new();
        for entry in entries {
            if entry.drm_format_modifier_plane_count == 1
                && entry
                    .drm_format_modifier_tiling_features
                    .contains(vk::FormatFeatureFlags::COLOR_ATTACHMENT)
                && self.exports(format, size, usage, entry.drm_format_modifier)?
            {
                usable.push(entry.drm_format_modifier);
            }
        }
        Ok(usable)
    }

    /// Whether pictures with this modifier can be made and exported.
    fn exports(
        &self,
        format: Format,
        size: (u32, u32),
        usage: vk::ImageUsageFlags,
        modifier: u64,
    ) -> Result<bool> {
        let mut layout = vk::PhysicalDeviceImageDrmFormatModifierInfoEXT::default()
            .drm_format_modifier(modifier)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let mut external =
            vk::PhysicalDeviceExternalImageFormatInfo::default().handle_type(DMA_BUF);
        let info = vk::PhysicalDeviceImageFormatInfo2::default()
            .format(format.vulkan())
            .ty(vk::ImageType::TYPE_2D)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .usage(usage)
            .push_next(&mut external)
            .push_next(&mut layout);
        let mut shared = vk::ExternalImageFormatProperties::default();
        let mut found = vk::ImageFormatProperties2::default().push_next(&mut shared);
        // SAFETY: the physical device is the instance's; the structures live until it returns.
        let result = unsafe {
            self.instance()
                .get_physical_device_image_format_properties2(
                    self.physical_device(),
                    &info,
                    &mut found,
                )
        };
        match result {
            Err(vk::Result::ERROR_FORMAT_NOT_SUPPORTED) => return Ok(false),
            result => result.step("vkGetPhysicalDeviceImageFormatProperties2")?,
        }
        let most = found.image_format_properties.max_extent;
        let features = shared.external_memory_properties.external_memory_features;
        Ok(size.0 <= most.width
            && size.1 <= most.height
            && features.contains(vk::ExternalMemoryFeatureFlags::EXPORTABLE))
    }

    /// Makes a picture to share, in the layout that the driver likes best of `modifiers`. All of
    /// them must be ones that `Gpu::modifiers` gave for the same arguments.
    pub fn shared_image(
        &self,
        format: Format,
        size: (u32, u32),
        usage: vk::ImageUsageFlags,
        modifiers: &[u64],
    ) -> Result<SharedImage> {
        const SHARE: &str = "make a shared picture";
        let usable = self.modifiers(format, size, usage)?;
        if modifiers.is_empty() || !modifiers.iter().all(|modifier| usable.contains(modifier)) {
            let text = format!("asked for the layouts {modifiers:x?}, the GPU has {usable:x?}");
            return Err(Error::new(SHARE, text));
        }
        let inner = &self.inner;
        let (Some(memory), Some(layouts)) = (&inner.external_memory, &inner.modifiers) else {
            return Err(Error::new(SHARE, "the driver cannot share pictures"));
        };

        let mut external = vk::ExternalMemoryImageCreateInfo::default().handle_types(DMA_BUF);
        let mut list =
            vk::ImageDrmFormatModifierListCreateInfoEXT::default().drm_format_modifiers(modifiers);
        let info = description(format.vulkan(), size, usage)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .push_next(&mut external)
            .push_next(&mut list);
        let image = self.make_image(&info, true)?;

        let mut chosen = vk::ImageDrmFormatModifierPropertiesEXT::default();
        // SAFETY: the image was made with a list of modifiers.
        unsafe { layouts.get_image_drm_format_modifier_properties(image.raw, &mut chosen) }
            .step("vkGetImageDrmFormatModifierPropertiesEXT")?;
        let plane =
            vk::ImageSubresource::default().aspect_mask(vk::ImageAspectFlags::MEMORY_PLANE_0_EXT);
        // SAFETY: for such an image, the aspect names the first plane of its memory.
        let layout = unsafe { inner.device.get_image_subresource_layout(image.raw, plane) };
        let info = vk::MemoryGetFdInfoKHR::default()
            .memory(image.memory)
            .handle_type(DMA_BUF);
        // SAFETY: the memory was allocated for export as a dma-buf.
        let file = unsafe { memory.get_memory_fd(&info) }.step("vkGetMemoryFdKHR (dma-buf)")?;
        // SAFETY: the driver gives the caller a new file.
        let file = unsafe { OwnedFd::from_raw_fd(file) };
        Ok(SharedImage {
            image,
            file,
            format,
            modifier: chosen.drm_format_modifier,
            layout,
        })
    }

    fn make_image(&self, info: &vk::ImageCreateInfo, export: bool) -> Result<Image> {
        let device = &self.inner.device;
        // SAFETY: the info lives until the call returns.
        let raw = unsafe { device.create_image(info, None) }.step("vkCreateImage")?;
        // From here on, dropping this frees what was made.
        let mut image = Image {
            inner: Arc::clone(&self.inner),
            raw,
            view: vk::ImageView::null(),
            memory: vk::DeviceMemory::null(),
            size: vk::Extent2D {
                width: info.extent.width,
                height: info.extent.height,
            },
        };
        // SAFETY: the image is the device's.
        let needs = unsafe { device.get_image_memory_requirements(raw) };
        let kind = self.inner.memory_type(
            needs.memory_type_bits,
            vk::MemoryPropertyFlags::empty(),
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
        )?;
        let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(raw);
        let mut exported = vk::ExportMemoryAllocateInfo::default().handle_types(DMA_BUF);
        let mut allocation = vk::MemoryAllocateInfo::default()
            .allocation_size(needs.size)
            .memory_type_index(kind)
            .push_next(&mut dedicated);
        if export {
            allocation = allocation.push_next(&mut exported);
        }
        // SAFETY: the info lives until the call returns.
        image.memory = unsafe { device.allocate_memory(&allocation, None) }.step(if export {
            "vkAllocateMemory (shared picture)"
        } else {
            "vkAllocateMemory (picture)"
        })?;
        // SAFETY: the memory is new, large enough and of an allowed kind.
        unsafe { device.bind_image_memory(raw, image.memory, 0) }.step("vkBindImageMemory")?;
        let info = vk::ImageViewCreateInfo::default()
            .image(raw)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(info.format)
            .subresource_range(WHOLE);
        // SAFETY: the image has its memory, and the info lives until the call returns.
        image.view = unsafe { device.create_image_view(&info, None) }.step("vkCreateImageView")?;
        Ok(image)
    }

    /// Copies a shared picture back through the GPU, waiting for it: rows of 4-byte pixels without
    /// gaps, as they are in memory. Takes some frames.
    pub fn read(&self, picture: &SharedImage) -> Result<Vec<u8>> {
        let device = self.device();
        let size = picture.size();
        let bytes = size.width as usize * size.height as usize * 4;
        let mut buffer = self.host_buffer(bytes, vk::BufferUsageFlags::TRANSFER_DST, true)?;

        let info = vk::CommandPoolCreateInfo::default().queue_family_index(self.queue_family());
        // SAFETY: the info lives until the call returns.
        let pool =
            unsafe { device.create_command_pool(&info, None) }.step("vkCreateCommandPool")?;
        let done = self.timeline()?;
        let work = || -> Result<()> {
            let info = vk::CommandBufferAllocateInfo::default()
                .command_pool(pool)
                .command_buffer_count(1);
            // SAFETY: the pool is new and only used here.
            let commands = unsafe { device.allocate_command_buffers(&info) }
                .step("vkAllocateCommandBuffers")?[0];
            let begin = vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            let region = vk::BufferImageCopy::default()
                .image_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .image_extent(size.into());
            let visible = [vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COPY)
                .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::HOST)
                .dst_access_mask(vk::AccessFlags2::HOST_READ)];
            // SAFETY: the commands are recorded in order, on objects that live until the wait
            // below. The buffer has room for every pixel.
            unsafe {
                device
                    .begin_command_buffer(commands, &begin)
                    .step("vkBeginCommandBuffer")?;
                picture.take_back(commands);
                device.cmd_copy_image_to_buffer(
                    commands,
                    picture.raw(),
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    buffer.raw(),
                    &[region],
                );
                device.cmd_pipeline_barrier2(
                    commands,
                    &vk::DependencyInfo::default().memory_barriers(&visible),
                );
                picture.hand_over(
                    commands,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    vk::PipelineStageFlags2::COPY,
                    vk::AccessFlags2::NONE,
                );
                device
                    .end_command_buffer(commands)
                    .step("vkEndCommandBuffer")?;
            }
            let commands = [vk::CommandBufferSubmitInfo::default().command_buffer(commands)];
            let signals = [vk::SemaphoreSubmitInfo::default()
                .semaphore(done.raw())
                .value(1)
                .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)];
            let submit = [vk::SubmitInfo2::default()
                .command_buffer_infos(&commands)
                .signal_semaphore_infos(&signals)];
            // SAFETY: the queue is locked, and all that is submitted lives until the wait.
            unsafe { device.queue_submit2(*self.queue(), &submit, vk::Fence::null()) }
                .step("vkQueueSubmit2 (read back)")?;
            if !done.wait(1, Duration::from_secs(10))? {
                return Err(Error::new("read back", "the GPU took more than 10 s"));
            }
            Ok(())
        };
        let result = work();
        if result.is_err() {
            // Something may still be running: nothing it uses may go before it ends.
            // SAFETY: a plain wait.
            let _ = unsafe { device.device_wait_idle() };
        }
        // SAFETY: the work is done, or was never submitted.
        unsafe { device.destroy_command_pool(pool, None) };
        result?;
        Ok(buffer.bytes().to_vec())
    }
}

impl Image {
    pub fn raw(&self) -> vk::Image {
        self.raw
    }

    pub fn view(&self) -> vk::ImageView {
        self.view
    }

    pub fn size(&self) -> vk::Extent2D {
        self.size
    }

    /// Everything of it, for barriers.
    pub fn whole(&self) -> vk::ImageSubresourceRange {
        WHOLE
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        // SAFETY: all three are this value's own; the owner must have waited for the GPU's work on
        // them. Handles that were never made are null, which is allowed.
        unsafe {
            self.inner.device.destroy_image_view(self.view, None);
            self.inner.device.destroy_image(self.raw, None);
            self.inner.device.free_memory(self.memory, None);
        }
    }
}

impl SharedImage {
    pub fn raw(&self) -> vk::Image {
        self.image.raw
    }

    pub fn view(&self) -> vk::ImageView {
        self.image.view
    }

    pub fn size(&self) -> vk::Extent2D {
        self.image.size
    }

    pub fn format(&self) -> Format {
        self.format
    }

    /// How the pixels lie in memory, as a DRM modifier.
    pub fn modifier(&self) -> u64 {
        self.modifier
    }

    /// Bytes from one row to the next.
    pub fn stride(&self) -> u32 {
        self.layout.row_pitch as u32
    }

    /// Bytes before the first row.
    pub fn offset(&self) -> u32 {
        self.layout.offset as u32
    }

    /// Records that drawing starts. What was in the picture is lost.
    ///
    /// # Safety
    ///
    /// `commands` must be recording for this picture's GPU, outside of rendering.
    pub unsafe fn start_drawing(&self, commands: vk::CommandBuffer) {
        let barrier = vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
            .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
            .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);
        // SAFETY: passed on to the caller.
        unsafe { self.barrier(commands, barrier) };
    }

    /// Records that drawing is over, and gives the picture to the display.
    ///
    /// # Safety
    ///
    /// As for `start_drawing`, which must come before in the same or in earlier work.
    pub unsafe fn finish_drawing(&self, commands: vk::CommandBuffer) {
        // SAFETY: passed on to the caller.
        unsafe {
            self.hand_over(
                commands,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
            );
        }
    }

    /// # Safety
    ///
    /// `commands` must be recording for this picture's GPU, and the picture be in the layout `from`.
    unsafe fn hand_over(
        &self,
        commands: vk::CommandBuffer,
        from: vk::ImageLayout,
        stage: vk::PipelineStageFlags2,
        access: vk::AccessFlags2,
    ) {
        let barrier = vk::ImageMemoryBarrier2::default()
            .src_stage_mask(stage)
            .src_access_mask(access)
            .old_layout(from)
            .new_layout(vk::ImageLayout::GENERAL);
        let (from, to) = match self.image.inner.outside {
            vk::QUEUE_FAMILY_IGNORED => (vk::QUEUE_FAMILY_IGNORED, vk::QUEUE_FAMILY_IGNORED),
            outside => (self.image.inner.family, outside),
        };
        let barrier = barrier
            .src_queue_family_index(from)
            .dst_queue_family_index(to);
        // SAFETY: passed on to the caller.
        unsafe { self.barrier(commands, barrier) };
    }

    /// Records the way back from `finish_drawing`, for copying the picture.
    ///
    /// # Safety
    ///
    /// `commands` must be recording for this picture's GPU, and the picture have been handed over.
    unsafe fn take_back(&self, commands: vk::CommandBuffer) {
        let (from, to) = match self.image.inner.outside {
            vk::QUEUE_FAMILY_IGNORED => (vk::QUEUE_FAMILY_IGNORED, vk::QUEUE_FAMILY_IGNORED),
            outside => (outside, self.image.inner.family),
        };
        let barrier = vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
            .dst_stage_mask(vk::PipelineStageFlags2::COPY)
            .dst_access_mask(vk::AccessFlags2::TRANSFER_READ)
            .old_layout(vk::ImageLayout::GENERAL)
            .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .src_queue_family_index(from)
            .dst_queue_family_index(to);
        // SAFETY: passed on to the caller.
        unsafe { self.barrier(commands, barrier) };
    }

    /// # Safety
    ///
    /// `commands` must be recording for this picture's GPU, and the barrier fit the picture's state.
    unsafe fn barrier(&self, commands: vk::CommandBuffer, barrier: vk::ImageMemoryBarrier2) {
        let barriers = [barrier.image(self.image.raw).subresource_range(WHOLE)];
        let info = vk::DependencyInfo::default().image_memory_barriers(&barriers);
        // SAFETY: passed on to the caller.
        unsafe {
            self.image
                .inner
                .device
                .cmd_pipeline_barrier2(commands, &info)
        };
    }

    /// Reads a linear picture as the display does: from the dma-buf, without Vulkan. The GPU's work
    /// on it must be done. Rows of 4-byte pixels without gaps.
    pub fn read_memory(&self) -> Result<Vec<u8>> {
        const STEP: &str = "read the dma-buf";
        if self.modifier != LINEAR {
            return Err(Error::new(STEP, "only linear pictures can be read"));
        }
        let row = self.image.size.width as usize * 4;
        let (stride, offset) = (self.stride() as usize, self.offset() as usize);
        let rows = self.image.size.height as usize;
        let length = offset + stride * (rows - 1) + row;
        let size = rustix::fs::seek(&self.file, rustix::fs::SeekFrom::End(0));
        let size = size.step("lseek (dma-buf)")?;
        if size < length as u64 {
            let text = format!("it has {size} bytes, the picture needs {length}");
            return Err(Error::new(STEP, text));
        }
        // SAFETY: a new mapping at an address that the kernel chooses.
        let start = unsafe {
            mmap(
                std::ptr::null_mut(),
                length,
                ProtFlags::READ,
                MapFlags::SHARED,
                &self.file,
                0,
            )
        }
        .step("mmap (dma-buf)")?;
        let mut pixels = Vec::with_capacity(row * rows);
        let result = access(&self.file, true).step("DMA_BUF_IOCTL_SYNC");
        if result.is_ok() {
            // SAFETY: `length` bytes are mapped until munmap below, and nothing writes to them.
            let bytes = unsafe { std::slice::from_raw_parts(start.cast::<u8>(), length) };
            for line in bytes[offset..].chunks(stride) {
                pixels.extend_from_slice(&line[..row]);
            }
        }
        let end = access(&self.file, false).step("DMA_BUF_IOCTL_SYNC");
        // SAFETY: the mapping from above; `bytes` is gone.
        unsafe { munmap(start, length) }.step("munmap (dma-buf)")?;
        result.and(end).map(|()| pixels)
    }
}

/// The dma-buf.
impl AsFd for SharedImage {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }
}

/// Tells the memory's owner that the CPU starts or stops reading, so that caches are right.
fn access(file: &OwnedFd, start: bool) -> io::Result<()> {
    use rustix::ioctl::{Setter, ioctl, opcode};

    const READ: u64 = 1;
    const END: u64 = 1 << 2;
    const SYNC: rustix::ioctl::Opcode = opcode::write::<u64>(b'b', 0);
    let flags = if start { READ } else { READ | END };
    // SAFETY: DMA_BUF_IOCTL_SYNC reads one u64 of flags.
    let call = || unsafe { ioctl(file, Setter::<SYNC, u64>::new(flags)) };
    Ok(rustix::io::retry_on_intr(call)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_have_their_drm_codes() {
        // From include/uapi/drm/drm_fourcc.h.
        assert_eq!(Format::Xrgb8888.fourcc(), 0x3432_5258);
        assert_eq!(Format::Abgr8888.fourcc(), 0x3432_4241);
        assert_eq!(Format::Argb8888.vulkan(), vk::Format::B8G8R8A8_UNORM);
    }
}
