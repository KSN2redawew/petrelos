// SPDX-License-Identifier: GPL-3.0-or-later
//! The calculations of IEEE 802.11i. The primitives come from RustCrypto.

use aes::Aes128;
use aes::cipher::{Block, BlockCipherDecrypt, KeyInit};
use cmac::Cmac;
use hmac::{Hmac, Mac};
use sha1::Sha1;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::elements::Akm;

pub type Secret<const N: usize> = Zeroizing<[u8; N]>;

/// The key that a password stands for. `None` if it cannot be a password for WPA2: those have 8 to
/// 63 bytes, or are the key itself as 64 hexadecimal digits.
pub fn pairwise_master_key(password: &str, ssid: &[u8]) -> Option<Secret<32>> {
    let mut key = Zeroizing::new([0; 32]);
    match password.len() {
        8..=63 => {
            pbkdf2::pbkdf2_hmac::<Sha1>(password.as_bytes(), ssid, 4096, &mut key[..]);
        }
        64 => {
            for (byte, digits) in key.iter_mut().zip(password.as_bytes().chunks_exact(2)) {
                let digit = |at: usize| char::from(digits[at]).to_digit(16);
                *byte = u8::try_from(digit(0)? << 4 | digit(1)?).ok()?;
            }
        }
        _ => return None,
    }
    Some(key)
}

/// PRF of 802.11 (HMAC-SHA1), and its replacement for the newer AKMs (HMAC-SHA256).
pub fn derive(akm: Akm, key: &[u8], label: &str, data: &[u8], out: &mut [u8]) {
    match akm {
        Akm::Psk => {
            for (count, part) in (0u8..).zip(out.chunks_mut(20)) {
                let mut mac = hmac::<Hmac<Sha1>>(key);
                mac.update(label.as_bytes());
                mac.update(&[0]);
                mac.update(data);
                mac.update(&[count]);
                let block = Zeroizing::new(<[u8; 20]>::from(mac.finalize().into_bytes()));
                part.copy_from_slice(&block[..part.len()]);
            }
        }
        Akm::PskSha256 => {
            let bits = u16::try_from(out.len() * 8).unwrap_or(u16::MAX);
            for (count, part) in (1u16..).zip(out.chunks_mut(32)) {
                let mut mac = hmac::<Hmac<Sha256>>(key);
                mac.update(&count.to_le_bytes());
                mac.update(label.as_bytes());
                mac.update(data);
                mac.update(&bits.to_le_bytes());
                let block = Zeroizing::new(<[u8; 32]>::from(mac.finalize().into_bytes()));
                part.copy_from_slice(&block[..part.len()]);
            }
        }
    }
}

fn hmac<M: KeyInit>(key: &[u8]) -> M {
    M::new_from_slice(key).expect("HMAC takes keys of every length")
}

/// The MIC of an EAPOL-Key frame.
pub fn mic(akm: Akm, key: &[u8; 16], frame: &[u8]) -> [u8; 16] {
    let mut mic = [0; 16];
    match akm {
        Akm::Psk => {
            let mut mac = hmac::<Hmac<Sha1>>(key);
            mac.update(frame);
            mic.copy_from_slice(&mac.finalize().into_bytes()[..16]);
        }
        Akm::PskSha256 => {
            let mut mac = Cmac::<Aes128>::new(&(*key).into());
            mac.update(frame);
            mic.copy_from_slice(&mac.finalize().into_bytes());
        }
    }
    mic
}

/// Checks it in constant time. `frame` has zeros where the MIC was.
pub fn mic_is_right(akm: Akm, key: &[u8; 16], frame: &[u8], mic: &[u8; 16]) -> bool {
    match akm {
        Akm::Psk => {
            let mut mac = hmac::<Hmac<Sha1>>(key);
            mac.update(frame);
            mac.verify_truncated_left(mic).is_ok()
        }
        Akm::PskSha256 => {
            let mut mac = Cmac::<Aes128>::new(&(*key).into());
            mac.update(frame);
            mac.verify_slice(mic).is_ok()
        }
    }
}

const WRAP_START: [u8; 8] = [0xa6; 8];

/// AES key unwrap, RFC 3394. `None` if the data is not intact.
pub fn unwrap(key: &[u8; 16], wrapped: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    if wrapped.len() < 24 || !wrapped.len().is_multiple_of(8) {
        return None;
    }
    let cipher = Aes128::new(&(*key).into());
    let mut register: [u8; 8] = wrapped[..8].try_into().ok()?;
    let mut data = Zeroizing::new(wrapped[8..].to_vec());
    let count = data.len() / 8;
    for step in (1..=6 * count).rev() {
        let at = (step - 1) % count * 8;
        let mut block = Block::<Aes128>::default();
        let mixed = u64::from_be_bytes(register) ^ step as u64;
        block[..8].copy_from_slice(&mixed.to_be_bytes());
        block[8..].copy_from_slice(&data[at..at + 8]);
        cipher.decrypt_block(&mut block);
        register.copy_from_slice(&block[..8]);
        data[at..at + 8].copy_from_slice(&block[8..]);
    }
    (register == WRAP_START).then_some(data)
}

