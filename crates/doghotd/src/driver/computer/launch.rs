//! What Chromium needs to be read over AT-SPI: its own session bus and flags.
use crate::supervisor::{chromium_args, ChromiumConfig};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Error, ErrorKind, Result},
    path::Path,
    process::{Child, Command, Stdio},
};

/// A private session bus. It starts the accessibility services on demand.
pub(crate) struct SessionBus {
    child: Child,
    pub address: String,
}

impl SessionBus {
    pub fn start() -> Result<Self> {
        let mut child = Command::new("dbus-daemon")
            .args([
                "--session",
                "--nofork",
                "--print-address=1",
                "--address=unix:tmpdir=/tmp",
            ])
            // With a display the bus address would also be left on the X
            // server, where a later Chromium would find it out of date.
            .env_remove("DISPLAY")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| Error::other(format!("start dbus-daemon: {e}")))?;
        let mut address = String::new();
        if let Some(stdout) = child.stdout.take() {
            BufReader::new(stdout).read_line(&mut address)?;
        }
        let bus = Self {
            child,
            address: address.trim().to_owned(),
        };
        if bus.address.is_empty() {
            return Err(Error::other("dbus-daemon gave no address"));
        }
        Ok(bus)
    }
}

impl Drop for SessionBus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Chromium takes switches with one or two dashes and an optional value.
fn forbidden(arg: &str) -> bool {
    let name = arg.trim_start_matches('-').split('=').next().unwrap_or("");
    arg.starts_with('-')
        && (name.starts_with("remote-")
            || name.contains("sandbox")
            || matches!(name, "enable-automation" | "headless" | "single-process"))
}

pub(crate) fn args(cfg: &ChromiumConfig) -> Vec<String> {
    let mut cfg = cfg.clone();
    // Where the GPU cannot be used, as in most containers, Chromium may paint
    // nothing, and then its accessibility tree stays on the first page.
    cfg.opts.disable_gpu = true;
    let mut args = chromium_args(&cfg);
    args.retain(|arg| !forbidden(arg));
    args.insert(0, "--force-renderer-accessibility=basic".into());
    args
}

fn merge(into: &mut Value, from: Value) {
    match from {
        Value::Object(from) => {
            if !into.is_object() {
                *into = json!({});
            }
            for (key, value) in from {
                merge(&mut into[key], value);
            }
        }
        value => *into = value,
    }
}

/// Makes the profile save downloads in `downloads` without asking. Chromium
/// must not be running.
pub(crate) fn set_download_dir(profile: &Path, downloads: &Path) -> Result<()> {
    let dir = profile.join("Default");
    let file = dir.join("Preferences");
    let mut preferences = match std::fs::read(&file) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(preferences) => preferences,
            // Chromium also sets a damaged file aside and starts a new one.
            Err(error) => {
                eprintln!("doghot: {} is damaged: {error}", file.display());
                std::fs::rename(&file, dir.join("Preferences.bad"))?;
                json!({})
            }
        },
        Err(error) if error.kind() == ErrorKind::NotFound => json!({}),
        Err(error) => return Err(error),
    };
    let downloads = std::path::absolute(downloads)?;
    merge(
        &mut preferences,
        json!({
            "download": {
                "default_directory": downloads.to_string_lossy(),
                "prompt_for_download": false,
            },
            // The list that opens by itself would cover the page.
            "download_bubble": {"partial_view_enabled": false},
        }),
    );
    std::fs::create_dir_all(&dir)?;
    let next = dir.join("Preferences.doghot");
    std::fs::write(&next, preferences.to_string())?;
    std::fs::rename(next, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_preferences_are_kept() {
        let mut preferences = json!({"download": {"a": 1, "b": 2}, "c": 3, "d": "x"});
        merge(
            &mut preferences,
            json!({"download": {"b": 4}, "d": {"e": 5}}),
        );
        assert_eq!(
            preferences,
            json!({"download": {"a": 1, "b": 4}, "c": 3, "d": {"e": 5}})
        );
    }

    #[test]
    fn damaged_preferences_do_not_stop_the_browser() {
        let profile = std::env::temp_dir().join(format!("doghot-prefs-{}", std::process::id()));
        let dir = profile.join("Default");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Preferences"), "{\"a\":").unwrap();
        set_download_dir(&profile, Path::new("/downloads")).unwrap();
        let saved = std::fs::read(dir.join("Preferences")).unwrap();
        let bad = std::fs::read_to_string(dir.join("Preferences.bad")).unwrap();
        std::fs::remove_dir_all(&profile).unwrap();
        let saved: Value = serde_json::from_slice(&saved).unwrap();
        assert_eq!(saved["download"]["default_directory"], "/downloads");
        assert_eq!(bad, "{\"a\":");
    }

    #[test]
    fn no_debugging_and_no_way_out_of_the_sandbox() {
        let mut cfg = ChromiumConfig::with_defaults("chromium".into(), "/p".into(), ":0".into());
        cfg.opts.extra_args = [
            "--remote-debugging-pipe",
            "-remote-debugging-port=1",
            "--no-sandbox=1",
            "--disable-seccomp-filter-sandbox",
            "--lang=es",
        ]
        .map(str::to_owned)
        .to_vec();
        let args = args(&cfg);
        assert!(args.iter().any(|a| a == "--lang=es"));
        assert!(args.iter().any(|a| a == "--disable-gpu"));
        assert!(args.iter().any(|a| a.starts_with("--force-renderer-acc")));
        assert!(!args
            .iter()
            .any(|a| a.contains("remote-debugging") || a.contains("sandbox")));
    }
}
