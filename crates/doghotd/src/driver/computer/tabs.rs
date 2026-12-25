//! Which tabs are open in which windows. Chromium only describes the selected
//! tab of each window, so what was last seen of the others is kept here.
use super::atspi::{Ref, Window};
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::time::Instant;

/// Never repeated, not even by the driver of a later Chromium.
static NEXT: AtomicU64 = AtomicU64::new(1);

pub(super) struct Page {
    pub id: String,
    pub frame: Ref,
    /// Its place in the tab strip; popups have none.
    pub tab: Option<Ref>,
    pub url: String,
    /// Only written after checking `url`.
    pub title: String,
    pub opener: Option<String>,
    pub popup: bool,
    /// Selected in its window.
    pub shown: bool,
    pub born: Instant,
}

#[derive(Default)]
pub(super) struct Book {
    pub pages: Vec<Page>,
    /// The tab the agent works in.
    pub current: String,
    /// The X window of each frame, once it is proved.
    pub x_windows: Vec<(Ref, u32)>,
}

impl Book {
    pub fn get(&self, id: &str) -> Option<&Page> {
        self.pages.iter().find(|page| page.id == id)
    }

    /// True when a tab is missing, which can also be a tree half read.
    pub fn would_lose(&self, windows: &[Window]) -> bool {
        self.pages.iter().any(|page| !is_open(page, windows))
    }

    pub fn update(&mut self, windows: &[Window]) {
        self.pages.retain(|page| is_open(page, windows));
        self.x_windows
            .retain(|(frame, _)| windows.iter().any(|w| w.frame == *frame));
        for window in windows {
            self.update_window(window);
        }
    }

    fn update_window(&mut self, window: &Window) {
        let known = self.pages.iter().any(|page| page.frame == window.frame);
        if window.tabs.is_empty() && !known {
            self.add(window, None, true);
        }
        for (tab, selected) in &window.tabs {
            let same = |page: &&mut Page| {
                page.frame == window.frame && page.tab.as_ref().is_none_or(|known| known == tab)
            };
            match self.pages.iter_mut().find(same) {
                Some(page) => page.tab = Some(tab.clone()),
                None => self.add(window, Some(tab.clone()), *selected),
            }
        }
        let selected = window.tabs.iter().find(|(_, selected)| *selected);
        // A dialog hides the controls that tell a popup from other windows.
        let complete = window.script.is_none() && window.address_bar.is_some();
        for page in &mut self.pages {
            if page.frame != window.frame {
                continue;
            }
            if let Some((tab, _)) = selected {
                page.shown = page.tab.as_ref() == Some(tab);
            }
            if complete {
                page.popup = window.popup;
            }
            if let (true, Some((_, address))) = (page.shown, &window.page) {
                // Until its window is raised, a page moved from another one
                // looks blank; what was last seen says more.
                let behind = page.id != self.current && !page.url.is_empty();
                if page.url != *address && !(behind && address == "about:blank") {
                    page.url.clone_from(address);
                    page.title.clear();
                }
            }
        }
    }

    fn add(&mut self, window: &Window, tab: Option<Ref>, shown: bool) {
        // Who opened it is not known; what the agent was using is the best guess.
        let opener = self.get(&self.current).map(|page| page.id.clone());
        self.pages.push(Page {
            id: format!("tab-{}", NEXT.fetch_add(1, Ordering::Relaxed)),
            frame: window.frame.clone(),
            tab,
            url: String::new(),
            title: String::new(),
            opener,
            popup: window.popup,
            shown,
            born: Instant::now(),
        });
    }

    /// Makes `id` name the tab `other` names now, and the other way round.
    pub fn swap(&mut self, id: &str, other: &str) {
        let opener = self.get(id).and_then(|page| page.opener.clone());
        for page in &mut self.pages {
            if page.id == id {
                page.id = other.to_owned();
                page.opener = None;
            } else if page.id == other {
                page.id = id.to_owned();
                page.opener.clone_from(&opener);
            }
        }
    }
}

fn is_open(page: &Page, windows: &[Window]) -> bool {
    windows
        .iter()
        .filter(|window| window.frame == page.frame)
        .any(|window| match &page.tab {
            // An open dialog leaves the strip out of the tree.
            Some(tab) if !window.tabs.is_empty() => window.tabs.iter().any(|(t, _)| t == tab),
            _ => true,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::ObjectPath;

    fn node(path: &'static str) -> Ref {
        (":1".into(), ObjectPath::try_from(path).unwrap().into())
    }

    fn window(frame: &'static str, tabs: &[(&'static str, bool)], address: Option<&str>) -> Window {
        Window {
            frame: node(frame),
            page: address.map(|address| (node("/page"), address.to_owned())),
            tabs: tabs.iter().map(|(tab, on)| (node(tab), *on)).collect(),
            address_bar: Some(node("/bar")),
            popup: tabs.is_empty(),
            dialog: None,
            script: None,
        }
    }

    fn ids(book: &Book) -> Vec<String> {
        book.pages.iter().map(|page| page.id.clone()).collect()
    }

    #[test]
    fn a_popup_is_a_tab_that_remembers_where_it_came_from() {
        let mut book = Book::default();
        let main = || window("/main", &[("/t1", true)], Some("http://a.test/"));
        book.update(&[main()]);
        let first = ids(&book)[0].clone();
        assert_eq!(book.pages[0].opener, None);
        book.current.clone_from(&first);
        book.update(&[main(), window("/popup", &[], Some("http://b.test/"))]);
        let popup = &book.pages[1];
        assert!(popup.popup && popup.shown && !book.pages[0].popup);
        assert_eq!(popup.opener.as_deref(), Some(first.as_str()));
        assert_eq!(popup.url, "http://b.test/");
        assert!(book.would_lose(&[main()]));
        book.update(&[main()]);
        assert_eq!(ids(&book), [first]);
    }

    #[test]
    fn a_hidden_tab_keeps_what_was_last_seen() {
        let mut book = Book::default();
        book.update(&[window("/main", &[("/t1", true)], Some("http://a.test/"))]);
        let two = &[("/t1", false), ("/t2", true)];
        book.update(&[window("/main", two, Some("http://b.test/"))]);
        assert!(!book.pages[0].shown && book.pages[1].shown);
        assert_eq!(book.pages[0].url, "http://a.test/");
        assert_eq!(book.pages[1].url, "http://b.test/");
        // Without a strip, as behind a dialog, nothing is taken for closed.
        let hidden = window("/main", &[], None);
        assert!(!book.would_lose(std::slice::from_ref(&hidden)));
        book.update(&[hidden]);
        assert!(book.pages.len() == 2 && book.pages[1].shown);
    }

    #[test]
    fn swapped_tabs_trade_their_ids() {
        let mut book = Book::default();
        book.update(&[window("/main", &[("/t1", true), ("/t2", false)], None)]);
        let before = ids(&book);
        book.swap(&before[0], &before[1]);
        assert_eq!(ids(&book), [before[1].clone(), before[0].clone()]);
    }
}
