// SPDX-License-Identifier: GPL-3.0-or-later
//! Low Energy devices ("HID over GATT"). Their reports are attributes, which this passes on to the
//! kernel and back.

use std::io;
use std::os::fd::OwnedFd;
use std::time::Duration;

use rustix::event::{PollFd, PollFlags};

use super::Job;
use super::attributes::Attributes;
use super::channel::{Channel, is_stop, wait};
use super::uhid::{Device, Request, Use};
use crate::sys::{Input, Place};

const INPUT_SERVICE: u16 = 0x1812;
const IDENTITY_SERVICE: u16 = 0x180a;

const IDENTITY: u16 = 0x2a50;
const ABOUT: u16 = 0x2a4a;
const DESCRIPTOR: u16 = 0x2a4b;
const REPORT: u16 = 0x2a4d;

/// Switches on that a value is sent when it changes.
const SENDING: u16 = 0x2902;
const REFERENCE: u16 = 0x2908;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Report {
    handle: u16,
    /// 0 if the device has only one of a kind.
    number: u8,
    kind: Use,
    /// It can be written without an answer.
    quick: bool,
}

/// One service for input. Some devices have several, for example a keyboard with a touchpad.
struct Service {
    device: Device,
    reports: Vec<Report>,
}

impl Service {
    /// Reports have their number in front, for all of a device or for none.
    fn numbered(&self) -> bool {
        self.reports.iter().any(|report| report.number != 0)
    }

    fn find(&self, number: u8, kind: Use) -> Option<Report> {
        let mut reports = self.reports.iter();
        let fits = |report: &&Report| report.number == number && report.kind == kind;
        reports.find(fits).copied()
    }

    fn arrived(&mut self, handle: u16, value: &[u8]) -> io::Result<()> {
        let mut reports = self.reports.iter();
        let fits = |report: &&Report| report.handle == handle && report.kind == Use::Input;
        let Some(report) = reports.find(fits) else {
            return Ok(());
        };
        if self.numbered() {
            let number = report.number;
            self.device.input(&[&[number], value].concat())
        } else {
            self.device.input(value)
        }
    }

    /// Writes a report as the kernel gives it to the device.
    fn write(&self, link: &mut Attributes, report: &[u8], kind: Use) -> io::Result<()> {
        let missing = || io::Error::other("the device has no such report");
        let (number, value) = if self.numbered() {
            let (number, value) = report.split_first().ok_or_else(missing)?;
            (*number, value)
        } else {
            (0, report)
        };
        let report = self.find(number, kind).ok_or_else(missing)?;
        if report.quick {
            link.write_quickly(report.handle, value)
        } else {
            link.write(report.handle, value)
        }
    }

    fn read(&self, link: &mut Attributes, number: u8, kind: Use) -> Option<Vec<u8>> {
        let value = link.read(self.find(number, kind)?.handle).ok()?;
        Some(if self.numbered() {
            [&[number][..], &value].concat()
        } else {
            value
        })
    }

    /// Does what the kernel wants. That the device does not want to is no reason to stop.
    fn serve(&mut self, link: &mut Attributes) -> io::Result<()> {
        while let Some(request) = self.device.request()? {
            match request {
                Request::Output(report) => {
                    let _ = self.write(link, &report, Use::Output);
                }
                Request::Set { id, kind, report } => {
                    let done = self.write(link, &report, kind).is_ok();
                    self.device.set(id, done)?;
                }
                Request::Get { id, number, kind } => {
                    let report = self.read(link, number, kind);
                    self.device.got(id, report.as_deref())?;
                }
            }
        }
        Ok(())
    }
}

/// Who made the device: a kind of number, the maker, the product and its version.
fn identity(link: &mut Attributes) -> io::Result<Option<[u16; 3]>> {
    for place in link.services(IDENTITY_SERVICE)? {
        for value in link.characteristics(place)? {
            if value.kind == Some(IDENTITY)
                && let [_, a, b, c, d, e, f] = link.read(value.handle)?[..]
            {
                return Ok(Some([[a, b], [c, d], [e, f]].map(u16::from_le_bytes)));
            }
        }
    }
    Ok(None)
}

fn service(
    link: &mut Attributes,
    place: (u16, u16),
    name: &str,
    who: [u16; 3],
) -> io::Result<Service> {
    let mut input = Input {
        vendor: who[0],
        product: who[1],
        version: who[2],
        ..Input::default()
    };
    let mut reports = Vec::new();
    let mut sending = Vec::new();
    for value in link.characteristics(place)? {
        match value.kind {
            Some(DESCRIPTOR) => input.descriptor = link.read(value.handle)?,
            Some(ABOUT) => input.country = *link.read(value.handle)?.get(2).unwrap_or(&0),
            Some(REPORT) => {
                let descriptions = link.descriptions(&value)?;
                let find = |kind| {
                    let mut descriptions = descriptions.iter();
                    descriptions
                        .find(|found| found.1 == kind)
                        .map(|found| found.0)
                };
                let reference = match find(REFERENCE) {
                    Some(handle) => link.read(handle)?,
                    None => Vec::new(),
                };
                let (number, kind) = match reference[..] {
                    [number, 1] => (number, Use::Input),
                    [number, 2] => (number, Use::Output),
                    [number, 3] => (number, Use::Feature),
                    _ => continue,
                };
                if kind == Use::Input {
                    sending.extend(find(SENDING));
                }
                reports.push(Report {
                    handle: value.handle,
                    number,
                    kind,
                    quick: value.properties & 0x04 != 0,
                });
            }
            _ => {}
        }
    }
    // The input device first, so that no report is lost.
    let device = Device::new(name, &input)?;
    for handle in sending {
        link.write(handle, &[1, 0])?;
    }
    Ok(Service { device, reports })
}

pub fn run(job: &Job, stop: &OwnedFd, up: impl Fn(Option<Input>)) -> io::Result<()> {
    // A device that sleeps answers only when it is used.
    let patience = Duration::from_secs(30);
    let channel = Channel::open(job.own, job.device, Place::Attributes, true, stop, patience)?;
    let mut link = Attributes::new(channel)?;
    let who = identity(&mut link)?.unwrap_or_default();
    let mut services = Vec::new();
    for place in link.services(INPUT_SERVICE)? {
        services.push(service(&mut link, place, &job.name, who)?);
    }
    if services.is_empty() {
        return Err(io::Error::other("the device has no input"));
    }
    up(None);
    loop {
        for sent in link.sent()? {
            for service in &mut services {
                service.arrived(sent.handle, &sent.value)?;
            }
        }
        for service in &mut services {
            service.serve(&mut link)?;
        }
        if link.has_sent() {
            continue;
        }
        let mut fds = vec![PollFd::new(link.socket(), PollFlags::IN)];
        fds.extend(
            services
                .iter()
                .map(|service| PollFd::new(&service.device, PollFlags::IN)),
        );
        match wait(&fds, stop, None) {
            Ok(_) => {}
            Err(error) if is_stop(&error) => return Ok(()),
            Err(error) => return Err(error),
        }
    }
}
