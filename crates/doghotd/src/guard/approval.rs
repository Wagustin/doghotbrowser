//! Live human-in-the-loop approval gate for sensitive clicks and credentials.
use super::permit::{Gesture, Point, Slot, State, Subject};
use crate::driver::Picture;
use serde::Serialize;
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::oneshot;

#[derive(Clone, Debug, Serialize)]
pub struct PendingApproval {
    pub id: String,
    pub action: String,
    pub origin: String,
    pub detail: String,
    pub created_at: u64,
}

/// Removes the entry even when the waiting action is dropped, e.g. by a script timeout.
struct Cleanup<'a>(&'a ApprovalGate, String);

impl Drop for Cleanup<'_> {
    fn drop(&mut self) {
        self.0
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.1);
    }
}

/// A no is an answer: agents otherwise asked again.
const REJECTED: &str = "rejected_by_human: the person said no and nothing was done. Do not ask \
                        again or look for another way; tell them it was not done.";

/// The agent must hear about an unanswered approval before its script expires.
fn capped_ttl(ttl: Duration, script: Duration) -> Duration {
    let room = script.saturating_sub(Duration::from_secs(10));
    ttl.min(room.max(Duration::from_secs(5)))
}

/// What the person who answers is shown, secrets already taken out.
#[derive(Clone)]
pub(crate) struct Shown {
    pub detail: String,
    pub address: String,
    pub picture: Option<Picture>,
}

/// The open question, with what tells whether it can still be acted on.
pub(crate) struct Question {
    pub id: String,
    pub origin: String,
    pub shown: Shown,
    pub secs_left: u64,
    pub tab: u64,
    pub document: String,
    pub point: Point,
}

pub struct ApprovalGate {
    guard_actions: Vec<String>,
    guard_domains: Vec<String>,
    ttl: Duration,
    pending: Mutex<HashMap<String, (PendingApproval, oneshot::Sender<bool>)>>,
    /// The one permission a person can answer after the action has returned,
    /// with what they are shown.
    permit: Mutex<(Slot, Option<(PendingApproval, Shown)>)>,
}

impl ApprovalGate {
    pub fn from_env() -> Self {
        let ttl_secs = std::env::var("DOGHOT_APPROVAL_TTL_SECS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|v| *v > 0 && *v <= 300)
            .unwrap_or(45);
        Self {
            guard_actions: parse_csv("DOGHOT_GUARD_ACTIONS"),
            guard_domains: parse_csv("DOGHOT_GUARD_DOMAINS"),
            ttl: capped_ttl(
                Duration::from_secs(ttl_secs),
                crate::code::mode::ScriptLimits::from_env().timeout,
            ),
            pending: Mutex::new(HashMap::new()),
            permit: Mutex::default(),
        }
    }

    /// True when some action or domain needs a person's approval.
    pub fn is_configured(&self) -> bool {
        !(self.guard_actions.is_empty() && self.guard_domains.is_empty())
    }

    /// True when some rule looks at names, so they must be known.
    pub fn matches_names(&self) -> bool {
        !self.guard_actions.is_empty()
    }

    pub fn needs_click_approval(&self, origin: &str, label: &str) -> bool {
        let lower_label = label.to_lowercase();
        let host = crate::vault::canonical_origin(origin)
            .and_then(|origin| {
                origin
                    .split_once("://")
                    .map(|(_, authority)| authority.to_owned())
            })
            .map(|authority| authority.split(':').next().unwrap_or("").to_owned());
        let action_hit = self
            .guard_actions
            .iter()
            .any(|kw| lower_label.contains(kw.as_str()));
        let domain_hit = host.is_some_and(|host| {
            self.guard_domains
                .iter()
                .any(|domain| super::net::host_matches(&host.to_ascii_lowercase(), domain))
        });
        action_hit || domain_hit
    }

    pub async fn request(&self, action: &str, origin: &str, detail: &str) -> Result<(), String> {
        let id = random_id()?;
        let (tx, rx) = oneshot::channel();
        let entry = PendingApproval {
            id: id.clone(),
            action: action.to_owned(),
            origin: origin.to_owned(),
            detail: detail.chars().take(120).collect(),
            created_at: now_secs(),
        };
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.clone(), (entry, tx));
        let _cleanup = Cleanup(self, id);
        let outcome = tokio::time::timeout(self.ttl, rx).await;
        match outcome {
            Ok(Ok(true)) => Ok(()),
            Ok(Ok(false)) => Err(REJECTED.into()),
            _ => Err(format!(
                "approval_timed_out: nobody approved within {}s; nothing was done. \
                 Do not retry; ask the user to approve in the doghot viewer.",
                self.ttl.as_secs()
            )),
        }
    }

