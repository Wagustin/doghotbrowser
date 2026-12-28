pub(super) use super::keyboard::{clear_focused, type_text};
use super::{
    target::{lookup_element, next_seed, parse_id, parse_xy},
    view::ViewCache,
};
use crate::driver::{DriverHandle, Press};
use crate::guard::{
    approval::Shown,
    permit::{Aim, Drop, Gesture, Subject},
};
use doghot_human::{mouse_path_with_pace, scroll_plan_with_pace, Pace, Point};
use serde_json::Value;
use std::{sync::Arc, time::Duration};
pub(super) async fn resolve_target(
    target: &str,
    driver: &DriverHandle,
    session: &str,
    cache: &ViewCache,
) -> Result<(i32, i32, f32, String), String> {
    if let Some((x, y)) = parse_xy(target)? {
        return Ok((x, y, 24.0, format!("({x},{y})")));
    }
    let id = parse_id(target)?;
    if let Some(view) = cache.get().await {
        if let Some(found) = lookup_element(&view, id) {
            return Ok(found);
        }
    }
    let view = cache.capture(driver, session).await?;
    cache.store(view.clone()).await;
    lookup_element(&view, id).ok_or_else(|| "element not found in current view".into())
}
/// The target as the agent named it, and whether a point is still inside it.
pub(super) async fn named(
    target: &str,
    held: Option<(i32, i32)>,
    cache: &ViewCache,
) -> Result<(Aim, bool), String> {
    if let Some((x, y)) = parse_xy(target)? {
        return Ok((Aim::Point(x, y), held == Some((x, y))));
    }
    let id = parse_id(target)?;
    let inside = match (held, cache.get().await) {
        (Some((x, y)), Some(view)) => view.elements.iter().any(|e| {
            let at = |start: i32, size: u32, p: i32| p > start && p - start < size as i32;
            e.id == id && at(e.rect.x, e.rect.width, x) && at(e.rect.y, e.rect.height, y)
        }),
        _ => false,
    };
    Ok((Aim::Element(id), inside))
}
pub(super) async fn move_pointer(
    display: &Arc<doghot_x11::input::Display>,
    x: i32,
    y: i32,
    target_w: f32,
    pace: Pace,
) {
    let (sx, sy) = display.pointer();
    let path = mouse_path_with_pace(
        Point {
            x: sx as f32,
            y: sy as f32,
        },
        Point {
            x: x as f32,
            y: y as f32,
        },
        target_w.max(8.0),
        next_seed(),
        pace,
    );
    let start = tokio::time::Instant::now();
    for p in path {
        let target = start + Duration::from_millis(p.t_ms as u64);
        if tokio::time::Instant::now() < target {
            tokio::time::sleep_until(target).await;
        }
        display.move_to(p.x as i32, p.y as i32);
    }
}
pub(super) async fn click_or_drag(
    ctx: &super::ActionCtx<'_>,
    name: &str,
    args: &Value,
) -> Result<String, String> {
    let (driver, session, display, cache, guard, pace) = (
        ctx.driver,
        ctx.session,
        ctx.display,
        ctx.cache,
        ctx.guard,
        ctx.pace,
    );
    let key = if name == "drag" { "from" } else { "target" };
    let target = args[key]
        .as_str()
        .ok_or("target must be a view id or x,y")?;
    let (mut x, mut y, target_w, mut label) =
        resolve_target(target, driver, session, cache).await?;
    let raw = parse_xy(target)?.is_some();
    let button = if args["button"] == "right" { 3 } else { 1 };
    let count = args["count"].as_u64().unwrap_or(1).clamp(1, 3);
    let mut drop_at = None;
    let mut to = None;
    if name == "drag" {
        let target = args["to"].as_str().ok_or("to is required")?;
        let (tx, ty, tw, _) = resolve_target(target, driver, session, cache).await?;
        to = Some(target);
        drop_at = Some((tx, ty, tw));
    }
    // With a person far away the action does not wait for them: it is asked
    // about, returns, and is repeated once they have answered.
    let mut gesture = None;
    // Without a PIN the agent could sign in with its own link and say yes.
    if name != "move" && guard.viewer.config().is_some() && guard.viewer.can_approve() {
        let drag = name == "drag";
        let asked = Gesture {
            what: String::new(),
            action: if drag { "drag" } else { "click" },
            button: if drag { 1 } else { button },
            count: if drag { 1 } else { count },
            from: named(target, None, cache).await?.0,
            to: match to {
                Some(target) => Some(named(target, None, cache).await?.0),
                None => None,
            },
        };
        // Elements are not clicked at a fixed spot: take the one asked about,
        // as long as the element is still there.
        let tab = ctx.browser.read().await.tab_mark;
        guard.approvals.keep_only(tab, &asked);
        if let Some((point, drop_point)) = guard.approvals.asked_points(tab, &asked) {
            if named(target, Some(point), cache).await?.1 {
                (x, y) = point;
            }
            if let (Some(at), Some(target), Some(held)) = (&mut drop_at, to, drop_point) {
                if named(target, Some(held), cache).await?.1 {
                    (at.0, at.1) = held;
                }
            }
        }
        gesture = Some(asked);
    }
    // Raw coordinates above the viewport would operate the address bar.
    if (raw || driver.needs_point_check()) && driver.above_page(session, x, y).await {
        return Err("target is outside the web page (browser toolbar)".into());
    }
    if name == "move" {
        move_pointer(display, x, y, target_w, pace).await;
        return Ok(format!("moved to {label} at ({x},{y})"));
    }
    // Everything slow comes before the check of the click point.
    if let Some((tx, ty, _)) = drop_at {
        if driver.needs_point_check() && driver.above_page(session, tx, ty).await {
            return Err("to is outside the web page (browser toolbar)".into());
        }
    }
    let drop_point = drop_at.map(|(tx, ty, _)| (tx, ty));
    let (found, approved) = aim(ctx, &label, (x, y), target_w, gesture, drop_point, false).await?;
    if raw {
        let named = match &found {
            Some((_, names)) => Some(names.clone()).filter(|names| !names.is_empty()),
            None => driver.label_at(session, x, y).await,
        };
        label = named.unwrap_or(label);
    }
    // What a person was asked about may not be there after this.
    guard.approvals.void();
    if let Some((tx, ty, tw)) = drop_at {
        let grab_ms = args["hold_ms"].as_u64().unwrap_or(45).min(1000);
        display.button(1, true);
        tokio::time::sleep(Duration::from_millis(grab_ms)).await;
        move_pointer(display, tx, ty, tw, pace).await;
        tokio::time::sleep(Duration::from_millis(30)).await;
        display.button(1, false);
        return Ok(format!("dragged ({x},{y}) -> ({tx},{ty})"));
    }
    let hold = Duration::from_millis(pace.click_hold_ms());
    for index in 0..count {
        if index > 0 {
            tokio::time::sleep(hold).await;
            // The first click may have opened a window here, or changed what is.
            if !driver.takes_point(session, x, y) {
                break;
            }
            // The approval was for this load, even if the next one looks alike.
            if let Some((load, node)) = &approved {
                let reloaded = match load {
                    Some(load) => driver.document(session, x, y).await?.as_ref() != Some(load),
                    None => false,
                };
                if reloaded || driver.hit(session, x, y).await.map(|h| h.node.id()) != *node {
                    return Err(format!(
                        "clicked {index} of {count} times; the page changed after it"
                    ));
                }
            }
            if let Some(found) = &found {
                let now = under_point(ctx, (x, y)).await?;
                if now != *found && guard.approvals.needs_click_approval(&now.0, &now.1) {
                    return Err(format!(
                        "clicked {index} of {count} times; what is there now needs approval"
                    ));
                }
            }
        }
        display.button(button, true);
        tokio::time::sleep(hold).await;
        display.button(button, false);
    }
    Ok(format!("clicked {label} at ({x},{y})"))
}
/// Time for the page to react to the mouse, and for the tree to show it.
const SETTLE: Duration = Duration::from_millis(150);

