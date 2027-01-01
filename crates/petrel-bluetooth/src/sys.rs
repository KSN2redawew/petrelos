// SPDX-License-Identifier: GPL-3.0-or-later
//! The sockets and requests that neither std nor rustix has. All `unsafe` of this crate is here.

use std::ffi::{c_int, c_ulong};
use std::fs::File;
use std::io;
use std::mem;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};

use crate::address::Address;

fn check(result: c_int) -> io::Result<c_int> {
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(result)
}

/// A request whose argument is a number, not a pointer.
fn request(fd: BorrowedFd, request: c_ulong, value: c_int) -> io::Result<c_int> {
    // SAFETY: the callers below only pass requests that take a number, so the kernel follows no
    // pointer.
    check(unsafe { libc::ioctl(fd.as_raw_fd(), request as _, c_ulong::from(value as u32)) })
}

/// Switches the chip's power. The one request that is ever sent to `/dev/btpower`, and only with
/// these two values: its others can write to cells that keep their contents or stop the kernel.
pub fn chip_power(device: &File, on: bool) -> io::Result<()> {
    const BT_POWER: c_ulong = 0xbfad;
    request(device.as_fd(), BT_POWER, c_int::from(on))?;
    Ok(())
}

/// Tells Qualcomm's serial driver to keep the port's clocks on. Otherwise it sleeps 150 ms after the
/// last byte, and then drops what arrives until it sees the wake byte of the in-band sleep that we
/// switch off. Other ports do not know this and need none of it.
pub fn keep_port_awake(port: &OwnedFd, awake: bool) -> io::Result<()> {
    const TIOCPMGET: c_ulong = 0x54ed;
    const TIOCPMPUT: c_ulong = 0x54ee;
    match request(port.as_fd(), if awake { TIOCPMGET } else { TIOCPMPUT }, 0) {
        Err(error) if error.raw_os_error() == Some(libc::ENOTTY) => {
            if awake {
                eprintln!("bluetooth: serial port does not support TIOCPMGET");
            }
            Ok(())
        }
        Err(error) => Err(error),
        Ok(_) => Ok(()),
    }
}

/// Lets the chip send (RTS), or not. A pseudo-terminal does not have this line.
pub fn set_ready(port: &OwnedFd, ready: bool) -> io::Result<()> {
    let line: c_int = libc::TIOCM_RTS;
    let request = if ready {
        libc::TIOCMBIS
    } else {
        libc::TIOCMBIC
    };
    // SAFETY: the kernel reads one int, which lives through the call.
    match check(unsafe { libc::ioctl(port.as_raw_fd(), request, &raw const line) }) {
        Err(error) if error.raw_os_error() != Some(libc::ENOTTY) => Err(error),
        _ => Ok(()),
    }
}

const N_TTY: c_int = 0;
const N_HCI: c_int = 15;

fn set_discipline(port: &OwnedFd, discipline: c_int) -> io::Result<()> {
    // SAFETY: the kernel reads one int, which lives through the call.
    check(unsafe { libc::ioctl(port.as_raw_fd(), libc::TIOCSETD, &raw const discipline) })?;
    Ok(())
}

/// Hands the port to the kernel's Bluetooth. Gives the number of the controller that appears.
pub fn attach(port: &OwnedFd) -> io::Result<u16> {
    const HCIUARTSETPROTO: c_ulong = 0x4004_55c8;
    const HCIUARTGETDEVICE: c_ulong = 0x8004_55ca;
    const H4: c_int = 0;
    set_discipline(port, N_HCI)?;
    // Despite their names, both take their argument as a number.
    let index = request(port.as_fd(), HCIUARTSETPROTO, H4)
        .and_then(|_| request(port.as_fd(), HCIUARTGETDEVICE, 0))
        .and_then(|index| u16::try_from(index).map_err(io::Error::other));
    if index.is_err() {
        let _ = set_discipline(port, N_TTY);
    }
    index
}

/// Takes it back. The controller vanishes.
pub fn detach(port: &OwnedFd) -> io::Result<()> {
    set_discipline(port, N_TTY)
}

fn length(length: usize) -> libc::socklen_t {
    libc::socklen_t::try_from(length).expect("addresses and options are short")
}

const BTPROTO_L2CAP: c_int = 0;
const BTPROTO_HCI: c_int = 1;
const BTPROTO_HIDP: c_int = 6;

