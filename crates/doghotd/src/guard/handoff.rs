//! Remote help: a door to the viewer that stays closed until the agent asks a
//! person for help, and opens with a code that works once. An owner with the
//! PIN can register a security key per device; from then on the code alone
//! opens nothing.
use super::{
    approval::random_id,
    passkey::{Registered, Reply, Store},
};
use axum::http::{header, HeaderMap};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::sync::watch;

const OPEN_FOR: Duration = Duration::from_secs(15 * 60);
const SESSION_FOR: Duration = Duration::from_secs(30 * 60);
const MAX_ATTEMPTS: u32 = 5;
const MIN_PIN: usize = 8;
const PIN_LOCK: Duration = Duration::from_secs(60 * 60);
/// No 0/O or 1/I/L: people retype it from a chat on a phone.
const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const COOKIE: &str = "doghot_viewer";

#[derive(Clone)]
pub struct ViewerConfig {
    /// Origin people open, for example `https://help.example.com`.
    pub url: String,
}

struct Session {
    until: Instant,
    /// What a new key must sign. Only sessions opened with the PIN have one,
    /// and it is spent on one key.
    enroll: Option<String>,
}

#[derive(Default)]
struct State {
    open_until: Option<Instant>,
    /// Gone once somebody signs in with it.
    code: Option<String>,
    /// What the key must sign to come in through this door.
    challenge: String,
    reason: String,
    sessions: HashMap<String, Session>,
    attempts: u32,
    /// Outlive every new request, or asking for help would reset the count.
    wrong_pins: u32,
    locked_until: Option<Instant>,
}

#[derive(Debug, PartialEq)]
pub enum LoginError {
    Closed,
    Bad,
    Locked,
}

pub struct Gate {
    config: Option<ViewerConfig>,
    /// The agent gets the link and the code; this it never sees.
    pin: Option<String>,
    keys: Option<Store>,
    state: Mutex<State>,
    closed: watch::Sender<u64>,
}

impl Gate {
    pub fn from_env(state_dir: &Path) -> Self {
        let url = std::env::var("DOGHOT_VIEWER_URL").unwrap_or_default();
        let pin = std::env::var("DOGHOT_VIEWER_PIN").unwrap_or_default();
        Self::new(ViewerConfig::new(&url))
            .with_pin(&pin)
            .with_keys(state_dir)
    }

    pub fn with_keys(mut self, state_dir: &Path) -> Self {
        self.keys = self
            .config
            .as_ref()
            .and_then(|c| Store::new(state_dir, &c.url));
        self
    }

    fn key(&self) -> Registered {
        self.keys
            .as_ref()
            .map_or(Registered::None, Store::registered)
    }

    /// Whether a security key is in use.
    pub fn wants_key(&self) -> bool {
        self.key() != Registered::None
    }

    /// Whether a typed code opens anything. With keys it needs the PIN too.
    pub fn takes_code(&self) -> bool {
        match self.key() {
            Registered::None => true,
            Registered::Keys(_) => self.pin.is_some(),
            Registered::Broken => false,
        }
    }

    pub fn key_ids(&self) -> Vec<String> {
        match self.key() {
            Registered::Keys(ids) => ids,
            _ => Vec::new(),
        }
    }

    pub fn newest_key(&self) -> Option<u64> {
        self.keys.as_ref()?.newest()
    }

    /// Whether only the owner can get in, so an approval button can be trusted.
    pub fn can_approve(&self) -> bool {
        self.has_pin() || self.wants_key()
    }

    pub fn with_pin(mut self, pin: &str) -> Self {
        self.pin = Some(pin.trim().to_owned()).filter(|p| p.len() >= MIN_PIN);
        self
    }

    pub fn has_pin(&self) -> bool {
        self.pin.is_some()
    }

