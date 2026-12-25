//! The file chooser of the system. Only `choose` ever types in it: it shows
//! every file of the machine, and the agent may only use the upload dir.
use super::{ComputerDriver, CONTROL, DELETE, ESCAPE};
use crate::driver::dialog::OpenDialog;
use std::{
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::time::{sleep, Instant};

const ALT: u32 = 0xffe9;
const END: u32 = 0xff57;
const NOT_OPENED: &str = "the click opened no file chooser; nothing was uploaded. The target \
                          must be the button, label or input that asks for the file";
const INTERRUPTED: &str = "a person took the control during the upload; read the page to see \
                           whether a file was attached";
const APPEARS_WITHIN: Duration = Duration::from_secs(6);

pub(super) fn open_chooser(tab: &str) -> OpenDialog {
    OpenDialog {
        session: tab.to_owned(),
        kind: OpenDialog::CHOOSER.to_owned(),
        message: String::new(),
    }
}

/// Chromium titles it "Open File" or "Open Files"; choosers of folders and
/// those that save have other titles.
fn opens_files(title: &str) -> bool {
    title.starts_with("Open File")
}

/// Puts `file` alone in a new directory of `root`, so that no completion of
/// the chooser can pick another one. It stays there, because the page may read
/// it much later; those older than a day are removed.
fn stage(root: &Path, file: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(root)?;
    for old in std::fs::read_dir(root)?.flatten() {
        let made = old.metadata().and_then(|m| m.modified()).ok();
        let age = made.and_then(|made| made.elapsed().ok());
        if age.is_some_and(|age| age > Duration::from_secs(24 * 3600)) {
            let _ = std::fs::remove_dir_all(old.path());
        }
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.unwrap_or_default();
    let alone = root.join(format!("{:09}{}", now.subsec_nanos(), now.as_secs()));
    std::fs::create_dir(&alone)?;
    let staged = alone.join(file.file_name().unwrap_or_default());
    if std::fs::hard_link(file, &staged).is_err() {
        std::fs::copy(file, &staged)?;
    }
    if !std::fs::symlink_metadata(&staged)?.is_file() {
        return Err(std::io::Error::other("not a regular file"));
    }
    Ok(staged)
}

impl ComputerDriver {
    /// The chooser that blocks the window of a tab. One whose window is not
    /// known counts for every tab.
    pub(super) fn chooser(&self, tab: &str) -> Option<u32> {
        let windows = self.display.windows();
        let choosers = windows.iter().filter(|w| w.chooser);
        let book = self.book();
        let mine = book.get(tab).map(|page| &page.frame);
        let of_another = |owner: u32| {
            let known = book.x_windows.iter().find(|(_, window)| *window == owner);
            known.is_some_and(|(frame, _)| Some(frame) != mine)
        };
        let mut choosers = choosers.filter(|w| !of_another(w.owner));
        choosers.next_back().map(|w| w.id)
    }

    pub(super) fn no_chooser(&self, tab: &str) -> Result<(), String> {
        match self.chooser(tab) {
            Some(_) => Err(open_chooser(tab).note()),
            None => Ok(()),
        }
    }

    async fn chooser_closes(&self, id: u32, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        while self.display.windows().iter().any(|w| w.id == id) {
            if Instant::now() > deadline {
                return false;
            }
            sleep(Duration::from_millis(50)).await;
        }
        true
    }

    /// Closes the choosers of a tab without choosing anything.
    pub(super) async fn close_chooser(&self, tab: &str) -> Result<(), String> {
        for _ in 0..4 {
            let Some(id) = self.chooser(tab) else {
                return Ok(());
            };
            self.display.ask_to_close(id);
            if self.chooser_closes(id, Duration::from_millis(1500)).await {
                continue;
            }
            self.display.give_keys(id);
            let _ = self.press(&[ESCAPE]).await;
            self.chooser_closes(id, Duration::from_millis(500)).await;
        }
        self.no_chooser(tab)
            .map_err(|_| "the file chooser does not close".into())
    }

    /// Picks `file` in the chooser that a click just opened. On any problem
    /// the chooser is closed and nothing is attached.
    pub(super) async fn choose(&self, tab: &str, file: &Path) -> Result<(), String> {
        self.interrupted.store(false, Ordering::Release);
        let deadline = Instant::now() + APPEARS_WITHIN;
        let id = loop {
            if let Some(id) = self.chooser(tab) {
                break id;
            }
            if Instant::now() > deadline {
                return Err(NOT_OPENED.into());
            }
            sleep(Duration::from_millis(100)).await;
        };
        let chosen = match stage(&crate::service::browser::staging_dir(), file) {
            Ok(staged) => self.choose_in(id, &staged).await,
            Err(error) => Err(format!("the file cannot be prepared: {error}")),
        };
        if let Err(problem) = chosen {
            let closed = match self.close_chooser(tab).await {
                Ok(()) => "the file chooser was closed".to_owned(),
                Err(error) => error,
            };
            let _ = self.front(tab).await;
            return Err(format!("{problem}; nothing was uploaded and {closed}"));
        }
        self.front(tab).await?;
        // A person may have closed the chooser, or chosen something else.
        if self.interrupted.load(Ordering::Acquire) {
            return Err(INTERRUPTED.into());
        }
        Ok(())
    }

    async fn choose_in(&self, id: u32, file: &Path) -> Result<(), String> {
        let title = self.display.title(id);
        if !opens_files(&title) {
            return Err(format!("the page asks for something else: {title:?}"));
        }
        let path = file.to_str().filter(|p| !p.chars().any(char::is_control));
        let path = path.ok_or("the name of the file cannot be typed")?;
        // It takes no keys until it is drawn.
        sleep(Duration::from_millis(500)).await;
        let mut seen = None;
        for attempt in 0..4 {
            self.display.give_keys(id);
            sleep(Duration::from_millis(100)).await;
            if attempt > 0 {
                self.press(&[CONTROL, u32::from(b'a')]).await?;
            }
            // The first slash opens the field for a path.
            self.type_text("/").await?;
            sleep(Duration::from_millis(300)).await;
            self.type_text(&path[1..]).await?;
            sleep(Duration::from_millis(300)).await;
            // Drops the completion that may follow what was typed.
            self.press(&[DELETE]).await?;
            seen = self.field_text().await?;
            if seen.as_deref() != Some(path) {
                continue;
            }
            // Closes the list of completions, which would take the next keys.
            self.press(&[END]).await?;
            sleep(Duration::from_millis(400)).await;
            if !self.display.has_keys(id) {
                return Err("the file chooser lost the keyboard".into());
            }
            // The Open button. Return would press Cancel, which looks the same
            // from here.
            self.press(&[ALT, u32::from(b'o')]).await?;
            if self.chooser_closes(id, Duration::from_secs(3)).await {
                return Ok(());
            }
        }
        // Not what was read: it may be the name of another file.
        eprintln!("doghot: the file chooser shows {seen:?} instead of {path:?}");
        Err("the file could not be chosen".into())
    }

    /// Everything the focused field holds.
    async fn field_text(&self) -> Result<Option<String>, String> {
        self.display.clear_selection();
        self.press(&[CONTROL, u32::from(b'a')]).await?;
        sleep(Duration::from_millis(100)).await;
        let display = self.display_name.clone();
        tokio::task::spawn_blocking(move || doghot_x11::capture::selected_text(&display))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("reading the file chooser: {e:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::{opens_files, stage};

    #[test]
    fn a_staged_file_is_alone_and_keeps_its_name() {
        let root = std::env::temp_dir().join(format!("doghot-stage-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("Año 1.txt");
        std::fs::write(&file, "abc").unwrap();
        std::fs::write(root.join("Año 1.txt.bak"), "d").unwrap();
        let staged = stage(&root.join("staged"), &file).unwrap();
        assert_eq!(staged.file_name().unwrap(), "Año 1.txt");
        assert_eq!(std::fs::read(&staged).unwrap(), b"abc");
        assert_eq!(staged.parent().unwrap().read_dir().unwrap().count(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_choosers_that_open_files_are_used() {
        assert!(opens_files("Open File") && opens_files("Open Files"));
        for title in ["", "Select Folder to Upload", "Save File"] {
            assert!(!opens_files(title));
        }
    }
}
