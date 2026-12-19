use super::{totp, CredentialEntry, CredentialMeta, SecretProvider};
use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Deserialize)]
struct VaultFile {
    #[serde(default)]
    credentials: Vec<CredentialEntry>,
}

pub struct FileVaultProvider {
    pub file: PathBuf,
    pub age_key: Option<PathBuf>,
}

impl FileVaultProvider {
    fn load_entries(&self) -> Result<Vec<CredentialEntry>, String> {
        if !self.file.exists() {
            return Ok(Vec::new());
        }
        let is_age =
            self.age_key.is_some() || self.file.extension().and_then(|e| e.to_str()) == Some("age");
        let raw = if is_age {
            decrypt_age(&self.file, self.age_key.as_deref())?
        } else {
            std::fs::read_to_string(&self.file)
                .map_err(|_| "failed to read vault file".to_owned())?
        };
        let parsed: VaultFile =
            serde_json::from_str(&raw).map_err(|_| "invalid vault JSON format".to_owned())?;
        Ok(parsed.credentials)
    }
}

fn decrypt_age(file: &Path, key: Option<&Path>) -> Result<String, String> {
    let key = key.ok_or("age vault requires DOGHOT_VAULT_AGE_KEY")?;
    let out = Command::new("age")
        .arg("-d")
        .arg("-i")
        .arg(key)
        .arg(file)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| "failed to execute age decoder".to_owned())?;
    if !out.status.success() {
        return Err("age decryption failed".into());
    }
    String::from_utf8(out.stdout).map_err(|_| "decrypted vault is not valid UTF-8".to_owned())
}

impl SecretProvider for FileVaultProvider {
    fn list(&self) -> Result<Vec<CredentialMeta>, String> {
        Ok(self
            .load_entries()?
            .iter()
            .map(CredentialEntry::meta)
            .collect())
    }

    fn resolve(&self, id: &str, field: &str) -> Result<Option<(CredentialMeta, String)>, String> {
        let Some(entry) = self.load_entries()?.into_iter().find(|e| e.id == id) else {
            return Ok(None);
        };
        let meta = entry.meta();
        let value = match field {
            "username" => entry.username,
            "password" => entry.password,
            "totp" => entry
                .totp_secret
                .as_deref()
                .map(totp::generate_now)
                .transpose()?,
            _ => return Err("field must be username, password, or totp".into()),
        };
        let secret = value.ok_or_else(|| format!("credential '{id}' has no '{field}' field"))?;
        Ok(Some((meta, secret)))
    }
}

pub struct CommandVaultProvider {
    pub command: String,
}

impl CommandVaultProvider {
    fn run_cmd(&self, op: &str, id: Option<&str>, field: Option<&str>) -> Result<String, String> {
        let mut cmd = Command::new("sh");
        cmd.arg("-c")
            .arg(&self.command)
            .env("DOGHOT_VAULT_OP", op)
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        if let Some(id) = id {
            cmd.env("DOGHOT_CREDENTIAL_ID", id);
        }
        if let Some(field) = field {
            cmd.env("DOGHOT_CREDENTIAL_FIELD", field);
        }
        let out = cmd
            .output()
            .map_err(|_| "vault command execution failed".to_owned())?;
        if !out.status.success() {
            return Err("vault command returned non-zero status".into());
        }
        Ok(String::from_utf8(out.stdout)
            .map_err(|_| "vault command output is not valid UTF-8".to_owned())?
            .trim()
            .to_owned())
    }
}

impl SecretProvider for CommandVaultProvider {
    fn list(&self) -> Result<Vec<CredentialMeta>, String> {
        let raw = self.run_cmd("list", None, None)?;
        if raw.is_empty() {
            return Ok(Vec::new());
        }
        serde_json::from_str(&raw).map_err(|_| "vault command list returned invalid JSON".into())
    }

    fn resolve(&self, id: &str, field: &str) -> Result<Option<(CredentialMeta, String)>, String> {
        let meta = self.list()?.into_iter().find(|m| m.id == id);
        let Some(meta) = meta else {
            return Ok(None);
        };
        let raw = self.run_cmd("get", Some(id), Some(field))?;
        if raw.is_empty() {
            return Err(format!("credential '{id}' returned empty '{field}'"));
        }
        let secret =
            if field == "totp" && !(raw.len() == 6 && raw.bytes().all(|b| b.is_ascii_digit())) {
                totp::generate_now(&raw)?
            } else {
                raw
            };
        Ok(Some((meta, secret)))
    }
}
