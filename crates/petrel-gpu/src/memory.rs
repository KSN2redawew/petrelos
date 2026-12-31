// SPDX-License-Identifier: GPL-3.0-or-later

use std::ptr::NonNull;
use std::sync::Arc;

use ash::vk;

use crate::device::Inner;
use crate::{Error, Gpu, Result, Step};

impl Inner {
    /// A kind of memory out of `allowed` with all of `needed`, and `preferred` if there is one.
    pub fn memory_type(
        &self,
        allowed: u32,
        needed: vk::MemoryPropertyFlags,
        preferred: vk::MemoryPropertyFlags,
    ) -> Result<u32> {
        let types = self.memory.memory_types_as_slice();
        let find = |flags: vk::MemoryPropertyFlags| {
            (0..).zip(types).find_map(|(index, kind)| {
                (allowed & (1 << index) != 0 && kind.property_flags.contains(flags))
                    .then_some(index)
            })
        };
        find(needed | preferred)
            .or_else(|| find(needed))
            .ok_or_else(|| {
                let text = format!("the GPU has no memory with {needed:?} for this");
                Error::new("choose the kind of memory", text)
            })
    }
}

/// Memory that both the CPU and the GPU see, without extra steps to make writes visible.
pub struct HostBuffer {
    inner: Arc<Inner>,
    raw: vk::Buffer,
    memory: vk::DeviceMemory,
    bytes: NonNull<u8>,
    size: usize,
}

// SAFETY: the pointer is to memory that only this value owns, valid on every thread.
unsafe impl Send for HostBuffer {}

impl Gpu {
    /// `read` picks memory that is fast for the CPU to read.
    pub fn host_buffer(
        &self,
        size: usize,
        usage: vk::BufferUsageFlags,
        read: bool,
    ) -> Result<HostBuffer> {
        use vk::MemoryPropertyFlags as Flags;

        let inner = &self.inner;
        let info = vk::BufferCreateInfo::default()
            .size(size as u64)
            .usage(usage);
        // SAFETY: the info lives until the call returns.
        let raw = unsafe { inner.device.create_buffer(&info, None) }.step("vkCreateBuffer")?;
        // From here on, dropping this frees what was made.
        let mut buffer = HostBuffer {
            inner: Arc::clone(inner),
            raw,
            memory: vk::DeviceMemory::null(),
            bytes: NonNull::dangling(),
            size: 0,
        };
        // SAFETY: the buffer is the device's.
        let needs = unsafe { inner.device.get_buffer_memory_requirements(raw) };
        let kind = inner.memory_type(
            needs.memory_type_bits,
            Flags::HOST_VISIBLE | Flags::HOST_COHERENT,
            if read {
                Flags::HOST_CACHED
            } else {
                Flags::DEVICE_LOCAL
            },
        )?;
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(needs.size)
            .memory_type_index(kind);
        // SAFETY: the info lives until the call returns.
        buffer.memory = unsafe { inner.device.allocate_memory(&info, None) }
            .step("vkAllocateMemory (buffer)")?;
        // SAFETY: the memory is new, large enough and of an allowed kind.
        unsafe { inner.device.bind_buffer_memory(raw, buffer.memory, 0) }
            .step("vkBindBufferMemory")?;
        // SAFETY: the memory is visible to the CPU and not mapped yet.
        let pointer = unsafe {
            inner.device.map_memory(
                buffer.memory,
                0,
                vk::WHOLE_SIZE,
                vk::MemoryMapFlags::empty(),
            )
        }
        .step("vkMapMemory")?;
        buffer.bytes =
            NonNull::new(pointer.cast()).ok_or_else(|| Error::new("vkMapMemory", "no address"))?;
        buffer.size = size;
        // SAFETY: `size` bytes are mapped at the address. Zeros make reading them defined.
        unsafe { buffer.bytes.write_bytes(0, size) };
        Ok(buffer)
    }
}

impl HostBuffer {
    pub fn raw(&self) -> vk::Buffer {
        self.raw
    }

    /// The memory. The GPU must not be using it: wait for its work first.
    pub fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: `size` initialised bytes are mapped at the address until this is dropped, and
        // `self` is borrowed for as long as the slice.
        unsafe { std::slice::from_raw_parts_mut(self.bytes.as_ptr(), self.size) }
    }
}

impl Drop for HostBuffer {
    fn drop(&mut self) {
        // SAFETY: both are this value's own; freeing the memory also unmaps it. Handles that were
        // never made are null, which is allowed.
        unsafe {
            self.inner.device.destroy_buffer(self.raw, None);
            self.inner.device.free_memory(self.memory, None);
        }
    }
}
