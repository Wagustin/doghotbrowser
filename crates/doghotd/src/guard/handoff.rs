//! Remote help: a password protected door to the viewer that stays closed until
//! the agent asks a person for help.
use super::approval::random_id;
use axum::http::{header, HeaderMap};
use base64::{engine::general_purpose::STANDARD, Engine};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::sync::watch;

const OPEN_FOR: Duration = Duration::from_secs(15 * 60);
const SESSION_FOR: Duration = Duration::from_secs(30 * 60);
const MAX_ATTEMPTS: u32 = 5;
const ITERATIONS: u32 = 600_000;
const COOKIE: &str = "doghot_viewer";

#[derive(Clone)]
pub struct ViewerConfig {
    /// Origin people open, for example `https://help.example.com`.
    pub url: String,
    pub user: String,
    password_hash: String,
}

#[derive(Default)]
struct State {
    open_until: Option<Instant>,
    reason: String,
    sessions: HashMap<String, Instant>,
    attempts: u32,
}

#[derive(Debug, PartialEq)]
pub enum LoginError {
    Closed,
    Bad,
}

pub struct Gate {
    config: Option<ViewerConfig>,
    state: Mutex<State>,
    closed: watch::Sender<u64>,
}

impl Gate {
    pub fn from_env() -> Self {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        let config = match (
            var("DOGHOT_VIEWER_URL"),
            var("DOGHOT_VIEWER_USER"),
            var("DOGHOT_VIEWER_PASSWORD_HASH"),
        ) {
            (Some(url), Some(user), Some(password_hash)) => {
                ViewerConfig::new(&url, &user, &password_hash)
            }
            _ => None,
        };
        Self::new(config)
    }

    pub fn new(config: Option<ViewerConfig>) -> Self {
        Self {
            config,
            state: Mutex::new(State::default()),
            closed: watch::Sender::new(0),
        }
    }

    pub fn config(&self) -> Option<&ViewerConfig> {
        self.config.as_ref()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Lets one person log in for a while. Returns the link to send them.
    pub fn open(&self, reason: &str) -> Result<(String, u64), String> {
        let config = self.config.as_ref().ok_or(
            "remote viewer not configured; ask the person to use the local viewer instead",
        )?;
        let mut state = self.state();
        state.open_until = Some(Instant::now() + OPEN_FOR);
        state.reason = reason.chars().take(200).collect();
        state.attempts = 0;
        Ok((config.url.clone(), OPEN_FOR.as_secs()))
    }

    pub fn is_open(&self) -> bool {
        self.state().open_until.is_some_and(|t| t > Instant::now())
    }

    pub fn reason(&self) -> String {
        self.state().reason.clone()
    }

    /// Every attempt counts before the password is checked, so parallel guesses
    /// cannot exceed the limit.
    fn take_attempt(&self) -> Result<(), LoginError> {
        if !self.is_open() {
            return Err(LoginError::Closed);
        }
        let attempts = {
            let mut state = self.state();
            state.attempts += 1;
            state.attempts
        };
        if attempts > MAX_ATTEMPTS {
            self.close();
            return Err(LoginError::Closed);
        }
        Ok(())
    }

    /// Blocking: the password hash is slow on purpose.
    pub fn login(&self, user: &str, password: &str) -> Result<String, LoginError> {
        let config = self.config.as_ref().ok_or(LoginError::Closed)?;
        self.take_attempt()?;
        let password_ok = verify_password(&config.password_hash, password);
        if !(same(user.as_bytes(), config.user.as_bytes()) & password_ok) {
            if self.state().attempts >= MAX_ATTEMPTS {
                self.close();
            }
            return Err(LoginError::Bad);
        }
        let sid = random_id().map_err(|_| LoginError::Closed)?;
        let mut state = self.state();
        // Closed while the hash was running: stay closed.
        if state.open_until.is_none() {
            return Err(LoginError::Closed);
        }
        state.attempts = 0;
        state
            .sessions
            .insert(sid.clone(), Instant::now() + SESSION_FOR);
        Ok(sid)
    }

    /// The session named by the request cookie and when it ends.
    pub fn session(&self, headers: &HeaderMap) -> Option<(String, Instant)> {
        let sid = headers
            .get(header::COOKIE)?
            .to_str()
            .ok()?
            .split(';')
            .find_map(|part| part.trim().strip_prefix(COOKIE)?.strip_prefix('='))?
            .to_owned();
        let until = *self.state().sessions.get(&sid)?;
        (until > Instant::now()).then_some((sid, until))
    }

    pub fn cookie(&self, sid: &str) -> String {
        let secure = self
            .config
            .as_ref()
            .is_some_and(|c| c.url.starts_with("https://"));
        let age = if sid.is_empty() {
            0
        } else {
            SESSION_FOR.as_secs()
        };
        format!(
            "{COOKIE}={sid}; HttpOnly; SameSite=Strict; Path=/; Max-Age={age}{}",
            if secure { "; Secure" } else { "" }
        )
    }

    /// Ends every session and drops the connected viewers.
    pub fn close(&self) {
        {
            let mut state = self.state();
            state.open_until = None;
            state.sessions.clear();
        }
        self.closed.send_modify(|n| *n += 1);
    }

    /// Resolves when the door closes or the session runs out.
    pub fn ended(&self, until: Instant) -> impl std::future::Future<Output = ()> + Send + 'static {
        let mut closed = self.closed.subscribe();
        async move {
            let left = until.saturating_duration_since(Instant::now());
            tokio::select! {
                _ = closed.changed() => {}
                () = tokio::time::sleep(left) => {}
            }
        }
    }
}

