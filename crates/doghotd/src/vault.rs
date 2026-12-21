//! Blind, origin-locked credential vault. Secret values never enter tool outputs.
use doghot_proto::VaultConfig;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

mod hermes;
mod providers;
#[cfg(test)]
#[path = "vault/tests.rs"]
mod tests;
pub mod totp;

pub use hermes::HermesVaultProvider;
pub use providers::{CommandVaultProvider, FileVaultProvider};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CredentialMeta {
    pub id: String,
    #[serde(default)]
    pub origins: Vec<String>,
    #[serde(default)]
    pub fields: Vec<String>,
    #[serde(default)]
    pub require_approval: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CredentialEntry {
    pub id: String,
    #[serde(default)]
    pub origins: Vec<String>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub totp_secret: Option<String>,
    #[serde(default)]
    pub require_approval: bool,
}

impl CredentialEntry {
    pub fn meta(&self) -> CredentialMeta {
        let mut fields = Vec::new();
        if self.username.is_some() {
            fields.push("username".into());
        }
        if self.password.is_some() {
            fields.push("password".into());
        }
        if self.totp_secret.is_some() {
            fields.push("totp".into());
        }
        CredentialMeta {
            id: self.id.clone(),
            origins: self.origins.clone(),
            fields,
            require_approval: self.require_approval,
        }
    }
}

pub trait SecretProvider: Send + Sync {
    fn list(&self) -> Result<Vec<CredentialMeta>, String>;
    fn resolve(&self, id: &str, field: &str) -> Result<Option<(CredentialMeta, String)>, String>;
}

pub struct Vault {
    providers: Vec<Box<dyn SecretProvider>>,
}

pub fn valid_fill_origins(origins: &[String]) -> bool {
    !origins.is_empty()
}

impl Vault {
    pub fn from_config(cfg: &VaultConfig) -> Self {
        let mut providers: Vec<Box<dyn SecretProvider>> = Vec::new();
        if let Some(file) = cfg.file.as_ref().filter(|s| !s.is_empty()) {
            providers.push(Box::new(FileVaultProvider {
                file: PathBuf::from(file),
                age_key: cfg
                    .age_key
                    .as_ref()
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from),
            }));
        }
        if let Some(cmd) = cfg.command.as_ref().filter(|s| !s.is_empty()) {
            providers.push(Box::new(CommandVaultProvider {
                command: cmd.clone(),
            }));
        }
        if let Some(dir) = cfg.hermes_dir.as_ref().filter(|s| !s.is_empty()) {
            providers.push(Box::new(HermesVaultProvider {
                dir: PathBuf::from(dir),
                allow: None,
            }));
        }
        Self { providers }
    }

    pub fn list(&self) -> Result<Vec<CredentialMeta>, String> {
        let mut out = Vec::new();
        for provider in &self.providers {
            out.extend(provider.list()?);
        }
        Ok(out)
    }

    pub fn resolve(&self, id: &str, field: &str) -> Result<(CredentialMeta, String), String> {
        for provider in &self.providers {
            if let Some(found) = provider.resolve(id, field)? {
                return Ok(found);
            }
        }
        Err(format!("credential '{id}' not found"))
    }
}

pub fn canonical_origin(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let (scheme_raw, rest) = trimmed.split_once("://")?;
    let scheme = scheme_raw.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or("");
    if host_port.is_empty() {
        return None;
    }
    let (host, port) = split_host_port(host_port)?;
    let host = host.to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let default_port =
        (scheme == "http" && port == Some("80")) || (scheme == "https" && port == Some("443"));
    match port {
        Some(p) if !default_port => Some(format!("{scheme}://{host}:{p}")),
        _ => Some(format!("{scheme}://{host}")),
    }
}

fn split_host_port(host_port: &str) -> Option<(&str, Option<&str>)> {
    if let Some(rest) = host_port.strip_prefix('[') {
        let end = rest.find(']')?;
        let host = &host_port[..=end + 1];
        let tail = &rest[end + 1..];
        if tail.is_empty() {
            Some((host, None))
        } else {
            let port = tail.strip_prefix(':')?;
            port.parse::<u16>().ok()?;
            Some((host, Some(port)))
        }
    } else if let Some((host, port)) = host_port.rsplit_once(':') {
        port.parse::<u16>().ok()?;
        Some((host, Some(port)))
    } else {
        Some((host_port, None))
    }
}

pub fn origin_allowed(current_url: &str, allowed_origins: &[String]) -> bool {
    let Some(actual) = canonical_origin(current_url) else {
        return false;
    };
    allowed_origins
        .iter()
        .filter_map(|o| canonical_origin(o))
        .any(|allowed| allowed == actual)
}
