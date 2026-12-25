//! Chromium without the DevTools protocol: AT-SPI reads the page and X11
//! moves the mouse and types. Experimental; what is missing answers an error.
use super::{
    dialog::{record, OpenDialog},
    Attached, Driver, DriverHandle, Hit, Node, Press, Tab, TabList,
};
use crate::{guard::net::NetPolicy, supervisor::ChromiumConfig};
use atspi::{state, A11y, Dialog, Ref, Window};
use base64::Engine;
use doghot_proto::View;
use doghot_x11::{
    input::Display,
    windows::{forget_keys_window, TopWindow},
};
use serde_json::json;
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::Duration,
};
use tabs::Book;
use tokio::{
    sync::OnceCell,
    time::{sleep, Instant},
};

mod atspi;
mod chooser;
mod launch;
mod page;
mod tabs;

pub(crate) use launch::{args, set_download_dir, SessionBus};

const GONE: &str = "the tab is closed";
const CONTROL: u32 = 0xffe3;
const SHIFT: u32 = 0xffe1;
const RETURN: u32 = 0xff0d;
const ESCAPE: u32 = 0xff1b;
const DELETE: u32 = 0xffff;

struct ComputerDriver {
    session_bus: String,
    a11y: OnceCell<A11y>,
    display: Display,
    display_name: String,
    net: NetPolicy,
    screen: (u32, u32),
    book: Mutex<Book>,
    /// One look at the windows at a time, so an old one never undoes a new one.
    looking: tokio::sync::Mutex<()>,
    /// Set while a person has the control, cleared when an upload starts.
    interrupted: AtomicBool,
}

/// Drives the Chromium started with `args` on `session_bus`.
pub(crate) fn new(cfg: &ChromiumConfig, session_bus: &str) -> Result<DriverHandle, String> {
    forget_keys_window();
    Ok(Arc::new(ComputerDriver {
        session_bus: session_bus.to_owned(),
        a11y: OnceCell::new(),
        display: Display::connect(&cfg.display).map_err(|e| format!("X display: {e:?}"))?,
        display_name: cfg.display.clone(),
        net: NetPolicy::from_env(),
        screen: (cfg.width, cfg.height),
        book: Mutex::default(),
        looking: tokio::sync::Mutex::default(),
        interrupted: AtomicBool::new(false),
    }))
}

fn missing(what: &str) -> String {
    format!("{what} is not available with DOGHOT_DRIVER=computer")
}

/// The address of the site that opened a dialog; empty when it is not known.
fn dialog_address(dialog: &Dialog) -> String {
    match dialog.site() {
        Some(site) if site.contains("://") => site.to_owned(),
        Some(site) if !site.contains(' ') => format!("http://{site}/"),
        _ => String::new(),
    }
}

fn open_dialog(dialog: &Dialog, tab: &str) -> OpenDialog {
    OpenDialog {
        session: tab.to_owned(),
        kind: dialog.kind().to_owned(),
        message: dialog.message.clone(),
    }
}

/// An open dialog takes the keyboard, so whatever is typed could answer it.
fn no_dialog(window: Window) -> Result<Window, String> {
    match &window.script {
        Some(dialog) => Err(open_dialog(dialog, "").note()),
        None => Ok(window),
    }
}

impl ComputerDriver {
    async fn bus(&self) -> Result<&A11y, String> {
        self.a11y
            .get_or_try_init(|| A11y::connect(&self.session_bus))
            .await
    }

    fn book(&self) -> MutexGuard<'_, Book> {
        self.book.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn current(&self) -> String {
        self.book().current.clone()
    }

    /// Reads every window and notes what changed. It touches nothing, so it
    /// can run while a person uses the browser.
    async fn look(&self) -> Result<Vec<Window>, String> {
        let _one = self.looking.lock().await;
        let mut tries = 0;
        let mut windows = loop {
            tries += 1;
            let read = match self.bus().await {
                Ok(bus) => bus.windows().await,
                Err(error) => Err(error),
            };
            let problem = match read {
                Ok(windows) if windows.is_empty() => "no browser window can be read".to_owned(),
                // A window can be read badly for a moment, so look twice
                // before taking a tab for closed.
                Ok(windows) if tries < 2 && self.book().would_lose(&windows) => String::new(),
                Ok(windows) => break windows,
                Err(error) => error,
            };
            if tries >= 3 {
                self.restart_if_lost().await;
                return Err(problem);
            }
            sleep(Duration::from_millis(150)).await;
        };
        for window in &mut windows {
            if let Some(dialog) = &mut window.script {
                // The text of beforeunload is Chromium's own.
                let own = dialog.kind() == "beforeunload";
                let address = dialog_address(dialog);
                if !own && page::check(&self.net, &address).await.is_err() {
                    dialog.message = "[hidden: address not allowed]".into();
                }
            }
        }
        let mut book = self.book();
        book.update(&windows);
        let tab = book.get(&book.current).filter(|page| page.shown);
        let dialog = tab
            .and_then(|page| windows.iter().find(|w| w.frame == page.frame))
            .and_then(|window| window.script.as_ref())
            .map(|dialog| open_dialog(dialog, &book.current));
        let current = book.current.clone();
        drop(book);
        // The chooser goes first: until it closes, nothing else can be used.
        let chooser = self.chooser(&current);
        record(chooser.map(|_| chooser::open_chooser(&current)).or(dialog));
        Ok(windows)
    }

