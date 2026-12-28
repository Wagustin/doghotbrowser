use std::{
    io,
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tokio::{net::UnixStream, sync::broadcast};
use tokio_tungstenite::WebSocketStream;

mod proxy;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HumanInput {
    pub connection_id: u64,
}

struct State {
    controller: Mutex<Option<u64>>,
    last_input: Mutex<Option<Instant>>,
    /// Set by the person's input, cleared when the agent takes its tab back.
    touched: std::sync::atomic::AtomicBool,
    events: broadcast::Sender<HumanInput>,
    next_id: AtomicU64,
    active_clients: AtomicUsize,
}

#[derive(Clone)]
pub struct RfbHub(Arc<State>);

impl Default for RfbHub {
    fn default() -> Self {
        let (events, _) = broadcast::channel(32);
        Self(Arc::new(State {
            controller: Mutex::new(None),
            last_input: Mutex::new(None),
            touched: Default::default(),
            events,
            next_id: AtomicU64::new(1),
            active_clients: AtomicUsize::new(0),
        }))
    }
}

pub struct ClientGuard(Arc<State>);

impl Drop for ClientGuard {
    fn drop(&mut self) {
        self.0.active_clients.fetch_sub(1, Ordering::AcqRel);
    }
}

impl RfbHub {
    pub fn track_client(&self) -> ClientGuard {
        self.0.active_clients.fetch_add(1, Ordering::AcqRel);
        ClientGuard(self.0.clone())
    }

    pub fn has_active_clients(&self) -> bool {
        self.0.active_clients.load(Ordering::Acquire) > 0
    }

    #[allow(dead_code)]
    pub fn events(&self) -> broadcast::Receiver<HumanInput> {
        self.0.events.subscribe()
    }
    #[allow(dead_code)]
    pub fn take_control(&self) -> Result<u64, ControlBusy> {
        let mut controller = self
            .0
            .controller
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if controller.is_some() {
            return Err(ControlBusy);
        }
        let id = self.0.next_id.fetch_add(1, Ordering::Relaxed);
        *controller = Some(id);
        Ok(id)
    }

    pub fn take_or_refresh_control(&self) -> u64 {
        let mut controller = self
            .0
            .controller
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let id = controller.unwrap_or_else(|| {
            let next = self.0.next_id.fetch_add(1, Ordering::Relaxed);
            *controller = Some(next);
            next
        });
        drop(controller);
        *self
            .0
            .last_input
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Instant::now());
        id
    }

    pub fn release_control(&self, id: u64) -> bool {
        let mut controller = self
            .0
            .controller
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *controller == Some(id) {
            *controller = None;
            true
        } else {
            false
        }
    }

    pub fn release_any(&self) -> bool {
        let had_ctrl = self
            .0
            .controller
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .is_some();
        let had_input = self
            .0
            .last_input
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .is_some();
        had_ctrl || had_input
    }

    pub fn is_human_active(&self) -> bool {
        self.active_controller().is_some() || self.human_in_control()
    }
    pub fn human_in_control(&self) -> bool {
        self.0
            .last_input
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some_and(|at| at.elapsed() < Duration::from_secs(10))
    }

    pub fn active_controller(&self) -> Option<u64> {
        *self
            .0
            .controller
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn note_remote_input(&self, id: u64) {
        if self.active_controller() == Some(id) {
            self.note_input(id);
        }
    }

    #[allow(dead_code)]
    pub async fn proxy<S>(
        &self,
        websocket: WebSocketStream<S>,
        socket_path: &str,
        controller_id: Option<u64>,
    ) -> io::Result<()>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        if controller_id.is_some_and(|id| {
            *self
                .0
                .controller
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                != Some(id)
        }) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "not controller",
            ));
        }
        let unix = UnixStream::connect(socket_path).await?;
        let (unix_read, unix_write) = unix.into_split();
        let result = proxy::proxy(
            websocket,
            unix_read,
            unix_write,
            self.clone(),
            controller_id,
        )
        .await;
        if let Some(id) = controller_id {
            self.release_control(id);
        }
        result
    }

    /// Whether the person used the screen since this was last asked.
    pub fn take_touched(&self) -> bool {
        self.0.touched.swap(false, Ordering::AcqRel)
    }

    fn note_input(&self, id: u64) {
        self.0.touched.store(true, Ordering::Release);
        *self
            .0
            .last_input
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Instant::now());
        let _ = self.0.events.send(HumanInput { connection_id: id });
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlBusy;
#[cfg(test)]
#[path = "../rfb_tests.rs"]
mod tests;
