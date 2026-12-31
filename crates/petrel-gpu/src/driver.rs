// SPDX-License-Identifier: GPL-3.0-or-later
//! Finds Vulkan: through the system's loader, or straight from a driver file.

use std::ffi::c_char;
use std::path::Path;

use ash::vk;
use libloading::os::unix::{Library, RTLD_LOCAL, RTLD_NOW};

use crate::{Error, Result, Step};

/// The path of a driver file, for systems without a Vulkan loader.
pub const DRIVER_VARIABLE: &str = "PETREL_VULKAN_DRIVER";

type Negotiate = unsafe extern "system" fn(*mut u32) -> vk::Result;
type GetInstanceProcAddr =
    unsafe extern "system" fn(vk::Instance, *const c_char) -> vk::PFN_vkVoidFunction;

pub fn load_system() -> Result<ash::Entry> {
    // SAFETY: loading runs the initialisers of the system's own Vulkan loader, which are sound.
    unsafe { ash::Entry::load() }.map_err(|error| {
        Error::new(
            "load the Vulkan loader",
            format!("{error}; {DRIVER_VARIABLE} can name a driver file instead"),
        )
    })
}

/// The library has to stay loaded for as long as the entry, and everything made from it, is used.
pub fn load_file(path: &Path) -> Result<(ash::Entry, Library)> {
    let text = |error: libloading::Error| format!("{}: {error}", path.display());
    // SAFETY: loading runs the driver's initialisers. The caller names a Vulkan driver on purpose.
    let library = unsafe { Library::open(Some(path), RTLD_NOW | RTLD_LOCAL) };
    let library = library.map_err(text).step("load the Vulkan driver")?;

    // Version 5 is the first that has all of Vulkan 1.1 and later through one function.
    // SAFETY: the type is the one the loader-driver interface gives this symbol.
    let negotiate =
        unsafe { library.get::<Negotiate>(b"vk_icdNegotiateLoaderICDInterfaceVersion") };
    let negotiate = negotiate.map_err(text).step("find the driver's entry")?;
    let mut version = 5;
    // SAFETY: the function reads and writes one u32, valid for the call.
    unsafe { negotiate(&raw mut version) }
        .result()
        .step("vk_icdNegotiateLoaderICDInterfaceVersion")?;
    if version < 2 {
        return Err(Error::new(
            "vk_icdNegotiateLoaderICDInterfaceVersion",
            format!("the driver only speaks version {version}"),
        ));
    }

    // SAFETY: as above.
    let get = unsafe { library.get::<GetInstanceProcAddr>(b"vk_icdGetInstanceProcAddr") };
    let get_instance_proc_addr = *get.map_err(text).step("find the driver's entry")?;
    // SAFETY: the driver's function follows the rules of vkGetInstanceProcAddr, and `library`,
    // returned along with the entry, keeps it loaded.
    let entry = unsafe {
        ash::Entry::from_static_fn(ash::StaticFn {
            get_instance_proc_addr,
        })
    };
    Ok((entry, library))
}