    /// Chromium does not come back to an accessibility bus that ended, so it
    /// has to start again; it then opens the same pages.
    async fn restart_if_lost(&self) {
        let lost = self.a11y.get().and_then(A11y::lost_for);
        if lost.is_some_and(|time| time > Duration::from_secs(6)) {
            eprintln!("doghot: the accessibility bus is gone; closing Chromium to start it again");
            self.close().await;
        }
    }

    /// The window a tab is in and whether the tab is the selected one.
    async fn find(&self, id: &str) -> Result<(Window, bool), String> {
        let windows = self.look().await?;
        let place = {
            let book = self.book();
            book.get(id).map(|page| (page.frame.clone(), page.shown))
        };
        let (frame, shown) = place.ok_or(GONE)?;
        let window = windows.into_iter().find(|w| w.frame == frame);
        Ok((window.ok_or(GONE)?, shown))
    }

    /// The window of a tab, selecting the tab first when another one hides it.
    async fn window(&self, id: &str) -> Result<Window, String> {
        let deadline = Instant::now() + Duration::from_secs(4);
        let mut raised = false;
        loop {
            let (window, shown) = self.find(id).await?;
            if shown {
                if window.page.is_some() || window.script.is_some() {
                    return Ok(window);
                }
                if let (Some(title), None) = (&window.dialog, &window.address_bar) {
                    return Err(format!("a dialog of the browser covers the page: {title}"));
                }
                // Chromium may leave out the page of a window it knows covered.
                if raised {
                    return Ok(window);
                }
                raised = true;
                self.front(id).await?;
                sleep(Duration::from_millis(150)).await;
                continue;
            }
            if let Some(dialog) = &window.script {
                let note = open_dialog(dialog, "").note();
                return Err(format!("another tab covers this one: {note}"));
            }
            if Instant::now() > deadline {
                return Err("the tab could not be selected".into());
            }
            let (tab, young) = {
                let book = self.book();
                let tab = book.get(id).and_then(|page| page.tab.clone());
                // Once hidden, a new tab can no longer say where it went.
                let young = book.pages.iter().any(|page| {
                    page.frame == window.frame
                        && page.shown
                        && page.born.elapsed() < Duration::from_millis(1500)
                        && matches!(page.url.as_str(), "" | "about:blank")
                });
                (tab, young)
            };
            if !young {
                self.front(id).await?;
                self.click(&tab.ok_or(GONE)?).await?;
            }
            sleep(Duration::from_millis(150)).await;
        }
    }

    /// Raises the window of a tab and gives it the keyboard.
    async fn front(&self, id: &str) -> Result<(), String> {
        let frame = self.book().get(id).map(|page| page.frame.clone());
        let window = self.x_window(&frame.ok_or(GONE)?).await?;
        let dialog = super::dialog::open(id).is_some_and(|open| !open.is_chooser());
        if self.display.bring_up(window, dialog) {
            sleep(Duration::from_millis(120)).await;
        }
        Ok(())
    }

    /// Browser windows of the display from bottom to top, dialogs aside.
    fn x_windows(&self) -> Vec<TopWindow> {
        let all = self.display.windows();
        let alone = |w: &&TopWindow| !w.chooser && !all.iter().any(|other| other.id == w.owner);
        all.iter().filter(alone).copied().collect()
    }