/// Names that cannot be read only matter when some rule looks at them.
fn required<T: Default>(ctx: &super::ActionCtx<'_>, names: Result<T, String>) -> Result<T, String> {
    if ctx.driver.needs_point_check() || ctx.guard.approvals.matches_names() {
        names
    } else {
        Ok(names.unwrap_or_default())
    }
}
/// The site and the names of what a click at the point would reach right now.
async fn under_point(
    ctx: &super::ActionCtx<'_>,
    (x, y): (i32, i32),
) -> Result<(String, String), String> {
    let origin = active_origin(ctx.driver, ctx.browser, ctx.guard).await?;
    let names = ctx.driver.names_under(ctx.session, x, y).await;
    Ok((origin, required(ctx, names)?))
}
/// The load of the document and the element a person approved, where known.
type Approved = (Option<String>, Option<i64>);
/// The element that would get a press at the point.
async fn node_at(ctx: &super::ActionCtx<'_>, (x, y): (i32, i32)) -> Result<i64, String> {
    let hit = ctx.driver.hit(ctx.session, x, y).await;
    let hit = hit.ok_or("what is under the pointer cannot be checked; nothing was clicked")?;
    Ok(hit.node.id())
}
/// What the person is asked: the thing pressed comes first, so that a long
/// name elsewhere cannot push it out of sight.
async fn describe(
    ctx: &super::ActionCtx<'_>,
    subject: &Subject,
    how: &str,
    pressed: Option<String>,
    picture: bool,
) -> Shown {
    let (driver, session, scrub) = (ctx.driver, ctx.session, &ctx.guard.scrub);
    let label = |(x, y): (i32, i32)| async move {
        let found = driver.label_at(session, x, y).await;
        found.unwrap_or_else(|| "an unnamed element".into())
    };
    // Each part is cut on its own, so that none can push another out.
    let cut = |text: String, most: usize| {
        let text = scrub.scrub(&text);
        match text.char_indices().nth(most) {
            Some((end, _)) => format!("{}…", &text[..end]),
            None => text,
        }
    };
    let how = cut(how.to_owned(), 60);
    let pressed = match pressed {
        Some(pressed) => pressed,
        None => label(subject.point).await,
    };
    let pressed = cut(pressed, 80);
    let (to, onto) = match &subject.drop {
        Some(to) => {
            let onto = match to.names.is_empty() {
                true => "an unnamed element".to_owned(),
                false => cut(to.names.clone(), 120),
            };
            (
                format!(" to {}", cut(label(to.point).await, 80)),
                format!(" | onto {onto}"),
            )
        }
        None => Default::default(),
    };
    let detail = format!(
        "{how} {pressed}{to} | {}{onto}",
        cut(subject.names.clone(), 120)
    );
    let address: Vec<&str> = subject
        .document
        .lines()
        .filter_map(|line| Some(line.split_once(' ')?.1))
        .collect();
    let mut points = vec![subject.point];
    points.extend(subject.drop.as_ref().map(|to| to.point));
    Shown {
        detail,
        address: scrub.scrub(&address.join(" in frame ")),
        picture: match picture {
            true => driver.picture(session, &points).await,
            false => None,
        },
    }
}
/// How a click or a drag is called.
fn headline(subject: &Subject) -> String {
    let gesture = &subject.gesture;
    match (&subject.drop, gesture.button, gesture.count) {
        _ if gesture.action == "secrets.fill" => format!("Fill {} on", gesture.what),
        (Some(_), _, _) => "Drag".into(),
        (None, 3, _) => "Right click".into(),
        (None, _, 1) => "Click".into(),
        (None, _, count) => format!("Click {count} times"),
    }
}
/// True when a person can be asked and answer after the action has returned.
/// Without a PIN the agent could sign in with its own link and say yes.
pub(super) fn remote(ctx: &super::ActionCtx<'_>) -> bool {
    let viewer = &ctx.guard.viewer;
    viewer.config().is_some() && viewer.can_approve() && ctx.driver.can_defer()
}
/// Whether both ends are what `subject` says they are.
async fn still(ctx: &super::ActionCtx<'_>, subject: &Subject) -> Result<bool, String> {
    let mut ends = vec![(
        subject.point,
        &subject.document,
        subject.node,
        &subject.names,
    )];
    if let Some(to) = &subject.drop {
        ends.push((to.point, &to.document, to.node, &to.names));
    }
    for ((x, y), document, node, names) in ends {
        if ctx.driver.document(ctx.session, x, y).await?.as_ref() != Some(document)
            || node_at(ctx, (x, y)).await? != node
            || under_point(ctx, (x, y)).await?.1 != *names
        {
            return Ok(false);
        }
    }
    Ok(true)
}
/// Puts the mouse on the point, ready to press. With approvals on it then looks
/// at what is there, because a page can change after it was read or when the
/// mouse arrives, asks a person if needed and returns what was found.
///
/// With `deferred`, the gesture, it never waits for that person: it fails until
/// they have approved. `drop_point` is where a drag ends, which the rules look
/// at like the start.
///
/// `must_ask` asks even when no rule does.
///
/// When approval was needed it also returns the load of the document, if it
/// was asked from afar, and the element that was approved.
pub(super) async fn aim(
    ctx: &super::ActionCtx<'_>,
    label: &str,
    (x, y): (i32, i32),
    target_w: f32,
    deferred: Option<Gesture>,
    drop_point: Option<(i32, i32)>,
    must_ask: bool,
) -> Result<(Option<(String, String)>, Option<Approved>), String> {
    let (driver, display, guard) = (ctx.driver, ctx.display, ctx.guard);
    let arrive = || async {
        move_pointer(display, x, y, target_w, ctx.pace).await;
        // The path is rounded; the point that is checked must be the one pressed.
        display.move_to(x, y);
        // The screen stops the pointer at its edge.
        if display.pointer() != (x, y) {
            return Err(format!(
                "the target ({x},{y}) is outside the screen; scroll to it first"
            ));
        }
        if !driver.takes_point(ctx.session, x, y) {
            return Err("another browser window covers the target; nothing was clicked".to_owned());
        }
        display.focus_under_pointer();
        Ok(())
    };
    arrive().await?;
    if !guard.approvals.is_configured() && !must_ask {
        return Ok((None, None));
    }
    tokio::time::sleep(SETTLE).await;
    let found = under_point(ctx, (x, y)).await?;
    let drop_found = match drop_point {
        Some(point) => Some(under_point(ctx, point).await?),
        None => None,
    };
    let detail = format!("{label} | {}", found.1);
    let mut permit = None;
    let mut approved = None;
    let guarded = guard.approvals.needs_click_approval(&found.0, &detail)
        || drop_found
            .as_ref()
            .is_some_and(|(site, names)| guard.approvals.needs_click_approval(site, names));
    if must_ask || guarded {
        // Both ends of a drag must be in documents that can be told apart.
        let loads = match &deferred {
            Some(_) => {
                let from = driver.document(ctx.session, x, y).await?;
                let to = match drop_point {
                    Some((tx, ty)) => Some(driver.document(ctx.session, tx, ty).await?),
                    None => None,
                };
                match (from, to) {
                    (Some(from), None) => Some((from, None)),
                    (Some(from), Some(Some(to))) => Some((from, Some(to))),
                    _ => None,
                }
            }
            None => None,
        };
        if let (Some(gesture), Some((load, drop_load))) = (deferred, loads) {
            let subject = Subject {
                tab: ctx.browser.read().await.tab_mark,
                document: load,
                gesture,
                point: (x, y),
                node: node_at(ctx, (x, y)).await?,
                drop: match drop_point.zip(drop_load) {
                    Some((point, document)) => Some(Drop {
                        point,
                        node: node_at(ctx, point).await?,
                        document,
                        names: under_point(ctx, point).await?.1,
                    }),
                    None => None,
                },
                origin: found.0.clone(),
                names: found.1.clone(),
                value: String::new(),
            };
            // The same question keeps what was first shown for it.
            let new = guard.approvals.is_new(&subject);
            let shown = describe(ctx, &subject, &headline(&subject), None, new).await;
            // Reading it took a while: ask only if it still is what was read.
            if new && !still(ctx, &subject).await? {
                return Err("the page changed; nothing was clicked, try again".into());
            }
            let again = "repeat exactly the same call, with nothing else before it";
            guard.approvals.ask(&subject, shown, again)?;
            permit = Some(subject);
        } else if must_ask {
            // Its own question was to be this one: never put another in its place.
            return Err("the page changed; nothing was clicked, try again".into());
        } else {
            // What is under the point can include a filled secret shown as text.
            let shown = match &drop_found {
                // Both ends must fit in what the person is shown.
                Some((_, onto)) => {
                    let short = |text: &str| text.chars().take(50).collect::<String>();
                    format!("drag {} onto {}", short(&detail), short(onto))
                }
                None => detail.clone(),
            };
            let shown = guard.scrub.scrub(&shown);
            guard.approvals.request("click", &found.0, &shown).await?;
            // The person may have used the mouse, and the page may navigate or
            // re-render while they decide.
            arrive().await?;
            tokio::time::sleep(SETTLE).await;
            let drop_now = match drop_point {
                Some(point) => Some(under_point(ctx, point).await?),
                None => None,
            };
            if under_point(ctx, (x, y)).await? != found || drop_now != drop_found {
                return Err("page changed while approval was pending; nothing was clicked".into());
            }
            let node = driver.hit(ctx.session, x, y).await.map(|h| h.node.id());
            approved = Some((None, node));
        }
    }
    if display.pointer() != (x, y) {
        return Err("the mouse was moved away; nothing was clicked".into());
    }
    // Spent last, once nothing else can stop the click.
    if let Some(subject) = permit {
        if !guard.approvals.spend(&subject) {
            return Err("the approval ran out; nothing was clicked".into());
        }
        approved = Some((Some(subject.document), Some(subject.node)));
    }
    Ok((Some(found), approved))
}
async fn active_origin(
    driver: &DriverHandle,
    browser: &crate::service::browser::BrowserHandle,
    guard: &crate::guard::Guard,
) -> Result<String, String> {
    let (target_id, session) = {
        let live = browser.read().await;
        (live.target_id.clone(), live.session.clone())
    };
    let tabs = driver.tabs().await;
    let strict = guard.approvals.is_configured();
    if let (true, Err(error)) = (strict, &tabs) {
        return Err(error.clone());
    }
    let url = tabs
        .ok()
        .and_then(|tabs| tabs.get(&target_id).map(|tab| tab.url.clone()))
        .unwrap_or_default();
    if strict {
        // The address is then the one of the dialog, maybe of a frame.
        if let Some(dialog) = crate::driver::dialog::open(&session) {
            return Err(dialog.note());
        }
        if url.is_empty() {
            return Err("the address of the page is unknown; nothing was done".into());
        }
    }
    Ok(crate::vault::canonical_origin(&url).unwrap_or_else(|| "unknown".into()))
}
/// Address bar, new tab or window, closing and developer tools shortcuts.
pub(super) fn reaches_browser_ui(symbols: &[u32]) -> bool {
    let has = |wanted: &[u32]| symbols.iter().any(|s| wanted.contains(s));
    let ctrl = has(&[0xffe3, 0xffe4]);
    let alt = has(&[0xffe9, 0xffea]);
    let shift = has(&[0xffe1, 0xffe2]);
    let letter = |set: &str| {
        symbols
            .iter()
            .any(|&s| char::from_u32(s).is_some_and(|c| set.contains(c.to_ascii_lowercase())))
    };
    // F6 focuses the address bar and F12 opens developer tools.
    has(&[0xffc3, 0xffc9])
        || ((ctrl || alt) && has(&[0xffc1]))
        || (alt && letter("d"))
        || (ctrl && letter("ltnwq"))
        || (ctrl && shift && letter("ijc"))
}
pub(super) async fn scroll(
    display: &Arc<doghot_x11::input::Display>,
    pace: Pace,
    args: &Value,
) -> String {
    let dx = args["dx"].as_i64().unwrap_or(0) as i32;
    let dy = args["dy"].as_i64().unwrap_or(0) as i32;
    let start = tokio::time::Instant::now();
    let mut elapsed = 0_u64;
    for step in scroll_plan_with_pace(dy, next_seed(), pace) {
        display.scroll(dx, step.delta);
        elapsed += step.delay_ms as u64;
        let target = start + Duration::from_millis(elapsed);
        if tokio::time::Instant::now() < target {
            tokio::time::sleep_until(target).await;
        }
    }
    let (px, py) = display.pointer();
    format!("scrolled {dx},{dy} at ({px},{py})")
}
/// Types into the focused element. A line break submits forms like Enter and a
/// space presses a focused button, so both may need approval. Asked from afar,
/// it stops before the key that needs it and says what is left to type.
pub(super) async fn type_checked(
    ctx: &super::ActionCtx<'_>,
    args: &Value,
) -> Result<String, String> {
    let (display, pace, gate) = (ctx.display, ctx.pace, &ctx.guard.approvals);
    let text = args["text"].as_str().ok_or("text is required")?;
    let wpm = args["wpm"].as_u64().map(|w| w as u32);
    let clear = args["clear"].as_bool().unwrap_or(false);
    let enter = Some(Press::Enter);
    let remote = remote(ctx) && gate.is_configured();
    let gesture = |rest: &str, clear: bool| Gesture {
        action: "type",
        button: 0,
        count: 1,
        from: Aim::Focus,
        to: None,
        what: format!("{clear}:{rest}"),
    };
    let mut approved = Answers::default();
    if remote {
        // What a person would see and approve must be what gets sent.
        if clear && text.starts_with(['\n', '\r']) {
            return Err("clear the field and press Enter in two separate calls".into());
        }
        gate.keep_only(ctx.browser.read().await.tab_mark, &gesture(text, clear));
    } else if text.contains(['\n', '\r']) {
        if approve_activation(ctx, "type", "submit Enter", enter, &mut approved, None).await? {
            approved.ahead = approved.given.last().cloned();
        }
    } else if text.contains(' ') {
        let space = Some(Press::Space);
        if approve_activation(ctx, "type", "type with Space", space, &mut approved, None).await? {
            approved.ahead = approved.given.last().cloned();
        }
    }
    ctx.driver.check_keys().await?;
    if clear && !remote {
        clear_focused(display, pace).await?;
    }
    let pieces = if gate.is_configured() {
        keystroke_pieces(text)
    } else {
        vec![text]
    };
    let (mut count, mut sent) = (0, 0);
    if remote && clear && text.is_empty() {
        gate.void();
        clear_focused(display, pace).await?;
    }
    let mut pieces: std::collections::VecDeque<&str> = pieces.into();
    let mut index = 0;
    while let Some(mut piece) = pieces.pop_front() {
        let breaks = piece.starts_with(['\n', '\r']);
        // Inside a text of several lines, where Enter would have to be approved,
        // the line is broken without pressing it. The last one is still Enter.
        if breaks && !pieces.is_empty() && soft_break(ctx).await? {
            // "\r\n" is one break.
            if !(piece == "\r" && pieces.front() == Some(&"\n")) {
                if remote {
                    if clear && index == 0 {
                        clear_focused(display, pace).await?;
                    }
                    gate.void();
                }
                ctx.driver.insert_newline(ctx.session).await?;
            }
            count += 1;
            sent += piece.len();
            index += 1;
            continue;
        }
        // A tab moved the focus, or the page may have changed while typing.
        if (index > 0 || remote) && (breaks || piece.contains(' ')) {
            let (detail, press, how) = if breaks {
                ("submit Enter", enter, "Press Enter on".to_owned())
            } else {
                let how = format!("Type {piece:?} on");
                ("type with Space", Some(Press::Space), how)
            };
            let how = match clear && index == 0 {
                true => format!("Clear the field, then {how}"),
                false => how,
            };
            let later = remote.then(|| {
                let rest = &text[sent..];
                let again = match index {
                    0 if clear => "call doghot.type again with the same text and clear: true; \
                                   a fill or a click before it drops the approval"
                        .to_owned(),
                    0 => "call doghot.type again with the same text; a fill or a click \
                          before it drops the approval"
                        .to_owned(),
                    _ => format!(
                        "call doghot.type with only what is left of your text after its \
                         first {count} characters, {}, without clear; a fill or a click \
                         before it drops the approval",
                        Value::from(rest)
                    ),
                };
                Later {
                    gesture: gesture(rest, clear && index == 0),
                    how,
                    again,
                }
            });
            approve_activation(ctx, "type", detail, press, &mut approved, later)
                .await
                .map_err(|error| match count {
                    0 => error,
                    _ => format!("{error} But the first {count} characters are already typed."),
                })?;
        }
        // A first piece that presses is what was asked about before typing.
        let presses_as_asked = match text.contains(['\n', '\r']) {
            true => breaks,
            false => piece.contains(' '),
        };
        if index == 0 && presses_as_asked {
            approved.ahead = None;
        }
        if remote {
            if clear && index == 0 {
                clear_focused(display, pace).await?;
            }
            gate.void();
        }
        // A field can move the focus on by itself, and a space would then press
        // what got it: look before each one, and check again if it moved.
        let chunks = space_chunks(piece);
        if gate.is_configured() && chunks.len() > 1 {
            if let Some(focus) = ctx.driver.focused(ctx.session).await.ok().flatten() {
                let mut at = 0;
                for (nth, chunk) in chunks.into_iter().enumerate() {
                    if nth > 0 && !ctx.driver.is_focused(ctx.session, focus.element()).await {
                        pieces.push_front(&piece[at..]);
                        break;
                    }
                    count += type_text(display, chunk, pace, wpm).await?;
                    sent += chunk.len();
                    at += chunk.len();
                }
                piece = "";
            }
        }
        count += type_text(display, piece, pace, wpm).await?;
        sent += piece.len();
        index += 1;
    }
    let (px, py) = display.pointer();
    Ok(format!("typed {count} chars | pointer=({px},{py})"))
}
/// True when the keyboard is in a field of several lines and pressing Enter
/// there would need a person.
async fn soft_break(ctx: &super::ActionCtx<'_>) -> Result<bool, String> {
    let gate = &ctx.guard.approvals;
    if !gate.is_configured() || !ctx.driver.multiline(ctx.session).await {
        return Ok(false);
    }
    let origin = active_origin(ctx.driver, ctx.browser, ctx.guard).await?;
    let names = ctx.driver.key_target(ctx.session, Press::Enter).await;
    Ok(match required(ctx, names)? {
        Some(names) => gate.needs_click_approval(&origin, &format!("submit Enter | {names}")),
        None => false,
    })
}
/// The text cut before every space but a leading one.
fn space_chunks(piece: &str) -> Vec<&str> {
    let mut chunks = Vec::new();
    let mut start = 0;
    for (at, _) in piece.match_indices(' ').filter(|(at, _)| *at > 0) {
        chunks.push(&piece[start..at]);
        start = at;
    }
    chunks.push(&piece[start..]);
    chunks
}
/// Every line break is a piece of its own and every tab ends one, so that the
/// focus is looked at again before anything that could press it.
fn keystroke_pieces(text: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut start = 0;
    for (at, c) in text.char_indices() {
        let line_break = matches!(c, '\n' | '\r');
        if line_break && at > start {
            pieces.push(&text[start..at]);
            start = at;
        }
        if line_break || c == '\t' {
            pieces.push(&text[start..=at]);
            start = at + 1;
        }
    }
    if start < text.len() {
        pieces.push(&text[start..]);
    }
    pieces
}
/// The character of an Alt combination, which is how an access key is pressed.
pub(super) fn access_key(symbols: &[u32]) -> Option<char> {
    let alt = symbols.iter().any(|s| matches!(s, 0xffe9 | 0xffea));
    let typed = symbols.iter().filter(|s| (0x21..0x7f).contains(*s));
    typed
        .copied()
        .next_back()
        .and_then(char::from_u32)
        .filter(|_| alt)
}

