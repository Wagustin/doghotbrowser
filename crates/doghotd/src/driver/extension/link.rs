//! The daemon's end of the extension: a socket only our own native host, started
//! by our own Chromium, may use. Frames are a length and that much JSON.
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    os::unix::fs::PermissionsExt,
    path::Path,
    sync::{
        atomic::{AtomicU32, AtomicU64, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{UnixListener, UnixStream},
    sync::{oneshot, watch},
    time::timeout,
};

/// Chromium refuses anything longer from a native host.
const MAX_OUT: usize = 1 << 20;
const MAX_IN: usize = 8 << 20;
/// How long a request waits for a link that is down to come back.
const RECONNECT: Duration = Duration::from_secs(10);
const LOST: &str = "the link with the browser extension was lost";

type Reply = Result<Value, String>;
type Writer = Box<dyn AsyncWrite + Send + Unpin>;

struct Shared {
    /// The Chromium we started, the only parent a native host may have.
    browser: AtomicU32,
    requests: AtomicU64,
    links: AtomicU64,
    writer: tokio::sync::Mutex<Option<(u64, Writer)>>,
    pending: Mutex<HashMap<u64, oneshot::Sender<Reply>>>,
    /// The link in use; zero while there is none.
    up: watch::Sender<u64>,
}

impl Shared {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            browser: AtomicU32::new(0),
            requests: AtomicU64::new(0),
            links: AtomicU64::new(0),
            writer: tokio::sync::Mutex::new(None),
            pending: Mutex::default(),
            up: watch::channel(0).0,
        })
    }

    fn pending(&self) -> MutexGuard<'_, HashMap<u64, oneshot::Sender<Reply>>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Drops the entry of a request that ended, answered or not.
struct Forget<'a>(&'a Shared, u64);

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        self.0.pending().remove(&self.1);
    }
}

/// Returns when there has been no link for too long: `first` for the first one,
/// `lost` after having had one.
async fn missed(mut up: watch::Receiver<u64>, first: Duration, lost: Duration) {
    let mut limit = first;
    loop {
        if !matches!(
            timeout(limit, up.wait_for(|link| *link != 0)).await,
            Ok(Ok(_))
        ) {
            return;
        }
        limit = lost;
        if up.wait_for(|link| *link == 0).await.is_err() {
            return;
        }
    }
}

pub(crate) struct Link {
    shared: Arc<Shared>,
    accepting: Option<tokio::task::JoinHandle<()>>,
    watching: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl Drop for Link {
    fn drop(&mut self) {
        let watching = self
            .watching
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        for task in self.accepting.take().into_iter().chain(watching) {
            task.abort();
        }
    }
}

fn frame(message: &Value) -> Result<Vec<u8>, String> {
    let body = serde_json::to_vec(message).map_err(|e| e.to_string())?;
    if body.len() > MAX_OUT {
        return Err("the message for the browser extension is too long".into());
    }
    let mut out = (body.len() as u32).to_ne_bytes().to_vec();
    out.extend(body);
    Ok(out)
}

async fn read_frame(from: &mut (impl AsyncRead + Unpin)) -> Result<Value, String> {
    let mut head = [0_u8; 4];
    from.read_exact(&mut head)
        .await
        .map_err(|e| e.to_string())?;
    let length = u32::from_ne_bytes(head) as usize;
    if length > MAX_IN {
        return Err(format!("a message of {length} bytes is too long"));
    }
    let mut body = vec![0; length];
    from.read_exact(&mut body)
        .await
        .map_err(|e| e.to_string())?;
    serde_json::from_slice(&body).map_err(|e| e.to_string())
}

fn parent_of(pid: i32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name, in brackets, may itself hold spaces and brackets.
    let (_, rest) = stat.rsplit_once(')')?;
    rest.split_whitespace().nth(1)?.parse().ok()
}

/// Only our own binary, run by our user as a child of our Chromium.
fn trusted(peer: &UnixStream, browser: u32) -> Result<(), String> {
    let cred = peer.peer_cred().map_err(|e| e.to_string())?;
    // SAFETY: getuid cannot fail.
    if cred.uid() != unsafe { libc::getuid() } {
        return Err("another user".into());
    }
    let pid = cred.pid().ok_or("no process id")?;
    let theirs = std::fs::read_link(format!("/proc/{pid}/exe")).map_err(|e| e.to_string())?;
    let ours = std::env::current_exe().map_err(|e| e.to_string())?;
    if theirs != ours {
        return Err(format!("another program, {}", theirs.display()));
    }
    if browser == 0 || parent_of(pid) != Some(browser) {
        return Err("not started by our Chromium".into());
    }
    Ok(())
}

/// Serves one accepted link until it ends. A new one that says hello replaces
/// the old, and what the old one owed is lost, never asked again.
async fn converse(
    shared: Arc<Shared>,
    mut from: impl AsyncRead + Unpin,
    to: Writer,
) -> Result<(), String> {
    let hello = timeout(Duration::from_secs(5), read_frame(&mut from))
        .await
        .map_err(|_| "no hello")??;
    let version = env!("CARGO_PKG_VERSION");
    if hello["event"] != "hello" || hello["version"] != version {
        return Err(format!("not a hello of version {version}: {hello}"));
    }
    let link = shared.links.fetch_add(1, Ordering::SeqCst) + 1;
    {
        let mut writer = shared.writer.lock().await;
        *writer = Some((link, to));
        shared.pending().clear();
        shared.up.send_replace(link);
    }
    eprintln!("doghot: the browser extension connected");
    let ended = loop {
        let message = match read_frame(&mut from).await {
            Ok(message) => message,
            Err(error) => break error,
        };
        let Some(id) = message["id"].as_u64() else {
            continue;
        };
        let waiting = shared.pending().remove(&id);
        if let Some(waiting) = waiting {
            let reply = match message.get("err") {
                Some(error) => Err(error.as_str().unwrap_or("unknown error").to_owned()),
                None => Ok(message["ok"].clone()),
            };
            let _ = waiting.send(reply);
        }
    };
    let mut writer = shared.writer.lock().await;
    if writer.as_ref().is_some_and(|(current, _)| *current == link) {
        *writer = None;
        shared.pending().clear();
        shared.up.send_replace(0);
    }
    Err(ended)
}

impl Link {
    /// Listens at `path`, replacing what an earlier browser left there.
    pub fn open(path: &Path) -> Result<Self, String> {
        let fail = |e: std::io::Error| format!("{}: {e}", path.display());
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(fail(e)),
            _ => {}
        }
        let listener = UnixListener::bind(path).map_err(fail)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(fail)?;
        let shared = Shared::new();
        let serving = shared.clone();
        let accepting = tokio::spawn(async move {
            loop {
                let stream = match listener.accept().await {
                    Ok((stream, _)) => stream,
                    Err(error) => {
                        eprintln!("doghot: extension socket: {error}");
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        continue;
                    }
                };
                if let Err(why) = trusted(&stream, serving.browser.load(Ordering::SeqCst)) {
                    eprintln!("doghot: rejected extension link: {why}");
                    continue;
                }
                let shared = serving.clone();
                tokio::spawn(async move {
                    let (from, to) = stream.into_split();
                    if let Err(error) = converse(shared, from, Box::new(to)).await {
                        eprintln!("doghot: extension link ended: {error}");
                    }
                });
            }
        });
        Ok(Self {
            shared,
            accepting: Some(accepting),
            watching: Mutex::default(),
        })
    }