    fn permit(&self) -> std::sync::MutexGuard<'_, (Slot, Option<(PendingApproval, Shown)>)> {
        self.permit.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The point a standing question was asked about, for the same gesture.
    pub(crate) fn asked_points(
        &self,
        tab: u64,
        gesture: &Gesture,
    ) -> Option<(Point, Option<Point>)> {
        self.permit().0.points(tab, gesture, Instant::now())
    }

    /// Ok when a person has already approved exactly this. Otherwise the
    /// question stands and the action must not be done. Never waits.
    /// `again` tells the agent what to call once it has the answer.
    pub(crate) fn ask(&self, subject: &Subject, shown: Shown, again: &str) -> Result<(), String> {
        let mut permit = self.permit();
        let (state, asked) = permit.0.ask(subject, Instant::now(), random_id)?;
        let id = asked.id.clone();
        if permit.1.as_ref().is_none_or(|(entry, _)| entry.id != id) {
            let entry = PendingApproval {
                id,
                action: subject.gesture.action.to_owned(),
                origin: subject.origin.clone(),
                detail: shown.detail.chars().take(120).collect(),
                created_at: now_secs(),
            };
            permit.1 = Some((entry, shown));
        }
        match state {
            State::Approved => Ok(()),
            State::Rejected => Err(REJECTED.into()),
            State::Pending => Err(format!(
                "approval_needed: it was not done. Call doghot.handoff(what you are about to \
                 do), send the person its url and code, end your turn, and after they answer \
                 {again}, on the same tab. They have 10 minutes from now; an approval works once."
            )),
        }
    }

    /// The agent touched the page some other way: what a person saw when
    /// they were asked may no longer be what the click would send.
    pub(crate) fn void(&self) {
        self.permit().0.void();
    }

    pub(crate) fn keep_only(&self, tab: u64, gesture: &Gesture) {
        self.permit().0.keep_only(tab, gesture);
    }

    /// True when this is not the question already standing.
    pub(crate) fn is_new(&self, subject: &Subject) -> bool {
        !self.permit().0.holds(subject, Instant::now())
    }

    /// The question waiting for an answer.
    pub(crate) fn question(&self) -> Option<Question> {
        let now = Instant::now();
        let mut permit = self.permit();
        let (slot, entry) = &mut *permit;
        let waiting = slot.waiting(now)?;
        let (listed, shown) = entry.as_ref().filter(|(e, _)| e.id == waiting.id)?;
        Some(Question {
            id: waiting.id.clone(),
            origin: listed.origin.clone(),
            shown: shown.clone(),
            secs_left: waiting.until.saturating_duration_since(now).as_secs(),
            tab: waiting.subject.tab,
            document: waiting.subject.document.clone(),
            point: waiting.subject.point,
        })
    }

    /// Answers the standing question, and only that one.
    pub(crate) fn answer(&self, id: &str, approved: bool) -> bool {
        self.permit().0.resolve(id, approved, Instant::now())
    }

    /// Uses the approval up, right before the action.
    pub(crate) fn spend(&self, subject: &Subject) -> bool {
        self.permit().0.spend(subject, Instant::now())
    }

    pub fn resolve(&self, id: &str, approved: bool) -> bool {
        if self.answer(id, approved) {
            return true;
        }
        let entry = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
        if let Some((_, tx)) = entry {
            tx.send(approved).is_ok()
        } else {
            false
        }
    }

