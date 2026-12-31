// SPDX-License-Identifier: GPL-3.0-or-later
//! Loads the image's kernel modules, in the order petrel-image worked out.

use std::ffi::CString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use rustix::system::finit_module;

use crate::log::log;

const DIR: &str = "/petrel/modules";
/// Follows a file name in a list: the module's drivers must not get any device.
const IDLE: &str = " idle";
/// Starts a line that names a device, which must not get any driver.
const HOLD: &str = "hold ";
/// Starts a line that names a bus, whose devices must not get a driver by themselves.
const MANUAL: &str = "manual ";

/// The modules every start needs.
pub fn load_all() {
    if let Err(error) = load_list("load") {
        log!("modules: {error}");
    }
}

/// A `[group]` of the image's module list.
pub fn load_group(name: &str) -> io::Result<String> {
    if !name.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    load_list(&format!("load.{name}"))
}

fn load_list(list: &str) -> io::Result<String> {
    let list = fs::read_to_string(format!("{DIR}/{list}"))?;
    let options = fs::read_to_string(format!("{DIR}/options")).unwrap_or_default();
    let cmdline = fs::read_to_string("/proc/cmdline").unwrap_or_default();
    let start = Instant::now();
    let (mut loaded, mut failed) = (0, 0);
    // All of them before the first module: one that is missed could start a processor.
    for device in list.lines().filter_map(|line| line.strip_prefix(HOLD)) {
        hold(Path::new("/sys/bus/platform/devices"), device)
            .map_err(|error| io::Error::other(format!("{device} cannot be held: {error}")))?;
        log!("{device}: held");
    }
    for bus in list.lines().filter_map(|line| line.strip_prefix(MANUAL)) {
        manual(&Path::new("/sys/bus").join(bus))
            .map_err(|error| io::Error::other(format!("bus {bus}: {error}")))?;
        log!("bus {bus}: drivers only by hand");
    }
    let marked = |line: &&str| line.starts_with(HOLD) || line.starts_with(MANUAL);
    for line in list.lines().filter(|line| !marked(line)) {
        let (file, idle) = match line.strip_suffix(IDLE) {
            Some(file) => (file, true),
            None => (line, false),
        };
        let began = Instant::now();
        // Written first: if a driver hangs the phone, the log's last line names it.
        log!("module {line}");
        let parameters = parameters(file, &options, &cmdline);
        if idle {
            // What comes after it is useless without it, and unsafe if it did get a device.
            load_idle(file, &parameters)
                .map_err(|error| io::Error::other(format!("{file}, meant to be idle: {error}")))?;
            loaded += 1;
            continue;
        }
        match load(file, &parameters) {
            Ok(()) => loaded += 1,
            Err(error) => {
                failed += 1;
                log!("module {file} FAILED: {error}");
            }
        }
        if began.elapsed().as_millis() > 500 {
            log!("module {file} took {} ms", began.elapsed().as_millis());
        }
    }
    let time = start.elapsed().as_millis();
    let summary = format!("modules: {loaded} loaded, {failed} failed, {time} ms");
    log!("{summary}");
    Ok(summary)
}

fn load(file: &str, parameters: &str) -> io::Result<()> {
    let module = File::open(format!("{DIR}/{file}"))?;
    let parameters = CString::new(parameters)?;
    match finit_module(&module, &parameters, 0) {
        Err(rustix::io::Errno::EXIST) => Ok(()),
        result => {
            result?;
            // With op13_modload_tolerate, this kernel says yes even when it did not load a module.
            if Path::new("/sys/module").join(canonical(file)).exists() {
                Ok(())
            } else {
                Err(io::Error::other("refused, the kernel's log says why"))
            }
        }
    }
}