/// The access point's side, for tests.
#[cfg(test)]
pub fn wrap(key: &[u8; 16], plain: &[u8]) -> Vec<u8> {
    use aes::cipher::BlockCipherEncrypt;
    let cipher = Aes128::new(&(*key).into());
    let mut register = WRAP_START;
    let mut data = plain.to_vec();
    let count = data.len() / 8;
    for step in 1..=6 * count {
        let at = (step - 1) % count * 8;
        let mut block = Block::<Aes128>::default();
        block[..8].copy_from_slice(&register);
        block[8..].copy_from_slice(&data[at..at + 8]);
        cipher.encrypt_block(&mut block);
        let high = u64::from_be_bytes(block[..8].try_into().unwrap());
        register = (high ^ step as u64).to_be_bytes();
        data[at..at + 8].copy_from_slice(&block[8..]);
    }
    [&register[..], &data].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(hex: &str) -> Vec<u8> {
        let digits: Vec<_> = hex.chars().filter_map(|digit| digit.to_digit(16)).collect();
        let pairs = digits.chunks_exact(2);
        pairs.map(|pair| (pair[0] << 4 | pair[1]) as u8).collect()
    }

    // IEEE 802.11i-2004, H.4.3
    #[test]
    fn passwords_become_the_published_keys() {
        for (password, ssid, key) in [
            (
                "password",
                "IEEE",
                "f42c6fc52df0ebef9ebb4b90b38a5f902e83fe1b135a70e23aed762e9710a12e",
            ),
            (
                "ThisIsAPassword",
                "ThisIsASSID",
                "0dc0d6eb90555ed6419756b9a15ec3e3209b63df707dd508d14581f8982721af",
            ),
            (
                "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "ZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ",
                "becb93866bb8c3832cb777c2f559807c8c59afcb6eae734885001300a981cc62",
            ),
        ] {
            let found = pairwise_master_key(password, ssid.as_bytes()).unwrap();
            assert_eq!(found[..], bytes(key));
            assert_eq!(pairwise_master_key(key, b"any").unwrap(), found);
        }
    }

    #[test]
    fn impossible_passwords() {
        for password in ["", "1234567", &"x".repeat(64), &"1".repeat(65)] {
            assert!(pairwise_master_key(password, b"IEEE").is_none());
        }
    }

    // IEEE 802.11i-2004, H.3
    #[test]
    fn prf_vectors() {
        let cases = [
            (
                vec![0x0b; 20],
                "prefix",
                b"Hi There".to_vec(),
                "bcd4c650b30b9684951829e0d75f9d54b862175ed9f00606e17d8da35402ffee
                 75df78c3d31e0f889f012120c0862beb67753e7439ae242edb8373698356cf5a",
            ),
            (
                b"Jefe".to_vec(),
                "prefix",
                b"what do ya want for nothing?".to_vec(),
                "51f4de5b33f249adf81aeb713a3c20f4fe631446fabdfa58244759ae58ef9009
                 a99abf4eac2ca5fa87e692c440eb40023e7babb206d61de7b92f41529092b8fc",
            ),
            (
                vec![0xaa; 20],
                "prefix",
                vec![0xdd; 50],
                "e1ac546ec4cb636f9976487be5c86be17a0252ca5d8d8df12cfb0473525249ce
                 9dd8d177ead710bc9b590547239107aef7b4abd43d87f0a68f1cbd9e2b6f7607",
            ),
        ];
        for (key, label, data, expected) in cases {
            let mut out = [0; 64];
            derive(Akm::Psk, &key, label, &data, &mut out);
            assert_eq!(out[..], bytes(expected));
            let mut short = [0; 48];
            derive(Akm::Psk, &key, label, &data, &mut short);
            assert_eq!(short[..], out[..48]);
        }
    }

    // RFC 3394, 4.1
    #[test]
    fn key_wrap_vector() {
        let key: [u8; 16] = bytes("000102030405060708090a0b0c0d0e0f")
            .try_into()
            .unwrap();
        let plain = bytes("00112233445566778899aabbccddeeff");
        let wrapped = bytes("1fa68b0a8112b447aef34bd8fb5a7b829d3e862371d2cfe5");
        assert_eq!(wrap(&key, &plain), wrapped);
        assert_eq!(unwrap(&key, &wrapped).unwrap()[..], plain);
        for at in 0..wrapped.len() {
            let mut broken = wrapped.clone();
            broken[at] ^= 1;
            assert!(unwrap(&key, &broken).is_none());
        }
        for length in 0..24 {
            assert!(unwrap(&key, &wrapped[..length]).is_none());
        }
    }

    // RFC 4493: the MIC of the newer AKMs is AES-CMAC.
    #[test]
    fn cmac_vector() {
        let key = bytes("2b7e151628aed2a6abf7158809cf4f3c")
            .try_into()
            .unwrap();
        let data = bytes("6bc1bee22e409f96e93d7e117393172a");
        let expected = bytes("070a16b46b4d4144f79bdd9dd04a287c")
            .try_into()
            .unwrap();
        assert_eq!(mic(Akm::PskSha256, &key, &data), expected);
        assert!(mic_is_right(Akm::PskSha256, &key, &data, &expected));
        assert!(!mic_is_right(Akm::PskSha256, &key, &data, &[0; 16]));
    }
}