    /// The X window of a frame. The titles are written by pages, so only the
    /// place on the screen counts, and it must leave no doubt.
    async fn x_window(&self, frame: &Ref) -> Result<u32, String> {
        let mut windows = self.x_windows();
        let single = {
            let book = self.book();
            let known = book.x_windows.iter().find(|(known, _)| known == frame);
            if let Some((_, id)) = known.filter(|(_, id)| windows.iter().any(|w| w.id == *id)) {
                return Ok(*id);
            }
            windows.retain(|w| !book.x_windows.iter().any(|(_, id)| *id == w.id));
            book.pages.iter().all(|page| page.frame == *frame) && windows.len() == 1
        };
        let id = if single {
            windows[0].id
        } else {
            self.tell_apart(frame, windows).await?
        };
        let mut book = self.book();
        book.x_windows.retain(|(known, _)| known != frame);
        book.x_windows.push((frame.clone(), id));
        Ok(id)
    }

    async fn tell_apart(&self, frame: &Ref, windows: Vec<TopWindow>) -> Result<u32, String> {
        const STEP: i32 = 16;
        let bus = self.bus().await?;
        let area = bus.extents(frame).await?;
        let near = |a: i32, b: i32| (a - b).abs() <= 4;
        let there = |w: &&TopWindow| {
            let (x, y, width, height) = w.area;
            near(x, area.0) && near(y, area.1) && near(width, area.2) && near(height, area.3)
        };
        let mut close: Vec<TopWindow> = windows.iter().filter(there).copied().collect();
        if close.len() == 1 {
            return Ok(close[0].id);
        }
        if close.is_empty() {
            close = windows;
        }
        // Several fit: the one that takes the frame along when moved is it.
        for window in close {
            let (x, y, ..) = window.area;
            self.display.place(window.id, x + STEP, y);
            let mut follows = false;
            for _ in 0..10 {
                sleep(Duration::from_millis(50)).await;
                let now = bus.extents(frame).await.unwrap_or(area);
                follows = now.0 - area.0 >= STEP / 2;
                if follows {
                    break;
                }
            }
            self.display.place(window.id, x, y);
            sleep(Duration::from_millis(100)).await;
            if follows {
                return Ok(window.id);
            }
        }
        Err("the browser window was not found on the screen".into())
    }

    /// Whether the keys go to the window of a tab, by what X says.
    fn has_keyboard(&self, id: &str) -> bool {
        let window = self.known_window(id);
        window.is_some() && self.display.focused_window() == window
    }

    fn known_window(&self, id: &str) -> Option<u32> {
        let book = self.book();
        let frame = &book.get(id)?.frame;
        let known = book.x_windows.iter().find(|(known, _)| known == frame);
        known.map(|(_, window)| *window)
    }

