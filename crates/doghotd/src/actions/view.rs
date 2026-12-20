use crate::service::CdpAdapter;
use doghot_proto::{Delta, RestState, View};
use serde_json::{json, Value};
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
        cdp: &doghot_cdp::CdpClient,
        session: &str,
        full_page: bool,
    ) -> Result<View, String> {
        let adapter = CdpAdapter(cdp.clone(), session.to_owned());
        let mut ids = self.ids.lock().await;
        let fut =
            doghot_view::capture_with_options(&adapter, None, self.next_id(), &mut ids, full_page);
        tokio::time::timeout(std::time::Duration::from_secs(10), fut)
            .await
            .map_err(|_| "view capture timed out after 10s (page renderer busy)".to_owned())?
            .map_err(|e| e.to_string())
    }

    pub async fn capture(
        &self,
        cdp: &doghot_cdp::CdpClient,
        session: &str,
    ) -> Result<View, String> {
        self.capture_inner(cdp, session, false).await
    }

    pub async fn capture_full_page(
        &self,
        cdp: &doghot_cdp::CdpClient,
        session: &str,
    ) -> Result<View, String> {
        self.capture_inner(cdp, session, true).await
    }
}

pub(super) fn detect_blocked(view: &View) -> Option<&'static str> {
    let hit = |s: &str| {
        let l = s.to_ascii_lowercase();
        l.contains("just a moment")
            || l.contains("attention required")
            || l.contains("verify you are human")
            || l.contains("checking your browser")
    };
    let in_dialog = view.dialog.as_deref().is_some_and(hit);
    let in_text = view.text.iter().any(|b| hit(&b.text));
    (hit(&view.title) || in_dialog || in_text).then_some("cloudflare")
}

pub(super) async fn handle_view(
    cdp: &doghot_cdp::CdpClient,
    session: &str,
    display: &Arc<doghot_x11::input::Display>,
    cache: &ViewCache,
    args: &Value,
) -> Result<super::ActionOutput, String> {
    let mode = args["mode"].as_str().unwrap_or("full");
    let budget = args["budget"].as_u64().map(|b| b as usize).unwrap_or(0);
    let (px, py) = display.pointer();
    if mode == "screenshot" {
        let resp = cdp
            .call(
                Some(session),
                "Page.captureScreenshot",
                json!({"format": "jpeg", "quality": 65}),
            )
            .await
            .map_err(|e| e.to_string())?;
        let data_b64 = resp["data"]
            .as_str()
            .ok_or("captureScreenshot returned no data")?
            .to_owned();
        return Ok(super::ActionOutput::Image {
            data_b64,
            mime_type: "image/jpeg".into(),
            summary: format!("screenshot jpeg | pointer=({px},{py})"),
        });
    }
    let mut view = cache.capture(cdp, session).await?;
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
