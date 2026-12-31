// SPDX-License-Identifier: GPL-3.0-or-later
//! A temporary folder that plays the phone's root file system. It goes away with the window.

use std::fs::{DirBuilder, remove_dir_all};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

pub struct Folder(PathBuf);

impl Folder {
    pub fn new() -> io::Result<Self> {
        let name = format!("petrel-window-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        // It has to be a new one, and nobody else may look into it.
        DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = remove_dir_all(&self.0);
    }
}