/// Return, keypad Enter and Space activate the focused control; Ctrl, Alt and
/// Meta combinations reach access keys.
pub(super) fn combo_activates(symbols: &[u32]) -> bool {
    symbols.iter().any(|&s| {
        matches!(
            s,
            0xff0d | 0xff8d | 0x20 | 0xffe3 | 0xffe4 | 0xffe9 | 0xffea | 0xffeb | 0xffec
        )
    })
}

/// What Enter or Space, if the combination has one, does to the focused element.
pub(super) fn press_of(symbols: &[u32]) -> Option<Press> {
    if symbols.iter().any(|s| matches!(s, 0xff0d | 0xff8d)) {
        Some(Press::Enter)
    } else {
        symbols.contains(&0x20).then_some(Press::Space)
    }
}

/// What a person has said yes to during one action.
#[derive(Default)]
pub(super) struct Answers {
    /// Site and detail of each answer.
    given: Vec<(String, String)>,
    /// One asked before typing, for a press that has not been made yet.
    ahead: Option<(String, String)>,
}

/// How to ask about a key from afar: what it would be spent on, what the
/// person reads and what the agent is told to call again.
pub(super) struct Later {
    pub gesture: Gesture,
    pub how: String,
    pub again: String,
}

/// What a key would act on right now, with the name of the focused element.
/// `None` when it is in a frame of another site, which cannot be told apart from
/// something else later. Fails when there is nothing to show.
async fn at_focus(
    ctx: &super::ActionCtx<'_>,
    gesture: &Gesture,
    press: Option<Press>,
) -> Result<Option<(Subject, String)>, String> {
    let (driver, session) = (ctx.driver, ctx.session);
    let Some(focus) = driver.focused(session).await? else {
        return Ok(None);
    };
    let (x, y) = focus.point;
    let Some(document) = driver.document(session, x, y).await? else {
        return Ok(None);
    };
    let names = match press {
        Some(press) => required(ctx, driver.key_target(session, press).await)?,
        None => None,
    };
    let subject = Subject {
        tab: ctx.browser.read().await.tab_mark,
        document,
        gesture: gesture.clone(),
        point: focus.point,
        node: focus.node,
        drop: None,
        origin: active_origin(driver, ctx.browser, ctx.guard).await?,
        names: names.unwrap_or_default(),
        value: focus.value,
    };
    Ok(Some((subject, focus.label)))
}

