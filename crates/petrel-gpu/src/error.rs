// SPDX-License-Identifier: GPL-3.0-or-later

use std::borrow::Cow;
use std::{fmt, io};

use ash::vk;

pub type Result<T> = std::result::Result<T, Error>;

/// What failed, and at which step.
#[derive(Debug)]
pub struct Error {
    step: Cow<'static, str>,
    cause: Cause,
}

#[derive(Debug)]
pub enum Cause {
    Vulkan(vk::Result),
    System(io::Error),
    Other(String),
}

impl Error {
    pub fn new(step: impl Into<Cow<'static, str>>, cause: impl Into<Cause>) -> Self {
        Self {
            step: step.into(),
            cause: cause.into(),
        }
    }

    pub fn cause(&self) -> &Cause {
        &self.cause
    }
}

impl From<vk::Result> for Cause {
    fn from(result: vk::Result) -> Self {
        Self::Vulkan(result)
    }
}

impl From<io::Error> for Cause {
    fn from(error: io::Error) -> Self {
        Self::System(error)
    }
}

impl From<rustix::io::Errno> for Cause {
    fn from(error: rustix::io::Errno) -> Self {
        Self::System(error.into())
    }
}

impl From<String> for Cause {
    fn from(text: String) -> Self {
        Self::Other(text)
    }
}

impl From<&str> for Cause {
    fn from(text: &str) -> Self {
        Self::Other(text.to_owned())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}: ", self.step)?;
        match &self.cause {
            // The name as in the Vulkan headers, then ash's explanation.
            Cause::Vulkan(result) => write!(f, "{result:?} ({}): {result}", result.as_raw()),
            Cause::System(error) => write!(f, "{error}"),
            Cause::Other(text) => write!(f, "{text}"),
        }
    }
}

impl std::error::Error for Error {}

/// Names the step that a result belongs to.
pub trait Step<T> {
    fn step(self, step: &'static str) -> Result<T>;
}

impl<T, E: Into<Cause>> Step<T> for std::result::Result<T, E> {
    fn step(self, step: &'static str) -> Result<T> {
        self.map_err(|cause| Error::new(step, cause))
    }
}