    /// Ends a Chromium whose extension stays away, so the monitor starts another.
    pub fn watch(&self, browser: u32) {
        let up = self.shared.up.subscribe();
        let task = tokio::spawn(async move {
            missed(up, Duration::from_secs(45), Duration::from_secs(15)).await;
            eprintln!("doghot: the browser extension stayed away; restarting Chromium");
            // Only while it is still our child: the number could be reused.
            if parent_of(browser as i32) == Some(std::process::id()) {
                // SAFETY: a signal to our own child.
                unsafe {
                    libc::kill(browser as libc::pid_t, libc::SIGTERM);
                }
            }
        });
        *self.watching.lock().unwrap_or_else(|e| e.into_inner()) = Some(task);
    }

    pub fn expect(&self, browser: u32) {
        self.shared.browser.store(browser, Ordering::SeqCst);
    }

    /// The process id of our Chromium.
    pub fn browser(&self) -> u32 {
        self.shared.browser.load(Ordering::SeqCst)
    }

    /// Which link is in use: another number means the earlier one was lost.
    pub fn generation(&self) -> u64 {
        *self.shared.up.borrow()
    }

    /// Waits for the extension to be there.
    pub async fn ready(&self, limit: Duration) -> Result<(), String> {
        let mut up = self.shared.up.subscribe();
        let waited = timeout(limit, up.wait_for(|link| *link != 0)).await;
        match waited {
            Ok(Ok(_)) => Ok(()),
            _ => Err("the browser extension is not connected".into()),
        }
    }

    async fn send(&self, op: &str, mut message: Value) -> Reply {
        self.ready(RECONNECT).await?;
        let id = self.shared.requests.fetch_add(1, Ordering::SeqCst) + 1;
        message["id"] = json!(id);
        message["op"] = json!(op);
        let bytes = frame(&message)?;
        let (answer, answered) = oneshot::channel();
        self.shared.pending().insert(id, answer);
        let _forget = Forget(&self.shared, id);
        let shared = self.shared.clone();
        // In its own task: a request given up must not leave half a frame.
        tokio::spawn(async move {
            let mut writer = shared.writer.lock().await;
            // Given up, or lost with an earlier link: it must not happen later.
            if !shared.pending().contains_key(&id) {
                return;
            }
            let sent = match writer.as_mut() {
                Some((_, to)) => to.write_all(&bytes).await.is_ok(),
                None => false,
            };
            if !sent {
                shared.pending().remove(&id);
            }
        });
        answered.await.map_err(|_| LOST.to_owned())?
    }