/// Asks a person when the site, the action or what the key would press now
/// needs it. A key that only types goes on under an answer already given; one
/// that presses something is asked, unless it is the press asked ahead. False when the key only
/// types text in the focused field, or approvals are off.
///
/// With `later` it never waits: it fails until they have approved, and then
/// spends the approval.
pub(super) async fn approve_activation(
    ctx: &super::ActionCtx<'_>,
    action: &str,
    detail: &str,
    press: Option<Press>,
    approved: &mut Answers,
    later: Option<Later>,
) -> Result<bool, String> {
    let gate = &ctx.guard.approvals;
    if !gate.is_configured() {
        return Ok(false);
    }
    let look = || async {
        let origin = active_origin(ctx.driver, ctx.browser, ctx.guard).await?;
        let pressed = match press {
            Some(press) => required(ctx, ctx.driver.key_target(ctx.session, press).await)?,
            None => None,
        };
        Ok::<_, String>((origin, pressed))
    };
    if press.is_some() {
        tokio::time::sleep(SETTLE).await;
    }
    let found = look().await?;
    let acts = found.1.is_some();
    let detail = match &found.1 {
        Some(names) if !names.is_empty() => format!("{detail} | {names}"),
        _ => detail.to_owned(),
    };
    let wanted = (found.0.clone(), detail);
    let answered = match acts {
        true => approved.ahead.take_if(|ahead| *ahead == wanted).is_some(),
        false => approved.given.contains(&wanted),
    };
    if !gate.needs_click_approval(&wanted.0, &wanted.1) || answered {
        return Ok(acts);
    }
    if let Some(later) = later {
        if let Some((subject, label)) = at_focus(ctx, &later.gesture, press).await? {
            // The same question keeps what was first shown for it.
            let new = gate.is_new(&subject);
            let shown = describe(ctx, &subject, &later.how, Some(label), new).await;
            if new {
                let now = at_focus(ctx, &later.gesture, press).await?;
                if now.is_none_or(|(now, _)| now != subject) {
                    return Err("the page changed; nothing was sent, try again".into());
                }
            }
            gate.ask(&subject, shown, &later.again)?;
            ctx.driver.check_keys().await?;
            // Spent last, once nothing else can stop the key.
            if !gate.spend(&subject) {
                return Err("the approval ran out; nothing was sent".into());
            }
            approved.given.push(wanted);
            return Ok(acts);
        }
    }
    let shown = ctx.guard.scrub.scrub(&wanted.1);
    gate.request(action, &wanted.0, &shown).await?;
    if look().await? != found {
        return Err("page changed while approval was pending; nothing was sent".into());
    }
    approved.given.push(wanted);
    Ok(acts)
}