/// Stops a bus from matching drivers with devices, for good. It must not have done so already.
fn manual(bus: &Path) -> io::Result<()> {
    let switch = bus.join("drivers_autoprobe");
    File::options().write(true).open(&switch)?.write_all(b"0")?;
    if fs::read_to_string(&switch)?.trim() != "0" {
        return Err(io::Error::other("the kernel did not take it"));
    }
    for device in fs::read_dir(bus.join("devices"))? {
        let device = device?;
        if device.path().join("driver").exists() {
            let name = device.file_name();
            return Err(io::Error::other(format!("{} has a driver", name.display())));
        }
    }
    Ok(())
}

/// Keeps every driver away from a device, now and later: it only fits a driver of a name that none
/// has.
fn hold(devices: &Path, device: &str) -> io::Result<()> {
    const NOBODY: &str = "petrel-nobody";
    let device = devices.join(device);
    let choice = device.join("driver_override");
    // Not created if it is missing: then this is no device.
    let mut file = File::options().write(true).open(&choice)?;
    file.write_all(NOBODY.as_bytes())?;
    if fs::read_to_string(&choice)?.trim() != NOBODY {
        return Err(io::Error::other("the kernel did not take it"));
    }
    // Looked at last, so that no driver can come in between.
    if device.join("driver").exists() {
        return Err(io::Error::other("it has a driver already"));
    }
    Ok(())
}

/// Loads a module only for its functions. Its drivers register while the kernel does not match
/// drivers with devices. Devices that exist by then are not offered to them later either.
fn load_idle(file: &str, parameters: &str) -> io::Result<()> {
    let paused = Paused::new(Path::new("/sys/bus"))?;
    let result = load(file, parameters);
    paused.end()?;
    result?;
    let drivers = Path::new("/sys/module")
        .join(canonical(file))
        .join("drivers");
    match bound(&drivers)?.as_slice() {
        [] => Ok(()),
        devices => Err(io::Error::other(format!(
            "its drivers have devices: {}",
            devices.join(", ")
        ))),
    }
}

/// While this exists, new drivers and new devices on these buses are not matched.
struct Paused(Vec<PathBuf>);

impl Paused {
    fn new(buses: &Path) -> io::Result<Self> {
        let mut paused = Self(Vec::new());
        for bus in ["platform", "i2c"] {
            let switch = buses.join(bus).join("drivers_autoprobe");
            fs::write(&switch, "0")?;
            paused.0.push(switch);
        }
        Ok(paused)
    }

    fn end(mut self) -> io::Result<()> {
        self.resume()
    }

    fn resume(&mut self) -> io::Result<()> {
        // Every one is tried, even if another fails.
        let results: Vec<_> = self.0.drain(..).map(|s| fs::write(s, "1")).collect();
        results.into_iter().collect()
    }
}

impl Drop for Paused {
    fn drop(&mut self) {
        if let Err(error) = self.resume() {
            log!("modules: drivers stay without devices: {error}");
        }
    }
}

/// The devices that a module's drivers have. A driver's directory links to each of them.
fn bound(drivers: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(drivers) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut devices = Vec::new();
    for driver in entries {
        for entry in fs::read_dir(driver?.path())? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.file_type()?.is_symlink() && name != "module" {
                devices.push(name);
            }
        }
    }
    Ok(devices)
}

fn canonical(name: &str) -> String {
    name.trim_end_matches(".ko").replace('-', "_")
}

