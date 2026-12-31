// SPDX-License-Identifier: GPL-3.0-or-later
//! What went wrong, in plain words.

use std::ffi::OsStr;
use std::io;

use petrel_shell::{FileAnswer, View, bytes, label};
use rustix::io::Errno;

pub type Result<T> = std::result::Result<T, Trouble>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Somebody stopped it.
    Stopped,
    Kernel(Errno),
    /// It is not in the home folder, or a link on the way leads out of it.
    Outside,
    /// Reading files there can do something.
    Names,
    NotAFile,
    IntoItself,
    AlreadyThere,
    TooDeep,
    BadName(&'static str),
    NoSpace {
        needs: u64,
        free: u64,
    },
    Other(String),
    /// With something in a folder, whose name is in the text already.
    Inside(String),
}

impl From<Errno> for Trouble {
    fn from(error: Errno) -> Self {
        match error {
            // What `openat2` says about "..", links and other file systems on the way.
            Errno::XDEV | Errno::LOOP => Self::Outside,
            error => Self::Kernel(error),
        }
    }
}

impl From<io::Error> for Trouble {
    fn from(error: io::Error) -> Self {
        match Errno::from_io_error(&error) {
            Some(error) => error.into(),
            None => Self::Other(error.to_string()),
        }
    }
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Stopped => "It was stopped",
            Self::Kernel(error) => match *error {
                Errno::NOSPC | Errno::DQUOT | Errno::NOMEM => "There is no space left",
                Errno::NOENT => "It is not there any more",
                Errno::EXIST | Errno::NOTEMPTY => "Something with this name is already there",
                Errno::ACCESS | Errno::PERM => "PetrelOS is not allowed to do this",
                Errno::ROFS => "It can only be read",
                Errno::NAMETOOLONG => "The name is too long",
                Errno::NOTDIR => "This is not a folder",
                Errno::ISDIR => "This is a folder",
                Errno::MFILE | Errno::NFILE => "Too many files are open",
                Errno::FBIG => "The file is too large",
                Errno::BUSY => "Something is using it",
                error => return write!(f, "It did not work: {}", io::Error::from(error)),
            },
            Self::Outside => "Only what is in Files can be changed",
            Self::Names => {
                "Files here belong to the system itself. Reading some of them has effects, so PetrelOS leaves them closed"
            }
            Self::NotAFile => "This is not a file with contents",
            Self::IntoItself => "A folder can't go into itself",
            Self::AlreadyThere => "It is already in this folder",
            Self::TooDeep => "There are too many folders inside each other",
            Self::BadName(why) => why,
            Self::NoSpace { needs, free } => {
                let (needs, free) = (bytes(*needs), bytes(*free));
                return write!(f, "There is not enough space. It needs {needs}, and {free} are free");
            }
            Self::Inside(text) => text,
            Self::Other(why) => return write!(f, "It did not work: {why}"),
        })
    }
}

/// Puts a full stop to everything that is said.
pub fn finish(answer: FileAnswer) -> FileAnswer {
    let stop = |text: String| text + ".";
    match answer {
        FileAnswer::Listing(result) => FileAnswer::Listing(result.map_err(stop)),
        FileAnswer::Opened(result) => FileAnswer::Opened(match result {
            Ok(mut opened) => {
                if let View::Closed(why) = &mut opened.view {
                    why.push('.');
                }
                Ok(opened)
            }
            Err(why) => Err(stop(why)),
        }),
        FileAnswer::Details(result) => FileAnswer::Details(result.map_err(stop)),
        FileAnswer::Done(result) => FileAnswer::Done(result.map_err(stop)),
        FileAnswer::Over(result) => {
            FileAnswer::Over(result.map(|said| said.map(stop)).map_err(stop))
        }
    }
}

/// The same, with the name of what it is about.
pub fn about(name: &OsStr, trouble: &Trouble) -> String {
    let mut name = label(name);
    if name.chars().count() > 40 {
        name = name.chars().take(39).collect::<String>() + "…";
    }
    format!("“{name}”: {trouble}")
}
