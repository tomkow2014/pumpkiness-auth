//! RFC 6238 with SHA-1, six digits, and 30-second steps.
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305,
    aead::{Aead, Payload},
};
use data_encoding::BASE32_NOPAD;
use hmac::{Hmac, Mac};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

pub type Secret = Zeroizing<[u8; 20]>;
type Key = Zeroizing<[u8; 32]>;
pub const ERROR: &str = "2FA unavailable. Please contact staff.";

pub fn random<const N: usize>() -> Result<[u8; N], &'static str> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| ERROR)?;
    Ok(bytes)
}

pub fn key(path: &Path, create: bool) -> io::Result<Key> {
    if let Ok(value) = std::env::var("PUMPKINESSAUTH_MASTER_KEY") {
        let value = Zeroizing::new(value);
        let mut bytes = Zeroizing::new([0; 32]);
        if value.len() != 52
            || BASE32_NOPAD
                .decode_mut(value.as_bytes(), bytes.as_mut())
                .is_err()
        {
            return Err(io::Error::other("Invalid PUMPKINESSAUTH_MASTER_KEY"));
        }
        return Ok(bytes);
    }
    if create && !path.try_exists()? {
        let bytes = Zeroizing::new(random::<32>().map_err(io::Error::other)?);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(path)?.write_all(bytes.as_ref())?;
    }
    let bytes = Zeroizing::new(fs::read(path)?);
    Ok(Zeroizing::new(
        bytes
            .as_slice()
            .try_into()
            .map_err(|_| io::Error::other("Invalid master.key"))?,
    ))
}

pub fn setup(secret: &Secret, issuer: &str, name: &str) -> (String, String) {
    let key = BASE32_NOPAD.encode(secret.as_ref());
    let issuer = utf8_percent_encode(issuer, NON_ALPHANUMERIC);
    let name = utf8_percent_encode(name, NON_ALPHANUMERIC);
    let uri = format!(
        "otpauth://totp/{issuer}:{name}?secret={key}&issuer={issuer}&algorithm=SHA1&digits=6&period=30"
    );
    (key, uri)
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Factor {
    nonce: [u8; 24],
    sealed: Vec<u8>,
    last_step: u64,
    pub last_verified: String,
    pub recovery: Vec<[u8; 32]>,
    pub issued: usize,
}

impl Factor {
    pub fn new(
        key: &Key,
        name: &str,
        secret: &Secret,
        step: u64,
        stamp: String,
    ) -> Result<Self, &'static str> {
        let nonce = random()?;
        let sealed = XChaCha20Poly1305::new((&**key).into())
            .encrypt(
                (&nonce).into(),
                Payload {
                    msg: secret.as_ref(),
                    aad: name.as_bytes(),
                },
            )
            .map_err(|_| ERROR)?;
        Ok(Self {
            nonce,
            sealed,
            last_step: step,
            last_verified: stamp,
            recovery: vec![],
            issued: 0,
        })
    }
    pub fn open(&self, key: &Key, name: &str) -> Result<Secret, &'static str> {
        let plain = Zeroizing::new(
            XChaCha20Poly1305::new((&**key).into())
                .decrypt(
                    (&self.nonce).into(),
                    Payload {
                        msg: &self.sealed,
                        aad: name.as_bytes(),
                    },
                )
                .map_err(|_| ERROR)?,
        );
        Ok(Zeroizing::new(
            plain.as_slice().try_into().map_err(|_| ERROR)?,
        ))
    }
    pub fn check(&mut self, key: &Key, name: &str, code: &str) -> Result<bool, &'static str> {
        let secret = self.open(key, name)?;
        if let Some(step) = verify(&secret, code, self.last_step)? {
            self.last_step = step;
            return Ok(true);
        }
        Ok(false)
    }
    pub fn generate(&mut self, count: usize) -> Result<Vec<String>, &'static str> {
        self.issued = count;
        self.recovery.clear();
        (0..count)
            .map(|_| {
                let code = BASE32_NOPAD.encode(&random::<15>()?);
                self.recovery.push(Sha256::digest(code.as_bytes()).into());
                Ok(code
                    .as_bytes()
                    .chunks(6)
                    .map(|c| std::str::from_utf8(c).unwrap())
                    .collect::<Vec<_>>()
                    .join("-"))
            })
            .collect()
    }
    pub fn recover(&mut self, code: &str) -> bool {
        let digest: [u8; 32] =
            Sha256::digest(code.replace('-', "").to_ascii_uppercase().as_bytes()).into();
        if let Some(i) = self
            .recovery
            .iter()
            .position(|hash| bool::from(hash.ct_eq(&digest)))
        {
            self.recovery.swap_remove(i);
            return true;
        }
        false
    }
}

pub(crate) fn totp(secret: &[u8], step: u64) -> String {
    let mut mac = <Hmac<sha1::Sha1> as Mac>::new_from_slice(secret).expect("HMAC accepts 20 bytes");
    mac.update(&step.to_be_bytes());
    let bytes = mac.finalize().into_bytes();
    let offset = (bytes[19] & 15) as usize;
    let value = u32::from_be_bytes(bytes[offset..offset + 4].try_into().unwrap()) & 0x7fff_ffff;
    format!("{:06}", value % 1_000_000)
}

pub fn verify(secret: &Secret, code: &str, last: u64) -> Result<Option<u64>, &'static str> {
    let step = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| ERROR)?
        .as_secs()
        / 30;
    Ok([step, step.saturating_sub(1), step + 1]
        .into_iter()
        .find(|s| {
            *s > last && bool::from(totp(secret.as_ref(), *s).as_bytes().ct_eq(code.as_bytes()))
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rfc6238_and_sealed_credentials() {
        let secret = Zeroizing::new(*b"12345678901234567890");
        assert_eq!(totp(secret.as_ref(), 1), "287082");
        assert_eq!(totp(secret.as_ref(), 1111111109 / 30), "081804");
        let key = Zeroizing::new([42; 32]);
        let mut f = Factor::new(&key, "Alex", &secret, 1, String::new()).unwrap();
        assert!(f.open(&key, "Steve").is_err());
        assert!(f.open(&Zeroizing::new([0; 32]), "Alex").is_err());
        assert_eq!(f.open(&key, "Alex").unwrap(), secret);
        let codes = f.generate(8).unwrap();
        assert!(f.recover(&codes[0]));
        assert!(!f.recover(&codes[0]));
        f.generate(8).unwrap();
        assert!(!f.recover(&codes[1]));
    }
}