    /// Opens an empty tab, next to the others and never in a popup.
    async fn new_tab(&self, from: &str) -> Result<String, String> {
        self.no_chooser(from)?;
        self.leave_full_screen(from).await?;
        let before: Vec<String> = {
            let book = self.book();
            book.pages.iter().map(|page| page.id.clone()).collect()
        };
        self.front(from).await?;
        self.press(&[CONTROL, u32::from(b't')]).await?;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            sleep(Duration::from_millis(100)).await;
            if self.look().await.is_err() {
                continue;
            }
            let mut book = self.book();
            let new = book.pages.iter_mut().find(|page| {
                page.shown && !page.popup && page.tab.is_some() && !before.contains(&page.id)
            });
            if let Some(page) = new {
                page.opener = None;
                return Ok(page.id.clone());
            }
        }
        Err("the new tab did not open".into())
    }

    /// The address bar of a popup cannot be typed in, so a tab takes its place
    /// and its id, and the popup is closed.
    async fn replace_popup(&self, id: &str) -> Result<(), String> {
        if !self.book().get(id).is_some_and(|page| page.popup) {
            return Ok(());
        }
        let tab = self.new_tab(id).await?;
        self.book().swap(id, &tab);
        self.close_tab(&tab).await
    }

    async fn click(&self, node: &Ref) -> Result<(), String> {
        let (x, y, w, h) = self.bus().await?.extents(node).await?;
        if w <= 0 || h <= 0 {
            return Err("the control is not on the screen".into());
        }
        self.display.move_to(x + w / 2, y + h / 2);
        sleep(Duration::from_millis(50)).await;
        self.display.focus_under_pointer();
        self.display.button(1, true);
        sleep(Duration::from_millis(30)).await;
        self.display.button(1, false);
        Ok(())
    }

    async fn type_text(&self, text: &str) -> Result<(), String> {
        for ch in text.chars() {
            // Latin-1 keysyms equal the character; the rest have an offset.
            let code = u32::from(ch);
            let symbol = if code < 0x100 {
                code
            } else {
                code | 0x0100_0000
            };
            self.press(&[symbol]).await?;
        }
        Ok(())
    }

    /// Waits until `field` holds exactly `text`.
    async fn typed(&self, field: &Ref, text: &str) -> Result<bool, String> {
        let bus = self.bus().await?;
        let deadline = Instant::now() + Duration::from_secs(2);
        while bus.text(field).await? != text {
            if Instant::now() > deadline {
                return Ok(false);
            }
            sleep(Duration::from_millis(50)).await;
        }
        Ok(true)
    }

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

    async fn focused_field(&self, id: &str, x: i32, y: i32) -> Result<Option<Hit>, String> {
        let (window, shown) = self.find(id).await?;
        let window = no_dialog(window)?;
        if !shown || !self.has_keyboard(id) {
            return Ok(None);
        }
        let (page, _) = window.page.ok_or("no web page is visible")?;
        page::focused_field(self.bus().await?, &page, id, (x, y)).await
    }

    /// True when `node` has the focus and nothing says the keys, or the page,
    /// are somewhere else, another window included. Fails with a dialog open.
    async fn gets_keys(&self, id: &str, node: Node) -> Result<bool, String> {
        let (window, shown) = self.find(id).await?;
        let window = no_dialog(window)?;
        let (page, address) = window.page.ok_or("no web page is visible")?;
        let bar = window.address_bar.ok_or("the address bar was not found")?;
        let bus = self.bus().await?;
        // The bar changes at once, the tree only when the new page is read.
        if !shown
            || bus.states(&bar).await?.has(state::FOCUSED)
            || !page::bar_shows(&bus.text(&bar).await?, &address)
        {
            return Ok(false);
        }
        let field = page::sibling(&page, node.id).ok_or("the element is unknown")?;
        let focused = bus.states(&field).await?.has(state::FOCUSED);
        // Last, because a window that opens takes the keys at once.
        Ok(focused && self.has_keyboard(id))
    }

    /// A page in full screen starts at the top of the screen and hides the
    /// address bar. Chromium takes Escape before the page does.
    async fn leave_full_screen(&self, id: &str) -> Result<(), String> {
        for _ in 0..10 {
            let Some((page, _)) = no_dialog(self.window(id).await?)?.page else {
                return Ok(());
            };
            if self.bus().await?.extents(&page).await?.1 > 0 {
                return Ok(());
            }
            self.front(id).await?;
            self.press(&[ESCAPE]).await?;
            sleep(Duration::from_millis(200)).await;
        }
        Err("the page does not leave full screen".into())
    }

    /// Opens `url` from the address bar and waits until its page replaces the
    /// current one.
    async fn go(&self, id: &str, url: &str, limit: Duration) -> Result<Window, String> {
        // A typed space would press the button of a dialog that just opened.
        let url = url.trim().replace(' ', "%20");
        let url = url.as_str();
        if url.is_empty() || url.chars().any(char::is_control) {
            return Err("the address is empty or has control characters".into());
        }
        let deadline = Instant::now() + limit;
        self.leave_full_screen(id).await?;
        let before = no_dialog(self.window(id).await?)?;
        let bar = before.address_bar.ok_or("the address bar was not found")?;
        // A page can keep Ctrl+L to itself, but not once the bar has the focus.
        self.front(id).await?;
        let _ = self.click(&bar).await;
        self.press(&[CONTROL, u32::from(b'l')]).await?;
        sleep(Duration::from_millis(50)).await;
        self.type_text(url).await?;
        // Drops the completion the address bar may have added.
        self.press(&[DELETE]).await?;
        let typed = self.typed(&bar, url).await?;
        // Return and Escape would answer a dialog opened meanwhile.
        no_dialog(self.window(id).await?)?;
        // A window that opened meanwhile has the keys now.
        if !typed || !self.has_keyboard(id) {
            self.front(id).await?;
            let _ = self.press(&[ESCAPE]).await;
            return Err("the address could not be typed; nothing was opened".into());
        }
        self.press(&[RETURN]).await?;
        while Instant::now() < deadline {
            sleep(Duration::from_millis(100)).await;
            // The window can be read badly for a moment while pages change.
            if let Ok(now) = self.window(id).await {
                let now = no_dialog(now)?;
                // A page that is only starting looks blank.
                let started = now.page.as_ref().is_some_and(|(_, address)| {
                    url == "about:blank"
                        || (address != "about:blank" && !address.starts_with("chrome://new"))
                });
                if started && now.page != before.page {
                    return Ok(now);
                }
            }
        }
        Err(format!(
            "navigate timed out after {} ms for {url}; the page did not change \
             (a download does not change it: see doghot.downloads())",
            limit.as_millis()
        ))
    }
}