    pub fn pending(&self) -> Vec<PendingApproval> {
        let mut list: Vec<PendingApproval> = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .map(|(p, _)| p.clone())
            .collect();
        let mut permit = self.permit();
        let waiting = permit.0.waiting(Instant::now()).map(|p| p.id.clone());
        list.extend(
            permit
                .1
                .iter()
                .filter(|(entry, _)| Some(&entry.id) == waiting.as_ref())
                .map(|(entry, _)| entry.clone()),
        );
        list
    }
}

fn parse_csv(name: &str) -> Vec<String> {
    std::env::var(name)
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

pub(crate) fn random_id() -> Result<String, String> {
    let mut bytes = [0_u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| std::io::Read::read_exact(&mut file, &mut bytes))
        .map_err(|_| "approval_id_generation_failed".to_owned())?;
    let mut id = String::with_capacity(32);
    for byte in bytes {
        use std::fmt::Write as _;
        write!(&mut id, "{byte:02x}").map_err(|_| "approval_id_generation_failed")?;
    }
    Ok(id)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn approval_expires_before_the_script() {
        let secs = std::time::Duration::from_secs;
        assert_eq!(super::capped_ttl(secs(45), secs(60)), secs(45));
        assert_eq!(super::capped_ttl(secs(45), secs(20)), secs(10));
        assert_eq!(super::capped_ttl(secs(45), secs(1)), secs(5));
    }

    #[tokio::test]
    async fn approves_denies_and_times_out() {
        let gate = Arc::new(ApprovalGate {
            guard_actions: vec!["eliminar".into()],
            guard_domains: vec!["banco.test".into()],
            ttl: Duration::from_millis(80),
            pending: Mutex::new(HashMap::new()),
            permit: Mutex::default(),
        });
        assert!(gate.needs_click_approval("https://example.com", "Eliminar cuenta"));
        assert!(gate.needs_click_approval("https://banco.test", "OK"));
        assert!(!gate.needs_click_approval("https://example.com", "Buscar"));

        let g1 = gate.clone();
        let h1 =
            tokio::spawn(async move { g1.request("click", "https://x.test", "Eliminar").await });
        tokio::time::sleep(Duration::from_millis(15)).await;
        let id1 = gate.pending()[0].id.clone();
        assert!(gate.resolve(&id1, true));
        assert!(h1.await.unwrap().is_ok());

        let g2 = gate.clone();
        let h2 =
            tokio::spawn(async move { g2.request("click", "https://x.test", "Eliminar").await });
        tokio::time::sleep(Duration::from_millis(15)).await;
        let id2 = gate.pending()[0].id.clone();
        assert!(gate.resolve(&id2, false));
        assert_eq!(h2.await.unwrap().unwrap_err(), REJECTED);

        let timed = gate.request("click", "https://x.test", "Eliminar").await;
        assert!(timed.unwrap_err().starts_with("approval_timed_out"));
    }

    #[tokio::test]
    async fn a_dropped_request_leaves_nothing_pending() {
        let gate = Arc::new(ApprovalGate {
            guard_actions: vec![],
            guard_domains: vec![],
            ttl: Duration::from_secs(30),
            pending: Mutex::new(HashMap::new()),
            permit: Mutex::default(),
        });
        let waiting = gate.clone();
        let handle =
            tokio::spawn(async move { waiting.request("click", "https://x.test", "Send").await });
        tokio::time::sleep(Duration::from_millis(15)).await;
        assert_eq!(gate.pending().len(), 1);
        handle.abort();
        let _ = handle.await;
        assert!(gate.pending().is_empty());
    }

    #[test]
    fn domain_matching_uses_host_boundaries() {
        let gate = ApprovalGate {
            guard_actions: vec![],
            guard_domains: vec!["example.com".into()],
            ttl: Duration::from_secs(1),
            pending: Mutex::new(HashMap::new()),
            permit: Mutex::default(),
        };
        assert!(gate.needs_click_approval("https://shop.example.com/path", "Search"));
        assert!(!gate.needs_click_approval("https://notexample.com", "Search"));
        assert!(!gate.needs_click_approval("https://example.com.evil.test", "Search"));
    }

    #[test]
    fn approval_ids_are_random_128_bit_hex() {
        let first = random_id().unwrap();
        let second = random_id().unwrap();
        assert_eq!(first.len(), 32);
        assert!(first.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_ne!(first, second);
    }
}
