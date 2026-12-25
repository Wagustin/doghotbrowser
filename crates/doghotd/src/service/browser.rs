use crate::driver::DriverHandle;

#[derive(Clone, Debug, serde::Serialize)]
pub(crate) struct ParkedTab {
    pub title: String,
    pub url: String,
}

pub(crate) struct Live {
    pub driver: DriverHandle,
    pub session: String,
    pub target_id: String,
    /// New with every browser and every change of tab; see `next_tab_mark`.
    pub tab_mark: u64,
    pub pid: u32,
    pub parked: Vec<ParkedTab>,
}

/// A number never given before in this process.
pub(crate) fn next_tab_mark() -> u64 {
    static MARK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    MARK.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub(crate) type BrowserHandle = std::sync::Arc<tokio::sync::RwLock<Live>>;

static STATE_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Defaults live under the state dir: it exists and is writable in every
/// deployment, while `/data` itself is root-owned in the image.
fn file_dir(var: &str, leaf: &str) -> std::path::PathBuf {
    std::env::var(var)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            STATE_DIR
                .get()
                .cloned()
                .unwrap_or_else(|| std::path::PathBuf::from("/data/state"))
                .join(leaf)
        })
}

/// Directory downloads land in; the `downloads` tool lists it too.
pub(crate) fn download_dir() -> std::path::PathBuf {
    file_dir("DOGHOT_DOWNLOAD_DIR", "downloads")
}

/// Root for files the `upload` tool may attach.
pub(crate) fn upload_dir() -> std::path::PathBuf {
    file_dir("DOGHOT_UPLOAD_DIR", "uploads")
}

/// Where the computer driver puts each file it attaches, alone in a directory.
pub(crate) fn staging_dir() -> std::path::PathBuf {
    state_dir().join("attached")
}

pub(crate) fn state_dir() -> std::path::PathBuf {
    let state = STATE_DIR.get().cloned();
    state.unwrap_or_else(|| std::path::PathBuf::from("/data/state"))
}

/// Records the state dir and creates the upload and download dirs.
pub(crate) fn init_file_dirs(state_dir: &std::path::Path) {
    let _ = STATE_DIR.set(state_dir.to_path_buf());
    for dir in [upload_dir(), download_dir()] {
        if let Err(error) = std::fs::create_dir_all(&dir) {
            eprintln!("doghot: cannot create {}: {error}", dir.display());
        }
    }
}

pub(crate) async fn attach(driver: DriverHandle, pid: u32) -> Result<Live, String> {
    let first = driver.connect(&download_dir()).await?;
    Ok(Live {
        driver,
        session: first.session,
        target_id: first.tab,
        tab_mark: next_tab_mark(),
        pid,
        parked: Vec::new(),
    })
}