    /// Asks the extension to do `op` with the fields of the object `message`.
    pub async fn ask(&self, op: &str, message: Value, limit: Duration) -> Reply {
        timeout(limit, self.send(op, message))
            .await
            .map_err(|_| format!("the browser extension did not answer {op}"))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::DuplexStream;

    /// A link whose extension is the other end of two pipes.
    async fn linked() -> (Arc<Link>, DuplexStream, DuplexStream) {
        let shared = Shared::new();
        let (mut extension, from) = tokio::io::duplex(64);
        let (to, daemon_out) = tokio::io::duplex(1024);
        tokio::spawn(converse(shared.clone(), from, Box::new(to)));
        let hello = json!({"event": "hello", "version": env!("CARGO_PKG_VERSION")});
        extension.write_all(&frame(&hello).unwrap()).await.unwrap();
        let link = Arc::new(Link {
            shared,
            accepting: None,
            watching: Mutex::default(),
        });
        link.ready(Duration::from_secs(1)).await.unwrap();
        (link, extension, daemon_out)
    }

    fn asking(link: &Arc<Link>, limit: u64) -> tokio::task::JoinHandle<Reply> {
        let link = link.clone();
        let limit = Duration::from_millis(limit);
        tokio::spawn(async move { link.ask("ping", json!({}), limit).await })
    }

    #[tokio::test]
    async fn an_answer_in_pieces_is_put_together() {
        let (link, mut extension, mut requests) = linked().await;
        let answer = asking(&link, 2000);
        let request = read_frame(&mut requests).await.unwrap();
        assert_eq!(request["op"], "ping");
        let bytes = frame(&json!({"id": request["id"], "ok": "x".repeat(500)})).unwrap();
        for piece in bytes.chunks(7) {
            extension.write_all(piece).await.unwrap();
        }
        assert_eq!(answer.await.unwrap().unwrap(), "x".repeat(500));
    }

    #[tokio::test]
    async fn a_late_answer_is_ignored() {
        let (link, mut extension, mut requests) = linked().await;
        let slow = asking(&link, 50);
        let first = read_frame(&mut requests).await.unwrap();
        assert!(slow.await.unwrap().unwrap_err().contains("did not answer"));
        assert!(link.shared.pending().is_empty());
        let next = asking(&link, 2000);
        let second = read_frame(&mut requests).await.unwrap();
        for (request, text) in [(&first, "old"), (&second, "new")] {
            let answer = json!({"id": request["id"], "ok": text});
            extension.write_all(&frame(&answer).unwrap()).await.unwrap();
        }
        assert_eq!(next.await.unwrap().unwrap(), "new");
    }

    #[tokio::test]
    async fn a_request_given_up_before_it_is_written_never_leaves() {
        let (link, _extension, mut requests) = linked().await;
        let held = link.shared.writer.lock().await;
        let late = asking(&link, 50);
        assert!(late.await.unwrap().is_err());
        drop(held);
        let _next = asking(&link, 2000);
        let sent = read_frame(&mut requests).await.unwrap();
        assert_eq!(sent["id"], 2);
    }

    #[tokio::test]
    async fn a_request_for_a_replaced_link_is_not_sent_to_the_new_one() {
        let (link, _extension, _requests) = linked().await;
        let held = link.shared.writer.lock().await;
        let waiting = asking(&link, 2000);
        while link.shared.pending().is_empty() {
            tokio::task::yield_now().await;
        }
        // What a new hello does to what was waiting.
        link.shared.pending().clear();
        drop(held);
        assert_eq!(waiting.await.unwrap().unwrap_err(), LOST);
    }

    #[tokio::test]
    async fn a_lost_link_fails_what_was_waiting() {
        let (link, extension, mut requests) = linked().await;
        let answer = asking(&link, 2000);
        read_frame(&mut requests).await.unwrap();
        drop(extension);
        assert_eq!(answer.await.unwrap().unwrap_err(), LOST);
        assert!(link.ready(Duration::from_millis(50)).await.is_err());
    }

    #[tokio::test]
    async fn a_link_that_stays_away_is_noticed() {
        let (up, receiver) = watch::channel(0);
        let short = Duration::from_millis(50);
        missed(receiver, short, short).await;
        let task = tokio::spawn(missed(up.subscribe(), Duration::from_secs(5), short));
        up.send_replace(1);
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert!(!task.is_finished());
        up.send_replace(0);
        timeout(Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn too_long_a_message_is_refused() {
        let mut bytes: &[u8] = &(MAX_IN as u32 + 1).to_ne_bytes();
        let error = read_frame(&mut bytes).await.unwrap_err();
        assert!(error.contains("too long"), "{error}");
        assert!(frame(&json!("x".repeat(MAX_OUT))).is_err());
    }

    #[tokio::test]
    async fn another_version_is_not_let_in() {
        let mut hello: &[u8] = &frame(&json!({"event": "hello", "version": "0.0.0"})).unwrap();
        let shared = Shared::new();
        let ended = converse(shared.clone(), &mut hello, Box::new(Vec::new())).await;
        assert!(ended.unwrap_err().contains("not a hello"));
        assert_eq!(*shared.up.borrow(), 0);
    }
}