fn socket(kind: c_int, protocol: c_int) -> io::Result<OwnedFd> {
    let kind = kind | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK;
    // SAFETY: takes numbers only.
    let fd = check(unsafe { libc::socket(libc::AF_BLUETOOTH, kind, protocol) })?;
    // SAFETY: the kernel has just made this descriptor, and nobody else has it.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// The kernel's structures for addresses.
trait SocketAddress: Copy {}

#[repr(C)]
#[derive(Clone, Copy)]
struct ControlAddress {
    family: u16,
    device: u16,
    channel: u16,
}
impl SocketAddress for ControlAddress {}

/// `struct sockaddr_l2`. The numbers are little-endian on every machine.
#[repr(C)]
#[derive(Clone, Copy)]
struct ChannelAddress {
    family: u16,
    port: u16,
    address: [u8; 6],
    channel: u16,
    kind: u8,
}
impl SocketAddress for ChannelAddress {}

impl ChannelAddress {
    fn new(to: Address, place: Place) -> Self {
        let (port, channel): (u16, u16) = match place {
            Place::Port(port) => (port, 0),
            Place::Attributes => (0, 4),
        };
        Self {
            family: libc::AF_BLUETOOTH as u16,
            port: port.to_le(),
            address: to.bytes,
            channel: channel.to_le(),
            kind: to.kind as u8,
        }
    }
}

fn bind<A: SocketAddress>(fd: &OwnedFd, address: &A) -> io::Result<()> {
    let size = length(size_of::<A>());
    // SAFETY: the pointer and the size are those of one structure, which lives through the call.
    check(unsafe { libc::bind(fd.as_raw_fd(), (&raw const *address).cast(), size) })?;
    Ok(())
}

/// The kernel's management of Bluetooth, for all controllers.
pub fn control() -> io::Result<OwnedFd> {
    let fd = socket(libc::SOCK_RAW, BTPROTO_HCI)?;
    let address = ControlAddress {
        family: libc::AF_BLUETOOTH as u16,
        device: 0xffff,
        channel: 3,
    };
    bind(&fd, &address)?;
    Ok(fd)
}

/// Where a connection ends in a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Port(u16),
    /// The fixed channel for attributes that every Low Energy connection has.
    Attributes,
}

/// A socket for a connection from our own address, not connected yet.
fn channel(own: Address, place: Place, encrypted: bool) -> io::Result<OwnedFd> {
    const SOL_BLUETOOTH: c_int = 274;
    const BT_SECURITY: c_int = 4;
    // Medium: encrypted, with a key from pairing.
    let level: [u8; 2] = [if encrypted { 2 } else { 1 }, 0];
    let fd = socket(libc::SOCK_SEQPACKET, BTPROTO_L2CAP)?;
    bind(&fd, &ChannelAddress::new(own, place))?;
    let size = length(level.len());
    // SAFETY: the kernel copies `size` bytes, and `level` has as many.
    check(unsafe {
        let level = level.as_ptr().cast();
        libc::setsockopt(fd.as_raw_fd(), SOL_BLUETOOTH, BT_SECURITY, level, size)
    })?;
    Ok(fd)
}

/// Starts to connect. It is done when the socket can be written, and then `failure` tells how.
pub fn connect(own: Address, to: Address, place: Place, encrypted: bool) -> io::Result<OwnedFd> {
    // A port of our own is only for listening.
    let from = match place {
        Place::Port(_) => Place::Port(0),
        Place::Attributes => Place::Attributes,
    };
    let fd = channel(own, from, encrypted)?;
    let address = ChannelAddress::new(to, place);
    let size = length(size_of_val(&address));
    // SAFETY: the pointer and the size are those of one structure, which lives through the call.
    let result = unsafe { libc::connect(fd.as_raw_fd(), (&raw const address).cast(), size) };
    match check(result) {
        Err(error) if error.raw_os_error() != Some(libc::EINPROGRESS) => Err(error),
        _ => Ok(fd),
    }
}

/// Waits for devices that connect by themselves.
pub fn listen(own: Address, place: Place) -> io::Result<OwnedFd> {
    let fd = channel(own, place, true)?;
    // SAFETY: takes numbers only.
    check(unsafe { libc::listen(fd.as_raw_fd(), 4) })?;
    Ok(fd)
}

/// The next connection and whose it is. None if there is none.
pub fn accept(listener: &OwnedFd) -> io::Result<Option<(OwnedFd, [u8; 6])>> {
    // SAFETY: zeros are a value of this structure.
    let mut address: ChannelAddress = unsafe { mem::zeroed() };
    let mut size = length(size_of_val(&address));
    let flags = libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK;
    // SAFETY: the kernel writes at most `size` bytes into `address`, and every bit pattern is a
    // value of it.
    let result = check(unsafe {
        let address = (&raw mut address).cast();
        libc::accept4(listener.as_raw_fd(), address, &mut size, flags)
    });
    match result {
        // SAFETY: the kernel has just made this descriptor, and nobody else has it.
        Ok(fd) => Ok(Some((unsafe { OwnedFd::from_raw_fd(fd) }, address.address))),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
        Err(error) => Err(error),
    }
}

