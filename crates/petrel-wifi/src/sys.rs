// SPDX-License-Identifier: GPL-3.0-or-later
//! The sockets that neither std nor rustix has. All `unsafe` of this crate is here.

use std::io;
use std::mem;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::time::Duration;

pub const ETH_EAPOL: u16 = 0x888e;
pub const ETH_IP: u16 = 0x0800;

fn check(result: libc::c_int) -> io::Result<libc::c_int> {
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(result)
}

fn length(length: usize) -> libc::socklen_t {
    libc::socklen_t::try_from(length).expect("addresses and options are short")
}

fn socket(domain: i32, kind: i32, protocol: i32) -> io::Result<OwnedFd> {
    // SAFETY: takes numbers only.
    let fd = check(unsafe { libc::socket(domain, kind | libc::SOCK_CLOEXEC, protocol) })?;
    // SAFETY: the kernel has just made this descriptor, and nobody else has it.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// The kernel's structures for addresses, which are plain numbers.
trait Address: Copy {}
impl Address for libc::sockaddr_nl {}
impl Address for libc::sockaddr_ll {}

fn zeroed<A: Address>() -> A {
    // SAFETY: only for the two types above, for which zeros are a value.
    unsafe { mem::zeroed() }
}

fn bind<A: Address>(fd: &OwnedFd, address: &A) -> io::Result<()> {
    let size = length(size_of::<A>());
    // SAFETY: the pointer and the size are those of one structure, which lives through the call.
    check(unsafe { libc::bind(fd.as_raw_fd(), (&raw const *address).cast(), size) })?;
    Ok(())
}

pub fn set_option(fd: impl AsFd, level: i32, name: i32, value: &[u8]) -> io::Result<()> {
    let fd = fd.as_fd().as_raw_fd();
    let size = length(value.len());
    // SAFETY: the kernel copies `size` bytes, and `value` has as many. The one option with a pointer
    // inside is set in `only_dhcp`, where the pointer is valid.
    check(unsafe { libc::setsockopt(fd, level, name, value.as_ptr().cast(), size) })?;
    Ok(())
}

pub fn netlink(protocol: i32) -> io::Result<OwnedFd> {
    let fd = socket(libc::AF_NETLINK, libc::SOCK_RAW, protocol)?;
    let mut address: libc::sockaddr_nl = zeroed();
    address.nl_family = libc::AF_NETLINK as u16;
    bind(&fd, &address)?;
    let room = (1i32 << 20).to_ne_bytes();
    // As much as is allowed; less only means that events can get lost earlier, which is noticed.
    let _ = set_option(&fd, libc::SOL_SOCKET, libc::SO_RCVBUF, &room);
    Ok(fd)
}

pub fn join_group(fd: &OwnedFd, group: u32) -> io::Result<()> {
    let name = libc::NETLINK_ADD_MEMBERSHIP;
    set_option(fd, libc::SOL_NETLINK, name, &group.to_ne_bytes())
}

/// How long `receive` may wait.
pub fn set_patience(fd: &OwnedFd, time: Duration) -> io::Result<()> {
    let mut value = Vec::new();
    // struct timeval: two longs, on all 64-bit machines.
    value.extend((time.as_secs() as i64).to_ne_bytes());
    value.extend(i64::from(time.subsec_micros()).to_ne_bytes());
    set_option(fd, libc::SOL_SOCKET, libc::SO_RCVTIMEO, &value)
}

/// Packets of one protocol on one interface, without their Ethernet header.
pub fn packets(protocol: u16, interface: u32) -> io::Result<OwnedFd> {
    // Made without a protocol, it gets nothing until it is bound to the interface.
    let fd = socket(libc::AF_PACKET, libc::SOCK_DGRAM | libc::SOCK_NONBLOCK, 0)?;
    if protocol == ETH_IP {
        only_dhcp(&fd)?;
    }
    bind(&fd, &link_address(protocol, interface, [0; 6]))?;
    Ok(fd)
}

fn link_address(protocol: u16, interface: u32, to: [u8; 6]) -> libc::sockaddr_ll {
    let mut address: libc::sockaddr_ll = zeroed();
    address.sll_family = libc::AF_PACKET as u16;
    address.sll_protocol = protocol.to_be();
    address.sll_ifindex = interface.cast_signed();
    address.sll_halen = 6;
    address.sll_addr[..6].copy_from_slice(&to);
    address
}

/// A filter in the kernel, so that other traffic does not wake us.
fn only_dhcp(fd: &OwnedFd) -> io::Result<()> {
    let step = |code: u32, jt, jf, k| libc::sock_filter {
        code: code as u16,
        jt,
        jf,
        k,
    };
    use libc::{BPF_ABS, BPF_B, BPF_H, BPF_IND, BPF_JEQ, BPF_JMP, BPF_K, BPF_LD, BPF_LDX, BPF_MSH};
    let mut steps = [
        step(BPF_LD | BPF_B | BPF_ABS, 0, 0, 9), // the protocol
        step(BPF_JMP | BPF_JEQ | BPF_K, 0, 4, libc::IPPROTO_UDP as u32),
        step(BPF_LDX | BPF_B | BPF_MSH, 0, 0, 0), // the length of the IP header
        step(BPF_LD | BPF_H | BPF_IND, 0, 0, 2),  // the port it goes to
        step(BPF_JMP | BPF_JEQ | BPF_K, 0, 1, 68),
        step(libc::BPF_RET | BPF_K, 0, 0, 0xffff),
        step(libc::BPF_RET | BPF_K, 0, 0, 0),
    ];
    let program = libc::sock_fprog {
        len: steps.len() as u16,
        filter: steps.as_mut_ptr(),
    };
    let size = length(size_of_val(&program));
    let name = libc::SO_ATTACH_FILTER;
    // SAFETY: `program` and the steps it points to live through the call, which copies them.
    check(unsafe {
        let program = (&raw const program).cast();
        libc::setsockopt(fd.as_raw_fd(), libc::SOL_SOCKET, name, program, size)
    })?;
    Ok(())
}

pub fn send(fd: &OwnedFd, data: &[u8]) -> io::Result<()> {
    // SAFETY: the pointer and the length are those of `data`.
    let sent = unsafe { libc::send(fd.as_raw_fd(), data.as_ptr().cast(), data.len(), 0) };
    whole(sent, data)
}

fn whole(sent: isize, data: &[u8]) -> io::Result<()> {
    match usize::try_from(sent) {
        Err(_) => Err(io::Error::last_os_error()),
        Ok(sent) if sent < data.len() => Err(io::ErrorKind::WriteZero.into()),
        Ok(_) => Ok(()),
    }
}

pub fn send_packet(
    fd: &OwnedFd,
    protocol: u16,
    interface: u32,
    to: [u8; 6],
    data: &[u8],
) -> io::Result<()> {
    let address = link_address(protocol, interface, to);
    let size = length(size_of_val(&address));
    // SAFETY: both pointers and lengths are those of values that live through the call.
    let sent = unsafe {
        let address = (&raw const address).cast();
        let raw = fd.as_raw_fd();
        libc::sendto(raw, data.as_ptr().cast(), data.len(), 0, address, size)
    };
    whole(sent, data)
}

fn receive_from<A: Address>(fd: &OwnedFd, buffer: &mut [u8], flags: i32) -> io::Result<(usize, A)> {
    let mut address: A = zeroed();
    let mut size = length(size_of::<A>());
    // SAFETY: the kernel writes at most `buffer.len()` bytes into `buffer` and `size` bytes into
    // `address`. Every bit pattern is a value of both.
    let got = unsafe {
        let address = (&raw mut address).cast();
        let (start, room) = (buffer.as_mut_ptr().cast(), buffer.len());
        let flags = flags | libc::MSG_TRUNC;
        libc::recvfrom(fd.as_raw_fd(), start, room, flags, address, &mut size)
    };
    let got = usize::try_from(got).map_err(|_| io::Error::last_os_error())?;
    // With MSG_TRUNC this is the real length, even if the buffer was too small.
    if got > buffer.len() {
        return Err(io::Error::other("message too long"));
    }
    Ok((got, address))
}

/// A netlink message from the kernel; those of other programs are left out.
pub fn receive<'a>(fd: &OwnedFd, buffer: &'a mut [u8], wait: bool) -> io::Result<&'a [u8]> {
    let flags = if wait { 0 } else { libc::MSG_DONTWAIT };
    loop {
        let (got, from) = receive_from::<libc::sockaddr_nl>(fd, buffer, flags)?;
        if from.nl_pid == 0 {
            return Ok(&buffer[..got]);
        }
    }
}

/// A packet and who sent it.
pub fn receive_packet<'a>(fd: &OwnedFd, buffer: &'a mut [u8]) -> io::Result<(&'a [u8], [u8; 6])> {
    let (got, from) = receive_from::<libc::sockaddr_ll>(fd, buffer, libc::MSG_DONTWAIT)?;
    let [a, b, c, d, e, f, ..] = from.sll_addr;
    Ok((&buffer[..got], [a, b, c, d, e, f]))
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