#[async_trait::async_trait]
impl Driver for ComputerDriver {
    fn needs_point_check(&self) -> bool {
        true
    }

    async fn ready(&self, session: &str) -> Result<(), String> {
        self.no_chooser(session)?;
        self.window(session).await?;
        self.front(session).await
    }

    fn takes_point(&self, session: &str, x: i32, y: i32) -> bool {
        let window = self.known_window(session);
        window.is_some() && self.display.window_at(x, y) == window
    }

    async fn connect(&self, _downloads: &Path) -> Result<Attached, String> {
        let start = Instant::now();
        loop {
            let problem = match self.look().await {
                Ok(windows) => {
                    let complete = windows
                        .iter()
                        .any(|w| !w.tabs.is_empty() || w.script.is_some());
                    let mut book = self.book();
                    let shown = book.pages.iter().filter(|page| page.shown);
                    let first = shown.min_by_key(|page| page.popup);
                    let first = first.map(|page| page.id.clone());
                    // Only popups are left when their opener was closed.
                    let waited = start.elapsed() > Duration::from_secs(10);
                    if let (true, Some(id)) = (complete || waited, first) {
                        book.current.clone_from(&id);
                        return Ok(Attached {
                            tab: id.clone(),
                            session: id,
                        });
                    }
                    "no tab found".to_owned()
                }
                Err(error) => error,
            };
            if start.elapsed() > Duration::from_secs(30) {
                return Err(format!("Chromium cannot be read over AT-SPI: {problem}"));
            }
            sleep(Duration::from_millis(200)).await;
        }
    }

    /// Closes the windows one by one. The oldest with a tab strip goes last,
    /// because the last one is what Chromium opens again.
    async fn close(&self) {
        for chooser in self.display.windows().iter().filter(|w| w.chooser) {
            self.display.ask_to_close(chooser.id);
            sleep(Duration::from_millis(300)).await;
        }
        let mut windows = self.x_windows();
        let popup = |id: u32| {
            let book = self.book();
            let frame = book.x_windows.iter().find(|(_, known)| *known == id);
            frame.is_some_and(|(f, _)| book.pages.iter().any(|p| p.frame == *f && p.popup))
        };
        windows.sort_by_key(|w| (!popup(w.id), std::cmp::Reverse(w.id)));
        for (index, window) in windows.iter().enumerate() {
            if index > 0 {
                sleep(Duration::from_millis(150)).await;
            }
            self.display.focus(window.id);
            sleep(Duration::from_millis(30)).await;
            if let Err(error) = self.press(&[CONTROL, SHIFT, u32::from(b'w')]).await {
                eprintln!("doghot: could not close the browser window: {error}");
            }
        }
    }

    async fn relieve_memory(&self) -> Result<(), String> {
        Err(missing("relieving memory"))
    }

    /// Tabs in the order they were first seen. Nothing is selected or raised.
    async fn tabs(&self) -> Result<TabList, String> {
        let windows = self.look().await?;
        let bus = self.bus().await?;
        for window in &windows {
            let Some((page, url)) = &window.page else {
                continue;
            };
            let title = match page::check(&self.net, url).await {
                Ok(()) => bus.name(page).await.unwrap_or_default(),
                Err(_) => String::new(),
            };
            let mut book = self.book();
            let shown = book
                .pages
                .iter_mut()
                .find(|known| known.shown && known.frame == window.frame && known.url == *url);
            if let Some(known) = shown {
                known.title = title;
            }
        }
        let book = self.book();
        let tabs: Vec<Tab> = book
            .pages
            .iter()
            .map(|page| {
                let current = page.id == book.current;
                let window = windows.iter().find(|w| w.frame == page.frame);
                let script = window.and_then(|w| w.script.as_ref());
                let read = window.is_some_and(|w| w.page.is_some());
                let (url, title) = match script.filter(|_| page.shown) {
                    Some(dialog) => (dialog_address(dialog), String::new()),
                    // Guards decide on the address of the current tab, so an
                    // old one must not pass for it.
                    None if current && !(page.shown && read) => Default::default(),
                    None => (page.url.clone(), page.title.clone()),
                };
                Tab {
                    id: page.id.clone(),
                    url,
                    title,
                    opener: page.opener.clone(),
                    attached: current,
                    page: true,
                }
            })
            .collect();
        let infos: Vec<_> = tabs
            .iter()
            .map(|tab| {
                json!({
                    "targetId": tab.id, "type": "page", "url": tab.url, "title": tab.title,
                    "attached": tab.attached, "openerId": tab.opener,
                })
            })
            .collect();
        let listing = json!({
            "targetInfos": infos,
            "note": "with DOGHOT_DRIVER=computer a tab hidden by another one of its window \
                     has the address and title last seen",
        });
        Ok(TabList { tabs, listing })
    }