/// Why connecting did not work, or a connection broke.
pub fn failure(socket: &OwnedFd) -> io::Result<()> {
    let mut code: c_int = 0;
    let mut size = length(size_of_val(&code));
    // SAFETY: the kernel writes at most `size` bytes into `code`, which has as many.
    check(unsafe {
        let code = (&raw mut code).cast();
        let raw = socket.as_raw_fd();
        libc::getsockopt(raw, libc::SOL_SOCKET, libc::SO_ERROR, code, &mut size)
    })?;
    match code {
        0 => Ok(()),
        code => Err(io::Error::from_raw_os_error(code)),
    }
}

/// `struct hidp_connadd_req`.
#[repr(C)]
struct NewInput {
    control: c_int,
    interrupt: c_int,
    parser: u16,
    descriptor_size: u16,
    descriptor: *const u8,
    country: u8,
    subclass: u8,
    vendor: u16,
    product: u16,
    version: u16,
    flags: u32,
    idle: u32,
    name: [u8; 128],
}

/// What the kernel wants to know about a Classic keyboard, mouse or game controller.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Input {
    /// Describes its reports.
    pub descriptor: Vec<u8>,
    pub parser: u16,
    pub country: u8,
    pub subclass: u8,
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
}

/// Lets the kernel's `hidp` take over two connections. It makes an input device of them.
pub fn add_input(
    control: &OwnedFd,
    interrupt: &OwnedFd,
    input: &Input,
    name: &str,
) -> io::Result<()> {
    const HIDPCONNADD: c_ulong = 0x4004_48c8;
    let mut bytes = [0; 128];
    let end = name.floor_char_boundary(bytes.len() - 1);
    bytes[..end].copy_from_slice(&name.as_bytes()[..end]);
    let new = NewInput {
        control: control.as_raw_fd(),
        interrupt: interrupt.as_raw_fd(),
        parser: input.parser,
        descriptor_size: u16::try_from(input.descriptor.len()).map_err(io::Error::other)?,
        descriptor: input.descriptor.as_ptr(),
        country: input.country,
        subclass: input.subclass,
        vendor: input.vendor,
        product: input.product,
        version: input.version,
        flags: 0,
        idle: 0,
        name: bytes,
    };
    let fd = socket(libc::SOCK_RAW, BTPROTO_HIDP)?;
    // SAFETY: `new` is what the kernel expects here. It, the descriptor it points to and the two
    // sockets live through the call, which copies the first two and holds the sockets itself.
    check(unsafe { libc::ioctl(fd.as_raw_fd(), HIDPCONNADD as _, &raw const new) })?;
    Ok(())
}

/// `struct hidp_conndel_req`.
#[repr(C)]
struct OldInput {
    address: [u8; 6],
    flags: u32,
}

pub fn remove_input(address: [u8; 6]) -> io::Result<()> {
    const HIDPCONNDEL: c_ulong = 0x4004_48c9;
    let old = OldInput { address, flags: 0 };
    let fd = socket(libc::SOCK_RAW, BTPROTO_HIDP)?;
    // SAFETY: `old` is what the kernel expects here, and it lives through the call.
    check(unsafe { libc::ioctl(fd.as_raw_fd(), HIDPCONNDEL as _, &raw const old) })?;
    Ok(())
}

/// SIGINT and SIGTERM as something to wait for. Call it before there are other threads: they take
/// over that the signals are blocked.
pub fn end_signals() -> io::Result<OwnedFd> {
    // SAFETY: `set` is a plain value that lives through all the calls, and `signalfd` makes a new
    // descriptor that nobody else has.
    unsafe {
        let mut set: libc::sigset_t = mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGINT);
        libc::sigaddset(&mut set, libc::SIGTERM);
        check(libc::sigprocmask(
            libc::SIG_BLOCK,
            &set,
            std::ptr::null_mut(),
        ))?;
        let fd = check(libc::signalfd(-1, &set, libc::SFD_CLOEXEC))?;
        Ok(OwnedFd::from_raw_fd(fd))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kernel's sizes on 64-bit machines.
    #[test]
    fn structures_are_as_the_kernel_has_them() {
        assert_eq!(size_of::<ControlAddress>(), 6);
        assert_eq!(size_of::<ChannelAddress>(), 14);
        assert_eq!(size_of::<NewInput>(), 168);
        assert_eq!(mem::offset_of!(NewInput, descriptor), 16);
        assert_eq!(mem::offset_of!(NewInput, flags), 32);
        assert_eq!(mem::offset_of!(NewInput, name), 40);
        assert_eq!(size_of::<OldInput>(), 12);
    }
}
