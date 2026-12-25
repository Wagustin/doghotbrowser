//! Opens an address the way a person does. The tab is left blank first, so no
//! page can take a key, and Enter is only pressed once the address bar has been
//! read back and holds exactly the address.
use super::{hung, ExtensionDriver, Found, ASK};
use doghot_x11::{capture::selected_text, windows::TopWindow};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::time::{sleep, Instant};

const CONTROL: u32 = 0xffe3;
const RETURN: u32 = 0xff0d;
const ESCAPE: u32 = 0xff1b;
const DELETE: u32 = 0xffff;
const END: u32 = 0xff57;
const LONGEST: usize = 4_000;

const BLANK: &str = "about:blank";
const AWAY: &str = "another window took the keyboard; nothing was opened";

impl ExtensionDriver {
    async fn press(&self, symbols: &[u32]) -> Result<(), String> {
        let key = |symbol: u32, down: bool| {
            self.display
                .key(symbol, down)
                .map_err(|e| format!("keyboard: {e:?}"))
        };
        for symbol in symbols {
            key(*symbol, true)?;
        }
        sleep(Duration::from_millis(4)).await;
        for symbol in symbols.iter().rev() {
            key(*symbol, false)?;
        }
        Ok(())
    }

    /// Browser windows of the display, dialogs and choosers aside.
    fn x_windows(&self) -> Vec<TopWindow> {
        let all = self.display.windows();
        let alone = |w: &&TopWindow| !w.chooser && !all.iter().any(|other| other.id == w.owner);
        all.iter().filter(alone).copied().collect()
    }

    /// True when the browser says the window raised is the one it calls `window`.
    async fn is_front(&self, x: u32, window: i64) -> Result<bool, String> {
        if self.display.bring_up(x, false) {
            sleep(Duration::from_millis(120)).await;
        }
        let answer = self
            .link
            .ask("focused", json!({ "window": window }), ASK)
            .await?;
        Ok(answer == Value::Bool(true))
    }

    /// The X window of a browser window, raised and with the keyboard. Which is
    /// which is asked every time: a remembered pair is only the first guess.
    pub(super) async fn raise(&self, window: i64) -> Result<u32, String> {
        let known = self.windows().get(&window).copied();
        let mut candidates = self.x_windows();
        candidates.sort_by_key(|w| Some(w.id) != known);
        for candidate in candidates {
            if self.is_front(candidate.id, window).await? {
                let all = self.display.windows();
                if all.iter().any(|w| w.owner == candidate.id) {
                    return Err("a dialog is open in the window".into());
                }
                self.windows().insert(window, candidate.id);
                return Ok(candidate.id);
            }
        }
        Err("the browser window was not found on the screen".into())
    }