    pub fn new(config: Option<ViewerConfig>) -> Self {
        Self {
            config,
            pin: None,
            keys: None,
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

    /// Ends any earlier help and lets one person in. Returns the link and the
    /// code to send them.
    #[cfg(test)]
    pub fn open(&self, reason: &str) -> Result<(String, Option<String>, u64), String> {
        self.open_door(reason, false)
    }

    /// As `open`; with `stay`, whoever is already signed in stays. There is no
    /// code to send when only a key can open the door.
    pub fn open_door(
        &self,
        reason: &str,
        stay: bool,
    ) -> Result<(String, Option<String>, u64), String> {
        let config = self.config.as_ref().ok_or(
            "remote viewer not configured; ask the person to use the local viewer instead",
        )?;
        let code = match self.takes_code() {
            true => Some(new_code()?),
            false => None,
        };
        let challenge = random_id()?;
        if !stay {
            self.close();
        }
        let mut state = self.state();
        state.open_until = Some(Instant::now() + OPEN_FOR);
        state.code = code.clone();
        state.challenge = challenge;
        state.reason = reason.chars().take(200).collect();
        state.attempts = 0;
        Ok((config.url.clone(), code, OPEN_FOR.as_secs()))
    }

    /// Whether somebody is still expected.
    pub fn is_open(&self) -> bool {
        self.state().open_until.is_some_and(|t| t > Instant::now())
    }

    pub fn reason(&self) -> String {
        self.state().reason.clone()
    }

    /// Spends the code and starts a session. Too many wrong codes spend it.
    pub fn login(&self, typed: &str, pin: &str) -> Result<String, LoginError> {
        if !self.is_open() {
            return Err(LoginError::Closed);
        }
        if !self.takes_code() {
            return Err(LoginError::Bad);
        }
        let has_keys = self.wants_key();
        let sid = random_id().map_err(|_| LoginError::Closed)?;
        let typed: String = typed
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_uppercase())
            .collect();
        let mut state = self.state();
        let Some(code) = state.code.as_deref() else {
            return Err(LoginError::Closed);
        };
        if !same(typed.as_bytes(), code.replace('-', "").as_bytes()) {
            state.attempts += 1;
            if state.attempts >= MAX_ATTEMPTS {
                state.code = None;
                // Or a stranger could shut out the owner's key.
                if !has_keys {
                    state.open_until = None;
                }
            }
            return Err(LoginError::Bad);
        }
        if let Some(wanted) = &self.pin {
            let now = Instant::now();
            if state.locked_until.is_some_and(|until| until > now) {
                return Err(LoginError::Locked);
            }
            if !same(pin.trim().as_bytes(), wanted.as_bytes()) {
                state.wrong_pins += 1;
                if state.wrong_pins >= MAX_ATTEMPTS {
                    state.wrong_pins = 0;
                    state.locked_until = Some(now + PIN_LOCK);
                }
                return Err(LoginError::Bad);
            }
            state.wrong_pins = 0;
        }
        let enroll = (self.pin.is_some() && self.keys.is_some())
            .then(|| random_id().ok())
            .flatten();
        admit(&mut state, sid.clone(), enroll);
        Ok(sid)
    }

    /// The door challenge and the keys that may answer it.
    pub fn key_question(&self) -> Option<(String, Vec<String>)> {
        let ids = self.key_ids();
        if ids.is_empty() || !self.is_open() {
            return None;
        }
        Some((self.state().challenge.clone(), ids))
    }

    /// Signs in with the security key.
    pub fn login_key(&self, reply: &Reply) -> Result<String, LoginError> {
        let keys = self.keys.as_ref().ok_or(LoginError::Bad)?;
        if !self.is_open() {
            return Err(LoginError::Closed);
        }
        let sid = random_id().map_err(|_| LoginError::Closed)?;
        let mut state = self.state();
        if state.open_until.is_none() {
            return Err(LoginError::Closed);
        }
        if !keys.verify(reply, &state.challenge) {
            return Err(LoginError::Bad);
        }
        admit(&mut state, sid.clone(), None);
        Ok(sid)
    }

    /// What a new key must sign, if this session may make one.
    pub fn enrolment(&self, headers: &HeaderMap) -> Option<String> {
        let (sid, _) = self.session(headers)?;
        self.state().sessions.get(&sid)?.enroll.clone()
    }

    pub fn key_host(&self) -> Option<&str> {
        self.keys.as_ref().map(Store::rp_id)
    }

    /// Keeps a key of the owner's and ends every other session.
    pub fn register_key(&self, headers: &HeaderMap, reply: &Reply) -> Result<(), String> {
        const AGAIN: &str = "sign in with the code and PIN again";
        let keys = self.keys.as_ref().ok_or("no security key here")?;
        let (sid, _) = self.session(headers).ok_or(AGAIN)?;
        // Held throughout: two at once must not lose a key.
        let mut state = self.state();
        let session = state.sessions.get_mut(&sid).ok_or(AGAIN)?;
        let challenge = session.enroll.as_deref().ok_or(AGAIN)?;
        keys.register(reply, challenge)?;
        session.enroll = None;
        state.sessions.retain(|other, _| *other == sid);
        state.code = None;
        state.open_until = None;
        drop(state);
        self.closed.send_modify(|n| *n += 1);
        Ok(())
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
        let until = self.state().sessions.get(&sid)?.until;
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
            state.code = None;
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

/// Spends the door and starts the one session it was for.
fn admit(state: &mut State, sid: String, enroll: Option<String>) {
    state.code = None;
    state.open_until = None;
    state.challenge.clear();
    let until = Instant::now() + SESSION_FOR;
    state.sessions.insert(sid, Session { until, enroll });
}

impl ViewerConfig {
    /// `url` must be a bare origin, so the Host and Origin checks can be exact.
    pub fn new(url: &str) -> Option<Self> {
        let url = url.trim().trim_end_matches('/').to_ascii_lowercase();
        let (scheme, host) = url.split_once("://")?;
        if host.is_empty() || host.contains('/') {
            return None;
        }
        // Browsers omit default ports from Origin, and plain http is for tests.
        let default_port = match scheme {
            "https" => ":443",
            "http" if matches!(host.split(':').next(), Some("127.0.0.1" | "localhost")) => ":80",
            _ => return None,
        };
        let url = url.strip_suffix(default_port).unwrap_or(&url).to_owned();
        Some(Self { url })
    }

    pub fn host(&self) -> &str {
        self.url.split_once("://").map_or("", |(_, host)| host)
    }
}

fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Eight letters and digits, shown as `XXXX-XXXX`.
fn new_code() -> Result<String, String> {
    let bytes = random_id()?;
    let mut code: String = (0..16)
        .step_by(2)
        .filter_map(|i| u8::from_str_radix(bytes.get(i..i + 2)?, 16).ok())
        .map(|b| char::from(ALPHABET[usize::from(b) % ALPHABET.len()]))
        .collect();
    code.insert(4, '-');
    Ok(code)
}

#[cfg(test)]
#[path = "handoff_tests.rs"]
mod tests;
