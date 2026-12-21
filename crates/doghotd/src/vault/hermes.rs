use super::{totp, CredentialMeta, SecretProvider};
use aes::Aes128;
use base64::engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine as _;
use cbc::cipher::{block_padding::Pkcs7, BlockDecryptMut, KeyIvInit};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::Sha256;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

type Aes128CbcDec = cbc::Decryptor<Aes128>;

#[derive(Deserialize)]
struct HermesVault {
    #[allow(dead_code)]
    version: u32,
    #[serde(default)]
    items: Vec<HermesItem>,
}

#[derive(Deserialize)]
struct HermesItem {
    id: String,
    kind: String,
    label: String,
    origin: Option<String>,
    #[serde(default)]
    allowed_origins: Vec<String>,
    identifier: Option<String>,
    #[serde(default)]
    secret: HashMap<String, String>,
}

pub struct HermesVaultProvider {
    pub dir: PathBuf,
    /// Explicit allowlist; when `None`, read `DOGHOT_VAULT_HERMES_ITEMS`.
    pub allow: Option<Vec<String>>,
}

impl HermesVaultProvider {
    fn allowed_ids(&self) -> Option<Vec<String>> {
        if let Some(ids) = &self.allow {
            return Some(ids.clone());
        }
        Some(
            std::env::var("DOGHOT_VAULT_HERMES_ITEMS")
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
        )
    }
    fn load_items(&self) -> Result<Vec<HermesItem>, String> {
        let Some(key) = read_optional(&self.dir.join("vault.key"))? else {
            return Ok(Vec::new());
        };
        let Some(token) = read_optional(&self.dir.join("vault.json.enc"))? else {
            return Ok(Vec::new());
        };
        if token.trim().is_empty() {
            return Ok(Vec::new());
        }
        serde_json::from_slice::<HermesVault>(&decrypt_fernet(&key, &token)?)
            .map(|v| v.items)
            .map_err(|_| "invalid hermes vault JSON".to_owned())
    }
}

impl SecretProvider for HermesVaultProvider {
    fn list(&self) -> Result<Vec<CredentialMeta>, String> {
        let allow = self.allowed_ids();
        Ok(self
            .load_items()?
            .iter()
            .filter(|item| allow.as_ref().is_some_and(|ids| ids.contains(&item.id)))
            .map(to_meta)
            .collect())
    }

    fn resolve(&self, id: &str, field: &str) -> Result<Option<(CredentialMeta, String)>, String> {
        let items = self.load_items()?;
        let allow = self.allowed_ids();
        if allow
            .as_ref()
            .is_none_or(|ids| !ids.iter().any(|item| item == id))
        {
            return Ok(None);
        }
        let Some(item) = find_item(&items, id) else {
            return Ok(None);
        };
        let value = match item.kind.as_str() {
            "login" => match field {
                "username" | "email" | "phone" => item
                    .identifier
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
                "password" => non_empty(&item.secret, "password"),
                "totp" => non_empty(&item.secret, "otp_secret")
                    .as_deref()
                    .map(totp::generate_now)
                    .transpose()?,
                _ => return Err("field must be username, email, phone, password, or totp".into()),
            },
            "payment" | "address" => non_empty(&item.secret, field),
            _ => None,
        };
        let secret = value.ok_or_else(|| format!("credential '{id}' has no '{field}' field"))?;
        Ok(Some((to_meta(item), secret)))
    }
}

pub(super) fn decrypt_fernet(key_b64: &str, token_b64: &str) -> Result<Vec<u8>, String> {
    let k = key_b64.trim();
    let key = URL_SAFE
        .decode(k)
        .or_else(|_| URL_SAFE_NO_PAD.decode(k))
        .map_err(|_| "invalid fernet key encoding".to_owned())?;
    if key.len() != 32 {
        return Err("invalid fernet key length".into());
    }
    let (signing_key, enc_key) = key.split_at(16);
    let blob = URL_SAFE
        .decode(token_b64.trim())
        .map_err(|_| "invalid fernet token encoding".to_owned())?;
    if blob.len() < 73 || blob[0] != 0x80 {
        return Err("invalid fernet token format".into());
    }
    let mac_at = blob.len() - 32;
    let mut mac =
        Hmac::<Sha256>::new_from_slice(signing_key).map_err(|_| "invalid fernet key".to_owned())?;
    mac.update(&blob[..mac_at]);
    mac.verify_slice(&blob[mac_at..])
        .map_err(|_| "fernet signature verification failed".to_owned())?;
    Aes128CbcDec::new_from_slices(enc_key, &blob[9..25])
        .map_err(|_| "invalid fernet cipher parameters".to_owned())?
        .decrypt_padded_vec_mut::<Pkcs7>(&blob[25..mac_at])
        .map_err(|_| "fernet decryption failed".to_owned())
}

fn read_optional(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            Err("failed to read hermes vault file: PermissionDenied".to_owned())
        }
        Err(e) => Err(format!("failed to read hermes vault file: {}", e.kind())),
    }
}

fn non_empty(map: &HashMap<String, String>, key: &str) -> Option<String> {
    map.get(key).filter(|s| !s.is_empty()).cloned()
}

fn find_item<'a>(items: &'a [HermesItem], id: &str) -> Option<&'a HermesItem> {
    if let Some(item) = items.iter().find(|it| it.id == id) {
        return Some(item);
    }
    let mut matches = items.iter().filter(|it| it.label.eq_ignore_ascii_case(id));
    matches.next().filter(|_| matches.next().is_none())
}

fn to_meta(item: &HermesItem) -> CredentialMeta {
    let mut origins = Vec::new();
    for raw in item.origin.iter().chain(&item.allowed_origins) {
        if !raw.is_empty() && !origins.contains(raw) {
            origins.push(raw.clone());
        }
    }
    let fields = match item.kind.as_str() {
        "login" => [
            ("username", item.identifier.as_deref()),
            ("password", item.secret.get("password").map(String::as_str)),
            ("totp", item.secret.get("otp_secret").map(String::as_str)),
        ]
        .into_iter()
        .filter_map(|(k, v)| v.filter(|s| !s.is_empty()).map(|_| k.to_owned()))
        .collect(),
        "payment" | "address" => {
            let mut keys: Vec<_> = item
                .secret
                .iter()
                .filter(|(_, v)| !v.is_empty())
                .map(|(k, _)| k.clone())
                .collect();
            keys.sort();
            keys
        }
        _ => Vec::new(),
    };
    CredentialMeta {
        id: item.id.clone(),
        origins,
        fields,
        require_approval: item.kind == "payment",
    }
}

#[cfg(test)]
#[path = "hermes_tests.rs"]
mod tests;
