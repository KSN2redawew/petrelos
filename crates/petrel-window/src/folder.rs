// SPDX-License-Identifier: GPL-3.0-or-later
//! A temporary folder that plays the phone's root file system. It goes away with the window.

use std::fs::{DirBuilder, copy, create_dir_all, read_dir, remove_dir_all};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use petrel_android::Android;

pub struct Folder(PathBuf);

impl Folder {
    pub fn new() -> io::Result<Self> {
        let name = format!("petrel-window-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        // It has to be a new one, and nobody else may look into it.
        DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }

    /// Copies the .apk files from the folder that `PETREL_APPS` names, if any.
    pub fn bring_apps(&self) -> io::Result<()> {
        let Some(from) = std::env::var_os("PETREL_APPS") else {
            return Ok(());
        };
        let to = self.0.join("home/Downloads");
        create_dir_all(&to)?;
        for entry in read_dir(from)? {
            let path = entry?.path();
            if let (Some(name), Some("apk")) =
                (path.file_name(), path.extension().and_then(|e| e.to_str()))
            {
                copy(&path, to.join(name))?;
            }
        }
        Ok(())
    }

    /// Runs Android apps that lie in it.
    pub fn android(&self, wake: impl Fn() + Send + Sync + 'static) -> io::Result<Android> {
        let empty = self.0.join("nothing");
        create_dir_all(&empty)?;
        let program = std::env::current_exe()?;
        Ok(Android::new(self.0.clone(), empty, program, wake))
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