    async fn tabs_within(&self, limit: Duration) -> Result<TabList, String> {
        tokio::time::timeout(limit, self.tabs())
            .await
            .map_err(|_| "reading the browser window timed out".to_owned())?
    }

    async fn open_tab(&self, url: &str) -> Result<String, String> {
        let from = {
            let book = self.book();
            let from = book.get(&book.current).or(book.pages.first());
            from.map(|page| page.id.clone())
        };
        let id = self.new_tab(&from.ok_or("no tab found")?).await?;
        if let Err(error) = self.go(&id, url, Duration::from_secs(15)).await {
            // A dialog of the new page is for the agent to answer.
            if self.find(&id).await.is_ok_and(|(w, _)| w.script.is_some()) {
                return Ok(id);
            }
            let _ = self.close_tab(&id).await;
            return Err(error);
        }
        Ok(id)
    }

    async fn activate_tab(&self, id: &str) -> Result<(), String> {
        self.ready(id).await
    }

    async fn close_tab(&self, id: &str) -> Result<(), String> {
        // A page can ask several times.
        for _ in 0..6 {
            self.close_chooser(id).await?;
            match self.find(id).await {
                Err(error) if error == GONE => return Ok(()),
                Err(error) => return Err(error),
                Ok((window, true)) if window.script.is_some() => {
                    let leave = window.script.is_some_and(|d| d.kind() == "beforeunload");
                    let _ = self.answer_dialog(id, leave, None).await;
                    continue;
                }
                Ok((_, true)) => {}
                Ok((_, false)) => {
                    self.window(id).await?;
                }
            }
            self.front(id).await?;
            if !self.has_keyboard(id) {
                continue;
            }
            self.press(&[CONTROL, u32::from(b'w')]).await?;
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                sleep(Duration::from_millis(100)).await;
                match self.find(id).await {
                    Err(error) if error == GONE => return Ok(()),
                    Ok((window, _)) if window.script.is_some() => break,
                    _ => {}
                }
            }
        }
        Err("the tab did not close".into())
    }

    /// Chromium slows hidden tabs down by itself.
    async fn freeze_tab(&self, _id: &str) -> Result<(), String> {
        Ok(())
    }

    async fn attach_tab(&self, id: &str) -> Result<Option<String>, String> {
        let mut book = self.book();
        if book.get(id).is_none() {
            return Err(GONE.into());
        }
        book.current = id.to_owned();
        Ok(Some(id.to_owned()))
    }

    async fn detach(&self, _session: &str) {}

    async fn enable_events(&self, _session: &str) {}

    async fn navigate(
        &self,
        session: &str,
        url: &str,
        wait_mode: &str,
        timeout_ms: u64,
    ) -> Result<u64, String> {
        let start = Instant::now();
        let limit = if timeout_ms == 0 { 15_000 } else { timeout_ms }.clamp(500, 30_000);
        let limit = Duration::from_millis(limit);
        no_dialog(self.window(session).await?)?;
        self.replace_popup(session).await?;
        // Opening the same address again would look like nothing happened.
        let same = |other: &str| other.trim_end_matches('/') == url.trim().trim_end_matches('/');
        let current = self.window(session).await?.page;
        if current.is_some_and(|(_, address)| same(&address)) && !same("about:blank") {
            self.go(session, "about:blank", limit).await?;
        }
        let window = self.go(session, url, limit).await?;
        let Some((page, address)) = window.page else {
            return Err("no web page is visible".into());
        };
        if address.starts_with("chrome-error:") {
            return Err(format!("navigate failed for {url}"));
        }
        if wait_mode != "none" {
            let bus = self.bus().await?;
            while start.elapsed() < limit
                && bus.states(&page).await.is_ok_and(|s| s.has(state::BUSY))
            {
                no_dialog(self.window(session).await?)?;
                sleep(Duration::from_millis(100)).await;
            }
            sleep(Duration::from_millis(150)).await;
            no_dialog(self.window(session).await?)?;
        }
        Ok(start.elapsed().as_millis() as u64)
    }

    async fn show_blank(&self, session: &str) -> Result<(), String> {
        let mut attempts = 5;
        loop {
            self.close_chooser(session).await?;
            if let Some(dialog) = self.window(session).await?.script {
                // The page is being thrown away, so leaving it is fine. Any
                // other dialog is dismissed, which never agrees to anything.
                let leave = dialog.kind() == "beforeunload";
                self.answer_dialog(session, leave, None).await?;
            }
            let gone = match self.replace_popup(session).await {
                Ok(()) => {
                    self.go(session, "about:blank", Duration::from_secs(5))
                        .await
                }
                Err(error) => Err(error),
            };
            attempts -= 1;
            let asked = self
                .window(session)
                .await
                .is_ok_and(|now| now.script.is_some());
            if gone.is_ok() || attempts == 0 || !asked {
                return gone.map(|_| ());
            }
        }
    }

    async fn bring_to_front(&self, session: &str) {
        let _ = self.front(session).await;
    }

    async fn capture(
        &self,
        session: &str,
        view_id: u64,
        ids: &mut doghot_view::IdMap,
        full_page: bool,
    ) -> Result<View, String> {
        let bus = self.bus().await?;
        for _ in 0..3 {
            let window = no_dialog(self.window(session).await?)?;
            let (net, screen) = (&self.net, self.screen);
            let read = page::capture(bus, net, screen, window, view_id, ids, full_page);
            if let Some(view) = read.await? {
                return Ok(view);
            }
        }
        Err("the page kept changing address while it was read; try again".into())
    }

    /// Only the page, without the toolbar. Frames with a blocked address are
    /// painted over, like their text is left out of a view.
    async fn screenshot(&self, session: &str) -> Result<String, String> {
        let bus = self.bus().await?;
        let screen = (0, 0, self.screen.0 as i32, self.screen.1 as i32);
        for _ in 0..3 {
            let window = no_dialog(self.window(session).await?)?;
            let (page, _) = window.page.ok_or("no web page is visible")?;
            let before = page::blocked_areas(bus, &self.net, &page).await?;
            self.front(session).await?;
            // A window that was covered has to be drawn again.
            sleep(Duration::from_millis(150)).await;
            let area = page::clamp(bus.extents(&page).await?, screen);
            let (x, y, width, height) = area;
            if width == 0 || height == 0 {
                return Err("the page is not on the screen".into());
            }
            let mut pixels = self
                .display
                .pixels(x as i16, y as i16, width as u16, height as u16)
                .map_err(|e| format!("screenshot: {e:?}"))?;
            // Whatever moved or opened meanwhile could be in the picture.
            let now = no_dialog(self.window(session).await?)?.page;
            self.no_chooser(session)?;
            let above = [(x, y), (x + width - 1, y + height - 1)];
            if now.map(|(now, _)| now) != Some(page.clone())
                || page::blocked_areas(bus, &self.net, &page).await? != before
                || !above.iter().all(|(x, y)| self.takes_point(session, *x, *y))
            {
                continue;
            }
            for hidden in before.1 {
                page::paint_over(&mut pixels, area, hidden);
            }
            let jpeg = doghot_x11::jpeg::encode(&pixels, width as u16, height as u16, 65)
                .ok_or("the picture could not be encoded")?;
            return Ok(base64::engine::general_purpose::STANDARD.encode(jpeg));
        }
        Err("the page kept changing while its picture was taken; try again".into())
    }

    async fn check_keys(&self) -> Result<(), String> {
        let id = self.current();
        let bar = self.window(&id).await?.address_bar;
        self.front(&id).await?;
        let Some(bar) = bar else {
            return Ok(());
        };
        if self.bus().await?.states(&bar).await?.has(state::FOCUSED) {
            return Err("the address bar has the keyboard; click the page first".into());
        }
        Ok(())
    }

    async fn above_page(&self, session: &str, x: i32, y: i32) -> bool {
        // The X server moves a point off the screen to its edge, where
        // something else would be clicked.
        let screen = (0, 0, self.screen.0 as i32, self.screen.1 as i32);
        if !page::contains(screen, (x, y)) {
            return true;
        }
        // Unknown counts as outside, where nothing is clicked.
        let (Ok(bus), Ok(window)) = (self.bus().await, self.window(session).await) else {
            return true;
        };
        let (Some((page, _)), Ok(())) = (window.page, self.front(session).await) else {
            return true;
        };
        !bus.extents(&page)
            .await
            .is_ok_and(|area| page::contains(area, (x, y)))
    }

    /// Only the field that has the focus, because that is where keys go.
    async fn hit(&self, session: &str, x: i32, y: i32) -> Option<Hit> {
        let deadline = Instant::now() + Duration::from_secs(2);
        // The tree learns about a click a moment later.
        while Instant::now() < deadline {
            if let Ok(Some(hit)) = self.focused_field(session, x, y).await {
                return Some(hit);
            }
            sleep(Duration::from_millis(100)).await;
        }
        None
    }

    async fn names_under(&self, session: &str, x: i32, y: i32) -> Result<String, String> {
        for _ in 0..3 {
            let window = no_dialog(self.window(session).await?)?;
            let (page, address) = window.page.ok_or("no web page is visible")?;
            let bus = self.bus().await?;
            if let Some(names) = page::names_at(bus, &self.net, &page, &address, (x, y)).await? {
                return Ok(names.join(" | "));
            }
        }
        Err("the page kept changing address while it was read; nothing was clicked".into())
    }

    async fn key_target(&self, session: &str, press: Press) -> Result<Option<String>, String> {
        let window = no_dialog(self.window(session).await?)?;
        let (page, _) = window.page.ok_or("no web page is visible")?;
        page::key_target(self.bus().await?, &page, press).await
    }

    async fn is_focused(&self, session: &str, node: Node) -> bool {
        self.gets_keys(session, node).await.unwrap_or(false)
    }

    async fn file_inputs(&self, session: &str) -> Result<Vec<Node>, String> {
        let window = no_dialog(self.window(session).await?)?;
        let (page, _) = window.page.ok_or("no web page is visible")?;
        page::file_inputs(self.bus().await?, &self.net, &page).await
    }

    fn uses_file_chooser(&self) -> bool {
        true
    }

    async fn choose_file(&self, session: &str, file: &Path) -> Result<(), String> {
        self.choose(session, file).await
    }

    async fn dismiss_file_chooser(&self, session: &str) -> Result<(), String> {
        self.close_chooser(session).await?;
        // Forgets the one that was recorded.
        self.look().await.map(|_| ())
    }

    fn deny_file_choosers(&self) {
        self.interrupted.store(true, Ordering::Release);
        for chooser in self.display.windows().iter().filter(|w| w.chooser) {
            self.display.ask_to_close(chooser.id);
        }
    }

    async fn point_of(&self, session: &str, node: Node) -> Result<(i32, i32), String> {
        let (page, _) = self
            .window(session)
            .await?
            .page
            .ok_or("no web page is visible")?;
        let element = page::sibling(&page, node.id).ok_or("the element is unknown")?;
        let (x, y, width, height) = self.bus().await?.extents(&element).await?;
        Ok((x + width / 2, y + height / 2))
    }

    async fn set_file(&self, _session: &str, _node: Node, _file: &Path) -> Result<(), String> {
        Err(missing("setting a file without the file chooser"))
    }

    /// Nothing to watch: every look at the window records its dialog.
    fn watch_dialogs(&self, _session: &str) {}

    async fn answer_dialog(
        &self,
        session: &str,
        accept: bool,
        text: Option<&str>,
    ) -> Result<(), String> {
        if self.chooser(session).is_some() {
            if accept {
                return Err(chooser::open_chooser(session).note());
            }
            return self.dismiss_file_chooser(session).await;
        }
        let open = self.window(session).await?.script;
        let node = open.ok_or("no JavaScript dialog is open")?.node;
        // Chromium ignores clicks on a dialog that only just opened.
        sleep(Duration::from_millis(600)).await;
        let same = |window: Window| window.script.filter(|dialog| dialog.node == node);
        let dialog = same(self.window(session).await?)
            .ok_or("the dialog changed; read it again before answering")?;
        let button = dialog
            .button(accept)
            .ok_or("the dialog has no button for that answer; it is still open")?;
        self.front(session).await?;
        if let (true, Some(text), Some(field)) = (accept, text, &dialog.field) {
            if text.chars().any(char::is_control) {
                return Err("the text has control characters; the dialog is still open".into());
            }
            self.click(field).await?;
            self.press(&[CONTROL, u32::from(b'a')]).await?;
            self.press(&[DELETE]).await?;
            self.type_text(text).await?;
            if !self.typed(field, text).await? {
                return Err("the text could not be typed; the dialog is still open".into());
            }
        }
        self.click(button).await?;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            sleep(Duration::from_millis(100)).await;
            // Its answer can also close the window.
            let closed = match self.find(session).await {
                Ok((now, _)) => same(now).is_none(),
                Err(error) => error == GONE,
            };
            if closed {
                return Ok(());
            }
        }
        Err("the dialog did not close; it is still open".into())
    }
}
