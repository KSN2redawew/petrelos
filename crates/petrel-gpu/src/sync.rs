// SPDX-License-Identifier: GPL-3.0-or-later
//! Waiting: for the GPU on the CPU, and between the GPU and the display through sync files.

use std::os::fd::{BorrowedFd, FromRawFd, IntoRawFd, OwnedFd};
use std::sync::Arc;
use std::time::Duration;

use ash::vk;
use rustix::event::{PollFd, PollFlags, Timespec, poll};

use crate::device::Inner;
use crate::{Error, Gpu, Result, Step};

const SYNC_FILE: vk::ExternalSemaphoreHandleTypeFlags =
    vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD;

/// Signalled by one piece of work, waited for by another.
pub struct Semaphore {
    inner: Arc<Inner>,
    raw: vk::Semaphore,
    exports: bool,
}

/// A number that the GPU raises as it finishes work.
pub struct Timeline(Semaphore);

impl Gpu {
    /// Whether the end of the GPU's work can be handed to the display as a sync file.
    pub fn exports_sync_files(&self) -> bool {
        self.sync_file_features()
            .contains(vk::ExternalSemaphoreFeatureFlags::EXPORTABLE)
    }

    pub fn imports_sync_files(&self) -> bool {
        self.sync_file_features()
            .contains(vk::ExternalSemaphoreFeatureFlags::IMPORTABLE)
    }

    fn sync_file_features(&self) -> vk::ExternalSemaphoreFeatureFlags {
        if self.inner.external_semaphore.is_none() {
            return vk::ExternalSemaphoreFeatureFlags::empty();
        }
        let info = vk::PhysicalDeviceExternalSemaphoreInfo::default().handle_type(SYNC_FILE);
        let mut found = vk::ExternalSemaphoreProperties::default();
        // SAFETY: the physical device is the instance's; the structures live until it returns.
        unsafe {
            self.instance()
                .get_physical_device_external_semaphore_properties(
                    self.inner.physical,
                    &info,
                    &mut found,
                );
        }
        found.external_semaphore_features
    }

    /// A semaphore for one signal and one wait. It can become a sync file if the driver allows.
    pub fn semaphore(&self) -> Result<Semaphore> {
        let exports = self.exports_sync_files();
        let mut export = vk::ExportSemaphoreCreateInfo::default().handle_types(SYNC_FILE);
        let mut info = vk::SemaphoreCreateInfo::default();
        if exports {
            info = info.push_next(&mut export);
        }
        self.make_semaphore(&info, exports)
    }

    pub fn timeline(&self) -> Result<Timeline> {
        let mut kind = vk::SemaphoreTypeCreateInfo::default()
            .semaphore_type(vk::SemaphoreType::TIMELINE)
            .initial_value(0);
        let info = vk::SemaphoreCreateInfo::default().push_next(&mut kind);
        self.make_semaphore(&info, false).map(Timeline)
    }

    fn make_semaphore(&self, info: &vk::SemaphoreCreateInfo, exports: bool) -> Result<Semaphore> {
        // SAFETY: the info lives until the call returns.
        let raw =
            unsafe { self.inner.device.create_semaphore(info, None) }.step("vkCreateSemaphore")?;
        Ok(Semaphore {
            inner: Arc::clone(&self.inner),
            raw,
            exports,
        })
    }
}

impl Semaphore {
    pub fn raw(&self) -> vk::Semaphore {
        self.raw
    }

    /// Takes the pending signal out of the semaphore, as a file that becomes readable with it. The
    /// semaphore is then as new. `None` means that the work is already done.
    ///
    /// # Safety
    ///
    /// Work that signals the semaphore must have been submitted, and nothing else may wait for it.
    pub unsafe fn export_sync_file(&self) -> Result<Option<OwnedFd>> {
        const STEP: &str = "vkGetSemaphoreFdKHR (sync file)";
        let device = self.inner.external_semaphore.as_ref();
        let device = device
            .filter(|_| self.exports)
            .ok_or_else(|| Error::new(STEP, "the driver cannot export sync files"))?;
        let info = vk::SemaphoreGetFdInfoKHR::default()
            .semaphore(self.raw)
            .handle_type(SYNC_FILE);
        // SAFETY: the semaphore was made for this, and its signal is pending (see above).
        let file = unsafe { device.get_semaphore_fd(&info) }.step(STEP)?;
        // SAFETY: the driver gives the caller a new file, or -1 for work that is done.
        Ok((file >= 0).then(|| unsafe { OwnedFd::from_raw_fd(file) }))
    }

    /// Makes the next wait for the semaphore wait for the file instead.
    ///
    /// # Safety
    ///
    /// No submitted work may be using the semaphore.
    pub unsafe fn import_sync_file(&self, file: OwnedFd) -> Result<()> {
        const STEP: &str = "vkImportSemaphoreFdKHR (sync file)";
        let device = self.inner.external_semaphore.as_ref();
        let device =
            device.ok_or_else(|| Error::new(STEP, "the driver cannot import sync files"))?;
        let raw = file.into_raw_fd();
        let info = vk::ImportSemaphoreFdInfoKHR::default()
            .semaphore(self.raw)
            .flags(vk::SemaphoreImportFlags::TEMPORARY)
            .handle_type(SYNC_FILE)
            .fd(raw);
        // SAFETY: the file is a sync file by the caller's word, or the driver refuses it. The
        // semaphore is not in use.
        let result = unsafe { device.import_semaphore_fd(&info) };
        if result.is_err() {
            // SAFETY: the driver only takes the file over when it succeeds.
            drop(unsafe { OwnedFd::from_raw_fd(raw) });
        }
        result.step(STEP)
    }
}

impl Drop for Semaphore {
    fn drop(&mut self) {
        // SAFETY: the semaphore is this value's own. The device waits for work before it goes, but
        // here the owner must have waited: see `Timeline::wait`.
        unsafe { self.inner.device.destroy_semaphore(self.raw, None) };
    }
}

impl Timeline {
    pub fn raw(&self) -> vk::Semaphore {
        self.0.raw
    }

    pub fn value(&self) -> Result<u64> {
        // SAFETY: the semaphore is a timeline of this device.
        unsafe { self.0.inner.device.get_semaphore_counter_value(self.0.raw) }
            .step("vkGetSemaphoreCounterValue")
    }

    /// Waits until the GPU reached the value. False if that took longer than `limit`.
    pub fn wait(&self, value: u64, limit: Duration) -> Result<bool> {
        let (semaphores, values) = ([self.0.raw], [value]);
        let info = vk::SemaphoreWaitInfo::default()
            .semaphores(&semaphores)
            .values(&values);
        let limit = u64::try_from(limit.as_nanos()).unwrap_or(u64::MAX);
        // SAFETY: the semaphore is a timeline of this device; the info lives until it returns.
        match unsafe { self.0.inner.device.wait_semaphores(&info, limit) } {
            Ok(()) => Ok(true),
            Err(vk::Result::TIMEOUT) => Ok(false),
            Err(error) => Err(Error::new("vkWaitSemaphores", error)),
        }
    }
}

/// Waits on the CPU for a sync file, where the display cannot. False if that took too long.
pub fn wait_for_sync_file(file: BorrowedFd, limit: Duration) -> Result<bool> {
    let limit = Timespec::try_from(limit)
        .map_err(|_| Error::new("wait for a sync file", "the time limit is too long"))?;
    let mut files = [PollFd::new(&file, PollFlags::IN)];
    let ready = rustix::io::retry_on_intr(|| poll(&mut files, Some(&limit)));
    Ok(ready.step("poll (sync file)")? > 0)
}
