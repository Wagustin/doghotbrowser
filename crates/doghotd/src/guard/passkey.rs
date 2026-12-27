//! The owner's security keys (WebAuthn, ES256) for the remote viewer, one per
//! device. Deleting the file forgets them all.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ring::signature::{UnparsedPublicKey, ECDSA_P256_SHA256_ASN1};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{io::Write, os::unix::fs::OpenOptionsExt, path::PathBuf};

const FILE: &str = "passkey.json";
const MOST: usize = 10;
/// What comes before the point in the DER form of a P-256 public key.
const SPKI: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a,
    0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];
const PRESENT: u8 = 0x01;
const VERIFIED: u8 = 0x04;
const HAS_CREDENTIAL: u8 = 0x40;

#[derive(Serialize, Deserialize, Clone)]
struct Credential {
    rp_id: String,
    id: String,
    point: String,
    /// Seconds since 1970.
    added: u64,
}

/// What the browser hands back, every field in base64url.
#[derive(Deserialize)]
pub struct Reply {
    pub id: String,
    #[serde(rename = "clientData")]
    pub client_data: String,
    #[serde(rename = "authData")]
    pub auth_data: String,
    /// Only when signing in.
    #[serde(default)]
    pub signature: String,
    /// Only when the key is new: `getPublicKey()`.
    #[serde(default, rename = "publicKey")]
    pub public_key: String,
}

#[derive(Debug, PartialEq)]
pub enum Registered {
    None,
    Keys(Vec<String>),
    /// The file is there and cannot be read: nobody gets in from outside.
    Broken,
}

pub struct Store {
    path: PathBuf,
    rp_id: String,
    origin: String,
}

impl Store {
    /// `None` where a key cannot work: an address by number, or a temporary
    /// tunnel, whose name changes and would leave the key behind.
    pub fn new(state_dir: &std::path::Path, origin: &str) -> Option<Self> {
        let host = origin.split_once("://")?.1;
        let name = host.split(':').next().unwrap_or_default();
        if name.is_empty()
            || name.starts_with('[')
            || name.parse::<std::net::IpAddr>().is_ok()
            || name.ends_with(".trycloudflare.com")
        {
            return None;
        }
        Some(Self {
            path: state_dir.join(FILE),
            rp_id: name.to_owned(),
            origin: origin.to_owned(),
        })
    }

    pub fn rp_id(&self) -> &str {
        &self.rp_id
    }

    /// Read every time, so deleting the file takes effect at once.
    fn all(&self) -> Result<Vec<Credential>, ()> {
        let text = match std::fs::read(&self.path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(_) => return Err(()),
        };
        serde_json::from_slice(&text).map_err(|_| ())
    }

    /// A key made for another address cannot be used here.
    fn here(&self) -> Result<Vec<Credential>, ()> {
        let mut all = self.all()?;
        all.retain(|c| c.rp_id == self.rp_id);
        Ok(all)
    }

    pub fn registered(&self) -> Registered {
        match self.here() {
            Ok(keys) if keys.is_empty() => Registered::None,
            Ok(keys) => Registered::Keys(keys.into_iter().map(|c| c.id).collect()),
            Err(()) => Registered::Broken,
        }
    }

    /// When the newest key was added, so a stranger's one can be noticed.
    pub fn newest(&self) -> Option<u64> {
        self.here().ok()?.iter().map(|c| c.added).max()
    }

    /// Checks what both ceremonies share and returns the authenticator data.
    fn checked(&self, reply: &Reply, kind: &str, challenge: &str) -> Option<(Vec<u8>, Vec<u8>)> {
        let client = decode(&reply.client_data)?;
        let said: serde_json::Value = serde_json::from_slice(&client).ok()?;
        let text = |name: &str| said.get(name).and_then(|v| v.as_str());
        if text("type") != Some(kind)
            || text("origin") != Some(&self.origin)
            || decode(text("challenge")?)? != challenge.as_bytes()
            || said.get("crossOrigin").is_some_and(|v| v != false)
        {
            return None;
        }
        let data = decode(&reply.auth_data)?;
        let flags = *data.get(32)?;
        if data.len() < 37
            || data[..32] != Sha256::digest(self.rp_id.as_bytes())[..]
            || flags & (PRESENT | VERIFIED) != PRESENT | VERIFIED
        {
            return None;
        }
        Some((client, data))
    }

    /// Keeps a new key. The caller has already proved who is asking.
    pub fn register(&self, reply: &Reply, challenge: &str) -> Result<(), String> {
        const REFUSED: &str = "the key was not accepted";
        let (_, data) = self
            .checked(reply, "webauthn.create", challenge)
            .ok_or(REFUSED)?;
        // After 37 bytes: 16 of model, two of length, then the credential id.
        let id = decode(&reply.id).ok_or(REFUSED)?;
        let named = data
            .get(53..55)
            .map(|n| usize::from(u16::from_be_bytes([n[0], n[1]])))
            .and_then(|n| data.get(55..55 + n));
        if data[32] & HAS_CREDENTIAL == 0 || id.is_empty() || named != Some(id.as_slice()) {
            return Err(REFUSED.into());
        }
        let der = decode(&reply.public_key).ok_or(REFUSED)?;
        let point = der.strip_prefix(&SPKI[..]).ok_or(REFUSED)?;
        // Uncompressed: a marker and two coordinates.
        if point.len() != 65 || point[0] != 4 {
            return Err(REFUSED.into());
        }
        // A file that cannot be read is not written over.
        let mut all = self.all().map_err(|()| "the saved keys cannot be read")?;
        if all
            .iter()
            .any(|c| c.rp_id == self.rp_id && c.id == reply.id)
        {
            return Err("this key is already saved".into());
        }
        if all.len() >= MOST {
            return Err("too many keys: delete passkey.json and start over".into());
        }
        all.push(Credential {
            rp_id: self.rp_id.clone(),
            id: reply.id.clone(),
            point: URL_SAFE_NO_PAD.encode(point),
            added: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs()),
        });
        self.write(&all)
            .map_err(|e| format!("the key could not be saved: {e}"))
    }

    fn write(&self, keys: &[Credential]) -> std::io::Result<()> {
        let next = self.path.with_extension("new");
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&next)?;
        file.write_all(&serde_json::to_vec(keys)?)?;
        file.sync_all()?;
        std::fs::rename(next, &self.path)
    }

    /// Whether this is the owner signing this very challenge. The signature
    /// counter is not looked at: synced keys leave it at zero.
    pub fn verify(&self, reply: &Reply, challenge: &str) -> bool {
        let check = || -> Option<()> {
            let known = self.here().ok()?.into_iter().find(|c| c.id == reply.id)?;
            let (client, mut signed) = self.checked(reply, "webauthn.get", challenge)?;
            signed.extend_from_slice(&Sha256::digest(&client));
            UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, decode(&known.point)?)
                .verify(&signed, &decode(&reply.signature)?)
                .ok()
        };
        check().is_some()
    }
}

fn decode(text: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text.trim_end_matches('=')).ok()
}

#[cfg(test)]
#[path = "passkey_tests.rs"]
pub(crate) mod tests;
