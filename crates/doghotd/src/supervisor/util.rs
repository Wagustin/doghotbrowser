use std::os::fd::RawFd;

pub(super) fn cdp_pipes() -> std::io::Result<((RawFd, RawFd), (RawFd, RawFd))> {
    let mut incoming = [-1; 2];
    let mut outgoing = [-1; 2];
    // SAFETY: arrays have space for the two descriptors returned by pipe(2).
    if unsafe { libc::pipe(incoming.as_mut_ptr()) } == -1 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: clean up first pipe if the second fails.
    if unsafe { libc::pipe(outgoing.as_mut_ptr()) } == -1 {
        let error = std::io::Error::last_os_error();
        unsafe {
            libc::close(incoming[0]);
            libc::close(incoming[1]);
        }
        return Err(error);
    }
    Ok(((incoming[0], incoming[1]), (outgoing[0], outgoing[1])))
}

pub(super) fn profile_writable(path: &std::path::Path) -> bool {
    let probe = path.join(".doghot-write-check");
    if std::fs::write(&probe, []).is_err() {
        return false;
    }
    std::fs::remove_file(probe).is_ok()
}
