use crate::driver::{dialog, DriverHandle};
use doghot_proto::{Delta, RestState, View};
use serde_json::Value;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use tokio::sync::Mutex;

#[derive(Clone)]
pub struct ViewCache {
    last: Arc<Mutex<Option<View>>>,
    ids: Arc<Mutex<doghot_view::IdMap>>,
    next_id: Arc<AtomicU64>,
}

impl Default for ViewCache {
    fn default() -> Self {
        Self {
            last: Arc::new(Mutex::new(None)),
            ids: Arc::new(Mutex::new(doghot_view::IdMap::default())),
            next_id: Arc::new(AtomicU64::new(1)),
        }
    }
}

impl ViewCache {
    pub async fn get(&self) -> Option<View> {
        self.last.lock().await.clone()
    }

    pub async fn store(&self, view: View) {
        *self.last.lock().await = Some(view);
    }

    pub async fn clear(&self) {
        *self.last.lock().await = None;
    }

    pub fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    async fn capture_inner(
        &self,
        driver: &DriverHandle,
        session: &str,
        full_page: bool,
    ) -> Result<View, String> {
        if let Some(dlg) = dialog::open(session) {
            return Err(dlg.note());
        }
        let mut ids = self.ids.lock().await;
        let fut = driver.capture(session, self.next_id(), &mut ids, full_page);
        tokio::time::timeout(std::time::Duration::from_secs(10), fut)
            .await
            .map_err(|_| {
                "view capture timed out after 10s: the page is busy or crashed; navigate to \
                 its address again or use another tab"
                    .to_owned()
            })?
    }

    pub async fn capture(&self, driver: &DriverHandle, session: &str) -> Result<View, String> {
        self.capture_inner(driver, session, false).await
    }

    pub async fn capture_full_page(
        &self,
        driver: &DriverHandle,
        session: &str,
    ) -> Result<View, String> {
        self.capture_inner(driver, session, true).await
    }
}

pub(super) fn detect_blocked(view: &View) -> Option<&'static str> {
    crate::code::effect::detect_block(view)
}

pub(super) async fn handle_view(
    driver: &DriverHandle,
    session: &str,
    display: &Arc<doghot_x11::input::Display>,
    cache: &ViewCache,
    args: &Value,
) -> Result<super::ActionOutput, String> {
    if let Some(dlg) = dialog::open(session) {
        return Err(dlg.note());
    }
    let mode = args["mode"].as_str().unwrap_or("full");
    let budget = args["budget"].as_u64().map(|b| b as usize).unwrap_or(0);
    let (px, py) = display.pointer();
    if mode == "screenshot" {
        let data_b64 = driver.screenshot(session).await?;
        return Ok(super::ActionOutput::Image {
            data_b64,
            mime_type: "image/jpeg".into(),
            summary: format!("screenshot jpeg | pointer=({px},{py})"),
        });
    }
    let mut view = cache.capture(driver, session).await?;
    view.state = match crate::rest_runtime::state() {
        "light" => RestState::Light,
        "deep" => RestState::Deep,
        _ => RestState::Active,
    };
    if budget > 0 {
        doghot_view::apply_budget(&mut view, budget);
    }
    let prev = cache.get().await;
    cache.store(view.clone()).await;
    if mode == "delta" {
        if let Some(previous) = prev {
            let diff = doghot_view::delta(&previous, &view);
            return Ok(super::ActionOutput::Text(format_delta(&diff, px, py)));
        }
    }
    if mode == "compact" {
        view.text.clear();
    }
    Ok(super::ActionOutput::Text(format!(
        "{}\npointer {px},{py}",
        view.to_lines()
    )))
}

fn format_delta(diff: &Delta, px: i32, py: i32) -> String {
    let mut lines = vec![format!(
        "@delta state={:?} added={} removed={} changed={}",
        diff.state,
        diff.added.len(),
        diff.removed.len(),
        diff.changed.len()
    )];
    for el in &diff.added {
        lines.push(format!(
            "+#{} {} {:?} {},{},{},{}",
            el.id, el.role, el.name, el.rect.x, el.rect.y, el.rect.width, el.rect.height
        ));
    }
    if !diff.removed.is_empty() {
        let ids: Vec<String> = diff.removed.iter().map(|id| format!("#{id}")).collect();
        lines.push(format!("- {}", ids.join(" ")));
    }
    for el in &diff.changed {
        let val = el
            .value
            .as_deref()
            .map(|v| format!(" = {v:?}"))
            .unwrap_or_default();
        lines.push(format!("~#{} {} {:?}{val}", el.id, el.role, el.name));
    }
    lines.push(format!("pointer {px},{py}"));
    lines.join("\n")
}
