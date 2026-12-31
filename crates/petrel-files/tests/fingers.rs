// SPDX-License-Identifier: GPL-3.0-or-later
//! The whole way: fingers on the shell, and what becomes of real files.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::Duration;

use petrel_files::Files;
use petrel_render::{Scene, Text};
use petrel_shell::{HEIGHT, Phase, Shell, WIDTH};

struct Phone {
    root: PathBuf,
    shell: Shell,
    files: Files,
    scene: Scene,
    text: Text,
    now: f64,
}

impl Phone {
    fn new(name: &str, pose: &str) -> Self {
        let name = format!("petrel-fingers-{}-{name}", std::process::id());
        let root = std::env::temp_dir().join(name);
        fs::create_dir(&root).unwrap();
        let mut shell = Shell::new();
        shell.set_time(0.0, Some(1_798_744_500));
        let mut phone = Self {
            files: Files::start(root.clone(), || {}),
            root,
            shell,
            scene: Scene::default(),
            text: Text::new(),
            now: 0.0,
        };
        phone.files.exchange(&mut phone.shell);
        assert!(phone.shell.pose(pose));
        phone
    }

    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.now += 1.0 / 120.0;
            self.shell.set_time(self.now, Some(1_798_744_500));
            self.files.exchange(&mut self.shell);
            self.shell
                .frame(1.0 / 120.0, &mut self.scene, &mut self.text, (1440, 3168));
        }
    }

    /// Goes on until something is so, for a few seconds at most.
    fn until(&mut self, what: &str, so: impl Fn(&PathBuf) -> bool) {
        for _ in 0..500 {
            self.frames(4);
            if so(&self.root) {
                self.settle();
                return;
            }
            sleep(Duration::from_millis(10));
        }
        panic!("never: {what}");
    }

    /// Lets the other threads answer, and everything come to rest.
    fn settle(&mut self) {
        for _ in 0..20 {
            self.frames(12);
            sleep(Duration::from_millis(5));
        }
    }

    fn press(&mut self, (x, y): (f32, f32), frames: usize) {
        self.shell.touch(0, Phase::Down, x, y, self.now);
        self.frames(frames);
        self.shell.touch(0, Phase::Up, x, y, self.now);
        self.settle();
    }

    fn tap(&mut self, at: (f32, f32)) {
        self.press(at, 3);
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn a_folder_is_made_and_a_link_deleted_but_not_what_it_leads_to() {
    let mut phone = Phone::new("folder", "files");
    phone.until("a home", |root| root.join("home/Pictures").is_dir());
    phone.tap((WIDTH - 62.0, HEIGHT - 86.0));
    // "e", on the keyboard, and "Create".
    phone.tap((WIDTH * 0.25, HEIGHT - 251.0));
    phone.tap((290.0, 345.0));
    phone.until("a new folder", |root| root.join("home/E").is_dir());

    // A link that leads out of the home folder is the only thing in Pictures.
    fs::create_dir(phone.root.join("etc")).unwrap();
    fs::write(phone.root.join("etc/keep.txt"), "keep").unwrap();
    symlink("../../etc", phone.root.join("home/Pictures/out")).unwrap();
    phone.tap((200.0, 284.0 + 64.0 * 3.0));
    phone.press((200.0, 208.0), 70);
    phone.tap((270.0, HEIGHT - 82.0));
    assert!(phone.root.join("home/Pictures/out").is_symlink());
    phone.tap((290.0, 456.0));
    phone.until("no link", |root| {
        !root.join("home/Pictures/out").is_symlink()
    });
    let kept = fs::read_to_string(phone.root.join("etc/keep.txt")).unwrap();
    assert_eq!(kept, "keep");
}

#[test]
fn notes_and_drawings_become_files() {
    let mut phone = Phone::new("note", "writing");
    phone.settle();
    phone.tap((WIDTH - 42.0, 109.0));
    let notes = |root: &PathBuf| {
        let files = fs::read_dir(root.join("home/Documents")).ok()?;
        files.flatten().next().map(|file| file.path())
    };
    phone.until("a text", |root| notes(root).is_some());
    let path = notes(&phone.root).unwrap();
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .starts_with("Petrels glide")
    );
    assert_eq!(path.extension().unwrap(), "txt");

    let mut phone = Phone::new("drawing", "draw");
    phone.settle();
    phone.tap((WIDTH - 146.0, HEIGHT - 74.0));
    phone.until("a picture", |root| {
        root.join("home/Pictures/Drawing.png").is_file()
    });
    let picture = fs::read(phone.root.join("home/Pictures/Drawing.png")).unwrap();
    assert!(picture.starts_with(b"\x89PNG"));
}
