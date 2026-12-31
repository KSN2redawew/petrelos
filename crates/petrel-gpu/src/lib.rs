// SPDX-License-Identifier: GPL-3.0-or-later
//! The GPU, through Vulkan 1.3, and pictures that it shares with the display.
//!
//! On a PC the system's Vulkan loader finds the driver. The phone has no loader: there the driver
//! file is opened directly (see [`Options::driver`]).

mod device;
mod driver;
mod error;
mod image;
mod memory;
mod sync;

pub use ash;

pub use device::{Accept, Gpu, Options};
pub use driver::DRIVER_VARIABLE;
pub use error::{Cause, Error, Result, Step};
pub use image::{Format, Image, LINEAR, SharedImage};
pub use memory::HostBuffer;
pub use sync::{Semaphore, Timeline, wait_for_sync_file};
