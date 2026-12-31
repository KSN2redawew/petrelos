// SPDX-License-Identifier: GPL-3.0-or-later
//! What an app has saved, as bytes that a host can keep between two runs.

use super::{Store, Stored};
use crate::Result;

const MARK: &[u8] = b"petrel store 1\n";
const BROKEN: &str = "the saved data is broken";

fn put(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend((bytes.len() as u32).to_le_bytes());
    out.extend(bytes);
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let (part, rest) = self.0.split_at_checked(count).ok_or(BROKEN)?;
        self.0 = rest;
        Ok(part)
    }

    fn count(&mut self) -> Result<usize> {
        let bytes = self.take(4)?.try_into().map_err(|_| BROKEN)?;
        Ok(u32::from_le_bytes(bytes) as usize)
    }

    fn bytes(&mut self) -> Result<&'a [u8]> {
        let count = self.count()?;
        self.take(count)
    }

    fn text(&mut self) -> Result<String> {
        let bytes = self.bytes()?.to_vec();
        String::from_utf8(bytes).map_err(|_| BROKEN.into())
    }
}

impl Store {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = MARK.to_vec();
        out.extend((self.prefs.len() as u32).to_le_bytes());
        for ((group, key), value) in &self.prefs {
            put(&mut out, group.as_bytes());
            put(&mut out, key.as_bytes());
            match value {
                Stored::Num(number) => {
                    out.push(0);
                    out.extend(number.to_le_bytes());
                }
                Stored::Text(text) => {
                    out.push(1);
                    put(&mut out, text.as_bytes());
                }
            }
        }
        out.extend((self.files.len() as u32).to_le_bytes());
        for (name, bytes) in &self.files {
            put(&mut out, name.as_bytes());
            put(&mut out, bytes);
        }
        out
    }

    /// Reads what `to_bytes` wrote. Anything else is an error.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut reader = Reader(bytes.strip_prefix(MARK).ok_or(BROKEN)?);
        let mut store = Self::default();
        for _ in 0..reader.count()? {
            let key = (reader.text()?, reader.text()?);
            let value = match reader.take(1)? {
                [0] => {
                    let bytes = reader.take(8)?.try_into().map_err(|_| BROKEN)?;
                    Stored::Num(i64::from_le_bytes(bytes))
                }
                [1] => Stored::Text(reader.text()?),
                _ => return Err(BROKEN.into()),
            };
            store.prefs.insert(key, value);
        }
        for _ in 0..reader.count()? {
            let name = reader.text()?;
            store.files.insert(name, reader.bytes()?.to_vec());
        }
        if reader.0.is_empty() {
            Ok(store)
        } else {
            Err(BROKEN.into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_store_survives_and_broken_bytes_are_refused() {
        let mut store = Store::default();
        let key = |key: &str| ("group".to_owned(), key.to_owned());
        store.prefs.insert(key("number"), Stored::Num(-7));
        store.prefs.insert(key("text"), Stored::Text("ä".into()));
        store.files.insert("file".into(), vec![0, 255]);
        let bytes = store.to_bytes();
        let again = Store::from_bytes(&bytes).unwrap();
        assert_eq!(again.to_bytes(), bytes);
        assert_eq!(again.files["file"], [0, 255]);
        for end in 0..bytes.len() {
            assert!(Store::from_bytes(&bytes[..end]).is_err(), "{end}");
        }
        for at in 0..bytes.len() {
            let mut broken = bytes.clone();
            broken[at] ^= 0x80;
            let _ = Store::from_bytes(&broken); // no panic, and no large allocation
        }
    }
}