impl ViewerConfig {
    /// `url` must be a bare origin, so the Host and Origin checks can be exact.
    pub fn new(url: &str, user: &str, password_hash: &str) -> Option<Self> {
        let url = url.trim().trim_end_matches('/').to_ascii_lowercase();
        let (scheme, host) = url.split_once("://")?;
        if !matches!(scheme, "http" | "https") || host.is_empty() || host.contains('/') {
            return None;
        }
        Some(Self {
            url,
            user: user.trim().to_owned(),
            password_hash: password_hash.trim().to_owned(),
        })
    }

    pub fn host(&self) -> &str {
        self.url.split_once("://").map_or("", |(_, host)| host)
    }
}

fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// First block of PBKDF2-HMAC-SHA256.
fn pbkdf2(password: &[u8], salt: &[u8], iterations: u32) -> Option<[u8; 32]> {
    let keyed = Hmac::<Sha256>::new_from_slice(password).ok()?;
    let mut mac = keyed.clone();
    mac.update(salt);
    mac.update(&1_u32.to_be_bytes());
    let mut block: [u8; 32] = mac.finalize().into_bytes().into();
    let mut out = block;
    for _ in 1..iterations {
        let mut mac = keyed.clone();
        mac.update(&block);
        block = mac.finalize().into_bytes().into();
        out.iter_mut().zip(block).for_each(|(o, b)| *o ^= b);
    }
    Some(out)
}

/// `pbkdf2-sha256:iterations:salt:hash`. No `$`, which env files would expand.
pub fn hash_password(password: &str) -> Result<String, String> {
    if password.chars().count() < 10 {
        return Err("use at least 10 characters".into());
    }
    let salt = random_id()?;
    let hash = pbkdf2(password.as_bytes(), salt.as_bytes(), ITERATIONS)
        .ok_or("cannot hash the password")?;
    Ok(format!(
        "pbkdf2-sha256:{ITERATIONS}:{}:{}",
        STANDARD.encode(salt),
        STANDARD.encode(hash)
    ))
}

fn verify_password(stored: &str, password: &str) -> bool {
    let parts: Vec<&str> = stored.split(':').collect();
    let ["pbkdf2-sha256", iterations, salt, hash] = parts[..] else {
        return false;
    };
    let (Ok(iterations), Ok(salt), Ok(hash)) = (
        iterations.parse::<u32>(),
        STANDARD.decode(salt),
        STANDARD.decode(hash),
    ) else {
        return false;
    };
    pbkdf2(password.as_bytes(), &salt, iterations).is_some_and(|got| same(&got, &hash))
}

#[cfg(test)]
#[path = "handoff_tests.rs"]
mod tests;
