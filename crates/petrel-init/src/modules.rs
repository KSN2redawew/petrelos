// SPDX-License-Identifier: GPL-3.0-or-later
//! Loads the image's kernel modules, in the order petrel-image worked out.

use std::ffi::CString;
use std::fs::{self, File};
use std::io;
use std::time::Instant;

use rustix::system::finit_module;

use crate::log::log;

const DIR: &str = "/petrel/modules";

/// The modules every start needs.
pub fn load_all() {
    if let Err(error) = load_list("load") {
        log!("modules: {error}");
    }
}

/// A `[group]` of the image's module list.
#[cfg(feature = "dev")]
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
    for file in list.lines() {
        let began = Instant::now();
        // Written first: if a driver hangs the phone, the log's last line names it.
        log!("module {file}");
        match load(file, &parameters(file, &options, &cmdline)) {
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
        result => Ok(result?),
    }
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
    use super::*;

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