/// A module's parameters: its "options" line, then `module.parameter=value` words from the kernel
/// command line, which is how the bootloader names the panel.
fn parameters(file: &str, options: &str, cmdline: &str) -> String {
    let module = canonical(file);
    let mut found: Vec<&str> = Vec::new();
    for line in options.lines() {
        let mut words = line.split_whitespace();
        if words.next() == Some("options") && words.next().map(canonical).as_ref() == Some(&module)
        {
            found.extend(words);
        }
    }
    for word in cmdline.split_whitespace() {
        let name = word.split('=').next().unwrap_or("");
        if let Some((owner, _)) = name.split_once('.')
            && canonical(owner) == module
        {
            found.push(&word[owner.len() + 1..]);
        }
    }
    found.join(" ")
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn pauses_both_buses_and_always_resumes() {
        let buses = std::env::temp_dir().join(format!("petrel-buses-{}", std::process::id()));
        let switch = |bus: &str| buses.join(bus).join("drivers_autoprobe");
        let state = |bus| fs::read_to_string(switch(bus)).unwrap();
        fs::create_dir_all(buses.join("platform")).unwrap();
        fs::write(switch("platform"), "1").unwrap();
        // Without the second bus nothing may be loaded, and the first one works again.
        assert!(Paused::new(&buses).is_err());
        assert_eq!(state("platform"), "1");

        fs::create_dir_all(buses.join("i2c")).unwrap();
        fs::write(switch("i2c"), "1").unwrap();
        let paused = Paused::new(&buses).unwrap();
        assert_eq!((state("platform"), state("i2c")), ("0".into(), "0".into()));
        paused.end().unwrap();
        assert_eq!((state("platform"), state("i2c")), ("1".into(), "1".into()));
        fs::remove_dir_all(&buses).unwrap();
    }

    #[test]
    fn stops_a_bus_or_says_so() {
        let bus = std::env::temp_dir().join(format!("petrel-manual-{}", std::process::id()));
        let channel = bus.join("devices/channel");
        fs::create_dir_all(&channel).unwrap();
        assert!(manual(&bus).is_err());
        let switch = bus.join("drivers_autoprobe");
        fs::write(&switch, "1").unwrap();
        manual(&bus).unwrap();
        assert_eq!(fs::read_to_string(&switch).unwrap(), "0");
        fs::create_dir(channel.join("driver")).unwrap();
        assert!(manual(&bus).is_err());
        fs::remove_dir_all(&bus).unwrap();
    }

    #[test]
    fn holds_a_device_or_says_so() {
        let devices = std::env::temp_dir().join(format!("petrel-hold-{}", std::process::id()));
        let modem = devices.join("4080000.modem");
        fs::create_dir_all(&modem).unwrap();
        assert!(hold(&devices, "none").is_err());
        assert!(hold(&devices, "4080000.modem").is_err());
        fs::write(modem.join("driver_override"), "").unwrap();
        hold(&devices, "4080000.modem").unwrap();
        let choice = fs::read_to_string(modem.join("driver_override")).unwrap();
        assert_eq!(choice, "petrel-nobody");
        // Too late: a driver is there.
        fs::create_dir(modem.join("driver")).unwrap();
        assert!(hold(&devices, "4080000.modem").is_err());
        fs::remove_dir_all(&devices).unwrap();
    }

    #[test]
    fn finds_the_devices_of_a_module() {
        let module = std::env::temp_dir().join(format!("petrel-bound-{}", std::process::id()));
        let driver = module.join("real");
        let drivers = module.join("drivers");
        fs::create_dir_all(&driver).unwrap();
        fs::create_dir_all(&drivers).unwrap();
        assert!(bound(&module.join("none")).unwrap().is_empty());
        symlink(&driver, drivers.join("platform:charger")).unwrap();
        fs::write(driver.join("bind"), "").unwrap();
        symlink(&module, driver.join("module")).unwrap();
        assert!(bound(&drivers).unwrap().is_empty());
        symlink(&module, driver.join("soc:charger")).unwrap();
        assert_eq!(bound(&drivers).unwrap(), ["soc:charger"]);
        fs::remove_dir_all(&module).unwrap();
    }

    #[test]
    fn parameters_from_both_sources() {
        let options = "options other a=1\noptions msm-drm b=2 c=3\n";
        let cmdline = "ro msm_drm.dsi_display0=panel:x.y: msm_drm2.z=1 other.q=1 root=msm_drm.no=1";
        assert_eq!(
            parameters("msm_drm.ko", options, cmdline),
            "b=2 c=3 dsi_display0=panel:x.y:"
        );
        assert_eq!(parameters("clk.ko", options, cmdline), "");
    }
}
