//! A page stuck in a loop keeps its process, and Chromium then gives that same
//! process to the next page of the site. A person would close the page that
//! does not respond; this ends its process.
use crate::meminfo::{collect_tree, is_renderer};
use std::time::Duration;

/// The processor ticks used so far and the start time, which tells two
/// processes of the same number apart.
fn usage(pid: i32) -> Option<(u64, u64)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parse(&stat)
}

fn parse(stat: &str) -> Option<(u64, u64)> {
    let (_, rest) = stat.rsplit_once(')')?;
    let field: Vec<&str> = rest.split_whitespace().collect();
    let number = |at: usize| field.get(at)?.parse::<u64>().ok();
    Some((number(11)? + number(12)?, number(19)?))
}

fn of_a_page(pid: i32) -> bool {
    let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    is_renderer(pid) && !String::from_utf8_lossy(&cmdline).contains("--extension-process")
}

/// Ends the page processes of `browser` that take a whole core. True if any did.
pub(super) async fn end(browser: u32) -> bool {
    let watched = Duration::from_secs(2);
    let before: Vec<(i32, (u64, u64))> = collect_tree(browser as i32)
        .into_iter()
        .filter(|pid| of_a_page(*pid))
        .filter_map(|pid| Some((pid, usage(pid)?)))
        .collect();
    tokio::time::sleep(watched).await;
    // SAFETY: reading a constant of the system.
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as u64;
    let busy = hz * watched.as_secs() * 9 / 10;
    let mut ended = false;
    for (pid, (ticks, started)) in before {
        let Some((now, same)) = usage(pid) else {
            continue;
        };
        if same == started && now.saturating_sub(ticks) >= busy {
            eprintln!("doghot: ending a page process that did not respond");
            // SAFETY: a process of our Chromium, checked to be the same one.
            ended |= unsafe { libc::kill(pid, libc::SIGKILL) } == 0;
        }
    }
    ended
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_a_process_does_not_shift_the_fields() {
        let stat = "7 (a) b) R 1 7 7 0 -1 0 0 0 0 0 30 12 0 0 20 0 1 0 555 0 0";
        assert_eq!(parse(stat), Some((42, 555)));
    }
}