    /// True once the address bar, all of it selected, reads `wanted`.
    async fn bar_reads(&self, wanted: &str, limit: Duration) -> Result<bool, String> {
        self.display.clear_selection();
        // Chromium only offers a selection when it changes, so undo any first.
        self.press(&[END]).await?;
        self.press(&[CONTROL, u32::from(b'a')]).await?;
        let deadline = Instant::now() + limit;
        loop {
            let display = self.display_name.clone();
            let selected = tokio::task::spawn_blocking(move || selected_text(&display))
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| format!("selection: {e:?}"))?;
            if selected.as_deref() == Some(wanted) {
                return Ok(true);
            }
            if Instant::now() > deadline {
                // Lengths only: the address may carry something private.
                let read = selected.unwrap_or_default();
                let same = read.bytes().zip(wanted.bytes()).take_while(|(a, b)| a == b);
                eprintln!(
                    "doghot: the address bar read {} characters, not {}; alike for {}",
                    read.len(),
                    wanted.len(),
                    same.count()
                );
                return Ok(false);
            }
            sleep(Duration::from_millis(50)).await;
        }
    }

    /// Types `href` in the address bar of `x`, which shows a blank tab, and
    /// leaves it ready for Enter.
    async fn fill_bar(&self, x: u32, href: &str) -> Result<(), String> {
        let here = || match self.display.has_keys(x) {
            true => Ok(()),
            false => Err(AWAY.to_owned()),
        };
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            here()?;
            self.press(&[CONTROL, u32::from(b'l')]).await?;
            if self.bar_reads(BLANK, Duration::from_millis(400)).await? {
                break;
            }
            // Text left over from an attempt that failed stays in the bar,
            // whatever the tab loads, until Escape.
            here()?;
            self.press(&[ESCAPE]).await?;
            self.press(&[ESCAPE]).await?;
            if Instant::now() > deadline {
                return Err("the address bar was not reached; nothing was opened".into());
            }
        }
        // The address is plain ASCII, where keysyms equal the characters.
        for byte in href.bytes() {
            here()?;
            self.press(&[u32::from(byte)]).await?;
        }
        // Drops the completion the address bar may have added.
        here()?;
        self.press(&[DELETE]).await?;
        if !self.bar_reads(href, Duration::from_secs(2)).await? {
            return Err("the address could not be typed; nothing was opened".into());
        }
        Ok(())
    }

    /// Goes to `url` in the tab, which is left blank when that fails.
    pub(super) async fn type_address(
        &self,
        tab: &str,
        url: &str,
        wait_mode: &str,
        timeout_ms: u64,
    ) -> Result<(), String> {
        let _one = self.typing.lock().await;
        let found = self.find(tab).await?;
        if found.popup {
            return Err(
                "this popup has no address bar to type in; open a tab with doghot.tabs.new".into(),
            );
        }
        let armed = self
            .link
            .ask("arm", json!({ "tab": tab, "url": url }), ASK)
            .await?;
        let href = armed.as_str().ok_or("invalid address")?;
        if href.len() > LONGEST || !href.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("the address is too long or cannot be typed".into());
        }
        let result = self.enter(tab, href, found, wait_mode, timeout_ms).await;
        if result.is_err() {
            // What was being watched would otherwise go on piling up.
            let _ = self.link.ask("disarm", json!({ "tab": tab }), ASK).await;
        }
        result
    }

    /// The part of `type_address` that happens once the tab is watched.
    async fn enter(
        &self,
        tab: &str,
        href: &str,
        found: Found,
        wait_mode: &str,
        timeout_ms: u64,
    ) -> Result<(), String> {
        // What it saw since `arm` is only whole while the same link lasts.
        let link = self.link.generation();
        self.blank(tab).await?;
        self.link
            .ask("activate", json!({ "tab": tab }), ASK)
            .await?;
        let x = self.raise(found.window).await?;
        let filled = match self.fill_bar(x, href).await {
            Ok(()) => self.link.ask("check", json!({ "tab": tab }), ASK).await,
            Err(error) => Err(error),
        };
        let last = filled.and_then(|_| {
            if self.link.generation() != link {
                return Err("the link with the browser extension was lost".to_owned());
            }
            match self.display.has_keys(x) {
                true => Ok(Value::Null),
                false => Err(AWAY.to_owned()),
            }
        });
        if let Err(error) = last {
            if self.display.has_keys(x) {
                let _ = self.press(&[ESCAPE]).await;
            }
            return Err(format!("{error}; the tab was left blank"));
        }
        // Once, and never again whatever happens next.
        self.press(&[RETURN]).await?;
        let message = json!({ "tab": tab, "wait": wait_mode, "limit": timeout_ms });
        let limit = Duration::from_millis(timeout_ms) + Duration::from_secs(5);
        match self.link.ask("landed", message, limit).await {
            Ok(_) => Ok(()),
            Err(error) if error.starts_with("another address") => {
                let _ = self.blank(tab).await;
                Err(error)
            }
            Err(error) if error.starts_with("navigate timed out") && self.link.browser() != 0 => {
                match hung::end(self.link.browser()).await {
                    // Never pressed again here: the address may have been asked for.
                    true => Err(format!(
                        "{error}; a page that did not respond was closed, try again"
                    )),
                    false => Err(error),
                }
            }
            Err(error) => Err(error),
        }
    }
}
