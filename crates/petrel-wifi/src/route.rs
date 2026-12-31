// SPDX-License-Identifier: GPL-3.0-or-later
//! Interfaces, addresses and routes, through rtnetlink. And the list of name servers.

use std::fs;
use std::io;
use std::net::Ipv4Addr;
use std::time::Duration;

use crate::dhcp::Lease;
use crate::netlink::{Attributes, CREATE, DUMP, Message, Netlink, REPLACE, Reply};

const ROUTE: i32 = 0;
const NEW_LINK: u16 = 16;
const GET_LINK: u16 = 18;
const NEW_ADDRESS: u16 = 20;
const DELETE_ADDRESS: u16 = 21;
const GET_ADDRESS: u16 = 22;
const NEW_ROUTE: u16 = 24;
const INET: u8 = 2;
const UP: u32 = 1;

pub struct Routes(Netlink);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interface {
    pub index: u32,
    pub address: [u8; 6],
    pub up: bool,
}

/// Becomes readable when an interface appears, changes or vanishes.
pub fn link_events() -> io::Result<Netlink> {
    let events = Netlink::open(ROUTE)?;
    events.join_group(1)?;
    Ok(events)
}

impl Routes {
    pub fn open() -> io::Result<Self> {
        Ok(Self(Netlink::open(ROUTE)?))
    }

    pub fn interface(&mut self, name: &str) -> Option<Interface> {
        let name = [name.as_bytes(), &[0]].concat();
        let message = Message::new(GET_LINK, 0).raw(&[0; 16]).attribute(3, &name);
        read_link(self.0.request(message).ok()?.first()?)
    }

    pub fn set_up(&mut self, interface: u32, up: bool) -> io::Result<()> {
        let mut link = [0; 16];
        link[4..8].copy_from_slice(&interface.to_ne_bytes());
        link[8..12].copy_from_slice(&u32::from(up).to_ne_bytes());
        link[12..16].copy_from_slice(&UP.to_ne_bytes()); // which flags change
        self.0.request(Message::new(NEW_LINK, 0).raw(&link))?;
        Ok(())
    }

    /// The interface has to be off for this.
    pub fn set_hardware_address(&mut self, interface: u32, address: [u8; 6]) -> io::Result<()> {
        let mut link = [0; 16];
        link[4..8].copy_from_slice(&interface.to_ne_bytes());
        let message = Message::new(NEW_LINK, 0).raw(&link).attribute(1, &address);
        self.0.request(message)?;
        Ok(())
    }

    /// The IPv4 addresses and the lengths of their prefixes.
    pub fn addresses(&mut self, interface: u32) -> io::Result<Vec<(Ipv4Addr, u8)>> {
        let message = Message::new(GET_ADDRESS, DUMP).raw(&[INET, 0, 0, 0, 0, 0, 0, 0]);
        let answers = self.0.request(message)?;
        Ok(answers
            .iter()
            .filter_map(|reply| read_address(reply, interface))
            .collect())
    }

    /// The routes that depend on the addresses go with them.
    pub fn remove_addresses(&mut self, interface: u32) -> io::Result<()> {
        for (address, prefix) in self.addresses(interface)? {
            let message = Message::new(DELETE_ADDRESS, 0).raw(&address_header(interface, prefix));
            self.0.request(message.attribute(2, &address.octets()))?;
        }
        Ok(())
    }

    /// Also makes an address last longer that is already set.
    pub fn apply(&mut self, interface: u32, lease: &Lease, now: Duration) -> io::Result<()> {
        // If this program dies, the kernel removes the address in time.
        let left = match lease.end {
            Some(end) => u32::try_from(end.saturating_sub(now).as_secs()).unwrap_or(u32::MAX),
            None => u32::MAX,
        };
        let times: Vec<_> = [left, left, 0, 0]
            .iter()
            .flat_map(|time| time.to_ne_bytes())
            .collect();
        let address = lease.address.octets();
        let hosts = u32::MAX.checked_shr(lease.prefix.into()).unwrap_or(0);
        let mut message = Message::new(NEW_ADDRESS, CREATE | REPLACE)
            .raw(&address_header(interface, lease.prefix))
            .attribute(1, &address)
            .attribute(2, &address)
            .attribute(6, &times);
        if lease.prefix < 31 {
            message = message.attribute(4, &(lease.address.to_bits() | hosts).to_be_bytes());
        }
        self.0.request(message)?;
        if let Some(router) = lease.router {
            // Main table, from DHCP, everywhere, unicast.
            let mut route = [INET, 0, 0, 0, 254, 16, 0, 1, 0, 0, 0, 0];
            let near = lease.address.to_bits() ^ router.to_bits();
            if near & !hosts != 0 {
                route[8..].copy_from_slice(&4u32.to_ne_bytes()); // reachable all the same
            }
            let message = Message::new(NEW_ROUTE, CREATE | REPLACE)
                .raw(&route)
                .attribute(5, &router.octets())
                .number(4, interface)
                .number(6, 600); // behind a cable
            self.0.request(message)?;
        }
        Ok(())
    }
}

fn address_header(interface: u32, prefix: u8) -> [u8; 8] {
    let [a, b, c, d] = interface.to_ne_bytes();
    [INET, prefix, 0, 0, a, b, c, d]
}

fn read_link(reply: &Reply) -> Option<Interface> {
    let number = |at| {
        Some(u32::from_ne_bytes(
            reply.body.get(at..at + 4)?.try_into().ok()?,
        ))
    };
    Some(Interface {
        index: number(4)?,
        up: number(8)? & UP != 0,
        address: Attributes(reply.body.get(16..)?).array(1)?,
    })
}

fn read_address(reply: &Reply, interface: u32) -> Option<(Ipv4Addr, u8)> {
    let header = reply.body.first_chunk::<8>()?;
    if header[0] != INET || header[4..] != interface.to_ne_bytes() {
        return None;
    }
    let all = Attributes(&reply.body[8..]);
    let address = all.array::<4>(2).or_else(|| all.array(1))?;
    Some((address.into(), header[1]))
}

const ETC: &str = "/etc"; // PetrelOS does not have it from the start
const RESOLV: &str = "/etc/resolv.conf";
const OURS: &str = "# written by petrel-wifi\n";

/// `/etc/resolv.conf`, and what was in it before.
#[derive(Default)]
pub struct Resolver {
    before: Option<Vec<u8>>,
}

impl Resolver {
    pub fn apply(&mut self, servers: &[Ipv4Addr]) -> io::Result<()> {
        if self.before.is_none() {
            let mut before = fs::read(RESOLV).unwrap_or_default();
            if before.starts_with(OURS.as_bytes()) {
                before.clear(); // left by a program that died
            }
            self.before = Some(before);
        }
        let lines = servers
            .iter()
            .map(|server| format!("nameserver {server}\n"));
        fs::create_dir_all(ETC)?;
        fs::write(RESOLV, OURS.to_owned() + &lines.collect::<String>())
    }

    pub fn undo(&mut self) -> io::Result<()> {
        match self.before.take() {
            Some(before) => fs::write(RESOLV, before),
            None => Ok(()),
        }
    }
}