#[cfg(test)]
mod activation_tests {
    use super::{combo_activates, keystroke_pieces, space_chunks};

    #[test]
    fn text_is_cut_before_spaces_on_whole_characters() {
        assert_eq!(space_chunks("¿Qué tal?"), ["¿Qué", " tal?"]);
        assert_eq!(space_chunks("é"), ["é"]);
        assert_eq!(space_chunks(" ñ  日本 🙂"), [" ñ", " ", " 日本", " 🙂"]);
    }

    #[test]
    fn every_line_break_starts_a_piece() {
        assert_eq!(keystroke_pieces("ñ a\nb\n"), ["ñ a", "\n", "b", "\n"]);
        assert_eq!(keystroke_pieces("x\t a\t\n\r"), ["x\t", " a\t", "\n", "\r"]);
    }

    #[test]
    fn browser_ui_shortcuts_are_recognised() {
        let reaches =
            |combo| super::reaches_browser_ui(&doghot_x11::keys::parse_combo(combo).unwrap());
        for combo in [
            "ctrl+l",
            "alt+d",
            "ctrl+t",
            "ctrl+w",
            "ctrl+shift+j",
            "F12",
            "F6",
            "ctrl+F4",
        ] {
            assert!(reaches(combo), "{combo}");
        }
        for combo in [
            "ctrl+a",
            "ctrl+c",
            "ctrl+u",
            "F4",
            "ctrl+k",
            "ctrl+Return",
            "alt+Left",
            "Tab",
        ] {
            assert!(!reaches(combo), "{combo}");
        }
    }

    #[test]
    fn activating_combos_are_recognised() {
        let parse = |c| doghot_x11::keys::parse_combo(c).unwrap();
        for combo in ["space", "alt+p", "Return", "ctrl+Return"] {
            assert!(combo_activates(&parse(combo)), "{combo}");
        }
        for combo in ["Tab", "Down"] {
            assert!(!combo_activates(&parse(combo)), "{combo}");
        }
    }
}
