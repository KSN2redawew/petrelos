// SPDX-License-Identifier: GPL-3.0-or-later
//! The development USB gadget: a network link (NCM) and a serial port (ACM).
#![cfg(feature = "dev")]

use std::fs;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::thread;
use std::time::Duration;

use rustix::net::{AddressFamily, SocketType, socket};

use crate::log::log;

const GADGET: &str = "/sys/kernel/config/usb_gadget/petrel";
/// Made-up, locally administered addresses. The phone's gives it the fixed IPv6 link-local address
/// fe80::50:45ff:fe54:5201.
const PHONE_MAC: &str = "02:50:45:54:52:01";
const PC_MAC: &str = "02:50:45:54:52:02";

pub fn start() -> io::Result<()> {
    force_device_mode();
    let controller = wait_for_controller()?;
    for (path, value) in [
        // pid.codes' test IDs: for private use, not for products
        ("idVendor", "0x1209"),
        ("idProduct", "0x0001"),
        ("strings/0x409/manufacturer", "PetrelOS"),
        ("strings/0x409/product", "PetrelOS development"),
        ("strings/0x409/serialnumber", "petrel"),
        ("functions/ncm.usb0/dev_addr", PHONE_MAC),
        ("functions/ncm.usb0/host_addr", PC_MAC),
        ("configs/c.1/strings/0x409/configuration", "development"),
    ] {
        let path = Path::new(GADGET).join(path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, value).map_err(|error| {
            io::Error::new(error.kind(), format!("{}: {error}", path.display()))
        })?;
    }
    fs::create_dir_all(format!("{GADGET}/functions/acm.usb0"))?;
    for function in ["ncm.usb0", "acm.usb0"] {
        symlink(
            format!("{GADGET}/functions/{function}"),
            format!("{GADGET}/configs/c.1/{function}"),
        )?;
    }
    fs::write(format!("{GADGET}/UDC"), &controller)?;
    let interface = fs::read_to_string(format!("{GADGET}/functions/ncm.usb0/ifname"))?;
    bring_up(interface.trim())?;
    log!(
        "usb: gadget on {controller}, network interface {}",
        interface.trim()
    );
    Ok(())
}

/// The driver normally learns the cable's role from the charger firmware, which is on the phone's
/// storage. Tell it directly instead.
fn force_device_mode() {
    let Ok(devices) = fs::read_dir("/sys/bus/platform/drivers/msm-dwc3") else {
        return; // not this phone (QEMU)
    };
    for device in devices.flatten() {
        let mode = device.path().join("mode");
        if mode.exists() {
            match fs::write(&mode, "peripheral") {
                Ok(()) => log!("usb: {} set to device mode", mode.display()),
                Err(error) => log!("usb: {}: {error}", mode.display()),
            }
        }
    }
}

fn wait_for_controller() -> io::Result<String> {
    for _ in 0..100 {
        if let Some(entry) = fs::read_dir("/sys/class/udc")?.flatten().next() {
            return Ok(entry.file_name().to_string_lossy().into_owned());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(io::Error::other("no USB device controller after 10 s"))
}

fn bring_up(interface: &str) -> io::Result<()> {
    let socket = socket(AddressFamily::INET6, SocketType::DGRAM, None)?;
    // SAFETY: ifreq is plain data, for which all zeroes is a valid value.
    let mut request: libc::ifreq = unsafe { std::mem::zeroed() };
    if interface.len() >= request.ifr_name.len() {
        return Err(io::Error::other("interface name too long"));
    }
    for (to, from) in request.ifr_name.iter_mut().zip(interface.bytes()) {
        *to = from as libc::c_char;
    }
    request.ifr_ifru.ifru_flags = libc::IFF_UP as libc::c_short;
    // SAFETY: SIOCSIFFLAGS reads an ifreq, which is initialised and outlives the call.
    if unsafe {
        libc::ioctl(
            socket.as_raw_fd(),
            libc::SIOCSIFFLAGS as _,
            &raw const request,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
