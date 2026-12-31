// SPDX-License-Identifier: GPL-3.0-or-later
//! The phone's files. They are in memory, like everything PetrelOS runs from: `/home` is a folder of
//! the root file system. Nothing here opens a block device or mounts anything.

use std::os::fd::{AsFd, BorrowedFd};
use std::path::PathBuf;
use std::sync::Arc;

use petrel_shell::Shell;
use rustix::event::{EventfdFlags, eventfd};
use rustix::io::{read, write};

pub struct Files {
    files: petrel_files::Files,
    /// Readable when a thread has something to tell.
    news: Arc<rustix::fd::OwnedFd>,
}

impl Files {
    /// `root` is what the shell sees as "/".
    pub fn new(root: PathBuf) -> rustix::io::Result<Self> {
        let news = eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)?;
        let news = Arc::new(news);
        let bell = Arc::clone(&news);
        let files = petrel_files::Files::start(root, move || {
            // It fails only if it rings already.
            let _ = write(&*bell, &1_u64.to_ne_bytes());
        });
        Ok(Self { files, news })
    }

    /// Hands over what is new on both sides. True if the picture changes with it.
    pub fn exchange(&self, shell: &mut Shell) -> bool {
        let _ = read(&*self.news, &mut [0_u8; 8]);
        self.files.exchange(shell)
    }
}

impl AsFd for Files {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.news.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use petrel_render::{Scene, Text};
    use rustix::event::{PollFd, PollFlags, Timespec, poll};

    use super::*;

    /// Whether the main loop would wake up within so many seconds.
    fn wakes(files: &Files, seconds: i64) -> bool {
        let wait = Timespec {
            tv_sec: seconds,
            tv_nsec: 0,
        };
        let mut sources = [PollFd::new(files, PollFlags::IN)];
        poll(&mut sources, Some(&wait)).unwrap() > 0
    }

    #[test]
    fn an_answer_wakes_the_loop_once() {
        let name = format!("petrel-ui-files-{}", std::process::id());
        let root = std::env::temp_dir().join(name);
        std::fs::create_dir(&root).unwrap();
        let files = Files::new(root.clone()).unwrap();
        let mut shell = Shell::new();
        files.exchange(&mut shell);
        assert!(!wakes(&files, 0));
        shell.pose("files");
        let (mut scene, mut text) = (Scene::default(), Text::new());
        shell.frame(1.0 / 120.0, &mut scene, &mut text, (1440, 3168));
        files.exchange(&mut shell);
        let woke = wakes(&files, 10);
        let news = files.exchange(&mut shell);
        let again = wakes(&files, 0);
        std::fs::remove_dir_all(&root).unwrap();
        assert!(woke && news && !again, "{woke} {news} {again}");
    }
}
