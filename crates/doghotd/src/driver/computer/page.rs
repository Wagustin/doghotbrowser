//! Reads the visible page. Every document, frames included, must have an
//! allowed address before and after its text is read.
use super::atspi::{all, role, state, A11y, Extents, Ref, States, Window};
use crate::{
    driver::{Hit, Node, Press},
    guard::net::NetPolicy,
};
use doghot_proto::{Element, Rect, RestState, State, TextBlock, View};
use std::collections::HashSet;

const MAX_NODES: usize = 2_000;
const MAX_CHARS: usize = 2_000;
const READ: &[u32] = &[
    role::CHECK_BOX,
    role::COMBO_BOX,
    role::MENU_ITEM,
    role::PAGE_TAB,
    role::PASSWORD_TEXT,
    role::PUSH_BUTTON,
    role::RADIO_BUTTON,
    role::SLIDER,
    role::SPIN_BUTTON,
    role::TOGGLE_BUTTON,
    role::ENTRY,
    role::HEADING,
    role::LINK,
    role::STATIC,
];

struct Item {
    key: Option<i64>,
    role: u32,
    name: String,
    rect: Extents,
    states: States,
    value: Option<String>,
}

fn role_name(role: u32) -> Option<&'static str> {
    Some(match role {
        role::CHECK_BOX => "checkbox",
        role::COMBO_BOX => "combobox",
        role::MENU_ITEM => "menuitem",
        role::PAGE_TAB => "tab",
        role::PASSWORD_TEXT | role::ENTRY => "textbox",
        role::PUSH_BUTTON | role::TOGGLE_BUTTON => "button",
        role::RADIO_BUTTON => "radio",
        role::SLIDER => "slider",
        role::SPIN_BUTTON => "spinbutton",
        role::HEADING => "heading",
        role::LINK => "link",
        _ => return None,
    })
}

fn clip(text: &str) -> String {
    match text.char_indices().nth(MAX_CHARS) {
        Some((end, _)) => format!("{}...[truncated]", &text[..end]),
        None => text.to_owned(),
    }
}

fn inside(inner: Extents, outer: Extents) -> bool {
    inner.0 >= outer.0
        && inner.1 >= outer.1
        && inner.0 + inner.2 <= outer.0 + outer.2
        && inner.1 + inner.3 <= outer.1 + outer.3
}

pub(super) fn contains(area: Extents, (x, y): (i32, i32)) -> bool {
    x >= area.0 && y >= area.1 && x < area.0 + area.2 && y < area.1 + area.3
}

fn overlaps(a: Extents, b: Extents) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

/// Chromium numbers its elements at the end of their path.
fn key(node: &Ref) -> Option<i64> {
    node.1.as_str().rsplit('/').next()?.parse().ok()
}

/// The element with that number in the browser `node` belongs to.
pub(super) fn sibling(node: &Ref, key: i64) -> Option<Ref> {
    let (parent, _) = node.1.as_str().rsplit_once('/')?;
    let path = zbus::zvariant::ObjectPath::try_from(format!("{parent}/{key}")).ok()?;
    Some((node.0.clone(), path.into()))
}

/// Whether the text of the address bar is about the host of `address`. It
/// hides the scheme and `www.`; anything else that differs counts as another.
pub(super) fn bar_shows(bar: &str, address: &str) -> bool {
    let host = |text: &str| {
        let text = text.trim().to_ascii_lowercase();
        let text = text.split_once("://").map_or(&*text, |(_, rest)| rest);
        let host = text.split(['/', '?', '#']).next().unwrap_or_default();
        host.strip_prefix("www.").unwrap_or(host).to_owned()
    };
    let shown = host(bar);
    !shown.is_empty() && shown == host(address)
}

/// The text field under a point that has the focus. Its frame is only the tab
/// when the page itself, not a document inside it, holds the field.
pub(super) async fn focused_field(
    bus: &A11y,
    page: &Ref,
    tab: &str,
    point: (i32, i32),
) -> Result<Option<Hit>, String> {
    const FIELDS: &[u32] = &[
        role::COMBO_BOX,
        role::ENTRY,
        role::PASSWORD_TEXT,
        role::SPIN_BUTTON,
    ];
    let fields = bus.descendants(page, FIELDS, 0).await?;
    let states = all(fields.iter().map(|field| bus.states(field)).collect()).await;
    for (field, states) in fields.iter().zip(states) {
        // A field that went away meanwhile gets no keys.
        let Ok(states) = states else { continue };
        if !states.has(state::FOCUSED) || !contains(bus.extents(field).await?, point) {
            continue;
        }
        let (role, mut found) = tokio::try_join!(bus.role(field), bus.attributes(field))?;
        let kind = match role {
            role::PASSWORD_TEXT => "password".to_owned(),
            _ => found.remove("text-input-type").unwrap_or_default(),
        };
        let mut attributes = vec!["type".to_owned(), kind];
        let fixed = !states.has(state::EDITABLE) || states.has(state::READ_ONLY);
        for (on, name) in [
            (!states.has(state::SENSITIVE), "disabled"),
            (fixed, "readonly"),
        ] {
            if on {
                attributes.extend([name.to_owned(), String::new()]);
            }
        }
        let document = bus.document_of(field).await?;
        let Some(id) = key(field) else { continue };
        return Ok(Some(Hit {
            node: Node { key: "", id },
            frame: if document == *page {
                tab.to_owned()
            } else {
                document.1.as_str().to_owned()
            },
            tag: found.remove("tag").unwrap_or_default().to_lowercase(),
            embeds_frame: false,
            attributes,
        }));
    }
    Ok(None)
}

/// The names of everything under a point, innermost first, covered or not.
/// `None` when a document changed address meanwhile.
pub(super) async fn names_at(
    bus: &A11y,
    net: &NetPolicy,
    page: &Ref,
    url: &str,
    point: (i32, i32),
) -> Result<Option<Vec<String>>, String> {
    let before = documents(bus, page).await?;
    for (document, address) in &before {
        if check(net, address).await.is_err() && contains(bus.extents(document).await?, point) {
            return Err("the target is in a document with a blocked address".into());
        }
    }
    let mut nodes = bus.descendants(page, &[], 0).await?;
    // The name of a document is its title, which says nothing about a click.
    nodes.retain(|node| !before.iter().any(|(document, _)| document == node));
    let areas = all(nodes.iter().map(|node| bus.extents(node)).collect()).await;
    let mut names: Vec<String> = Vec::new();
    for (node, area) in nodes.iter().zip(areas).rev() {
        let name = match area {
            Ok(area) if contains(area, point) => bus.name(node).await,
            Ok(_) => continue,
            Err(error) => Err(error),
        };
        match name {
            Ok(name) if !name.trim().is_empty() && !names.contains(&name) => names.push(name),
            // An element that went away cannot be clicked; a slow one can.
            Err(error) if error.ends_with("timed out") => return Err(error),
            _ => {}
        }
    }
    let same = before[0].1 == url && documents(bus, page).await? == before;
    Ok(same.then_some(names))
}

/// The names of what the key would press: see `Driver::key_target`.
pub(super) async fn key_target(
    bus: &A11y,
    page: &Ref,
    press: Press,
) -> Result<Option<String>, String> {
    let focused = bus.focused(page).await?;
    // The innermost comes last: a document can have the focus too.
    let Some(node) = focused.last() else {
        return Ok(Some(String::new()));
    };
    let (kind, name, states) = tokio::try_join!(bus.role(node), bus.name(node), bus.states(node))?;
    let field = matches!(
        kind,
        role::ENTRY | role::PASSWORD_TEXT | role::COMBO_BOX | role::SPIN_BUTTON
    );
    if field && (press == Press::Space || states.has(state::MULTI_LINE)) {
        return Ok(None);
    }
    let mut names = vec![name];
    if press == Press::Enter && !matches!(kind, role::PUSH_BUTTON | role::LINK) {
        // Without a form in the tree, any button of the document may be it.
        let mut around = node.clone();
        while bus.role(&around).await? != role::DOCUMENT_WEB {
            around = bus.parent(&around).await?;
            let tag = bus.attributes(&around).await?.remove("tag");
            if tag.is_some_and(|tag| tag.eq_ignore_ascii_case("form")) {
                break;
            }
        }
        let buttons = bus.descendants(&around, &[role::PUSH_BUTTON], 0).await?;
        for name in all(buttons.iter().map(|b| bus.name(b)).collect()).await {
            names.push(name?);
        }
    }
    names.retain(|name| !name.trim().is_empty());
    Ok(Some(names.join(" | ")))
}

/// `None` when the element went away while reading.
async fn read_item(bus: &A11y, node: &Ref) -> Option<Item> {
    let (role, name, rect, states) = tokio::try_join!(
        bus.role(node),
        bus.name(node),
        bus.extents(node),
        bus.states(node)
    )
    .ok()?;
    // The text of a password field is never asked for.
    let value = match role {
        role::ENTRY | role::COMBO_BOX | role::SPIN_BUTTON => bus.text(node).await.ok(),
        _ => None,
    };
    Some(Item {
        key: key(node),
        role,
        name: clip(name.trim()),
        rect,
        states,
        value: value
            .map(|v| clip(&v.replace('\u{fffc}', "")))
            .filter(|v| !v.is_empty()),
    })
}

/// The page, always first, and the frames in it, with their addresses.
async fn documents(bus: &A11y, page: &Ref) -> Result<Vec<(Ref, String)>, String> {
    let mut nodes = bus.descendants(page, &[role::DOCUMENT_WEB], 0).await?;
    nodes.retain(|node| node != page);
    nodes.insert(0, page.clone());
    let mut out = Vec::with_capacity(nodes.len());
    for node in nodes {
        let address = bus.address(&node).await?;
        out.push((node, address));
    }
    Ok(out)
}

/// Stricter than the shared check: a page that hides its address is refused.
pub(super) async fn check(net: &NetPolicy, address: &str) -> Result<(), String> {
    if address.is_empty() {
        return Err("the address of the document is unknown".into());
    }
    net.check_page(address).await
}

/// The file inputs without a file of the page and its allowed frames, in
/// document order. Chromium only tells them by the end of their name.
pub(super) async fn file_inputs(
    bus: &A11y,
    net: &NetPolicy,
    page: &Ref,
) -> Result<Vec<Node>, String> {
    let buttons = bus.descendants(page, &[role::PUSH_BUTTON], 0).await?;
    let names = all(buttons.iter().map(|b| bus.name(b)).collect()).await;
    let mut inputs = Vec::new();
    for (button, name) in buttons.iter().zip(names) {
        if !name.is_ok_and(|name| name.ends_with("No file chosen")) {
            continue;
        }
        let address = bus.address(&bus.document_of(button).await?).await?;
        if let (Ok(()), Some(id)) = (check(net, &address).await, key(button)) {
            inputs.push(Node { key: "", id });
        }
    }
    Ok(inputs)
}

/// The documents of an allowed page and the areas of those with a blocked
/// address, which must not be seen.
pub(super) async fn blocked_areas(
    bus: &A11y,
    net: &NetPolicy,
    page: &Ref,
) -> Result<(Vec<(Ref, String)>, Vec<Extents>), String> {
    let found = documents(bus, page).await?;
    check(net, &found[0].1)
        .await
        .map_err(|reason| format!("blocked: {reason}"))?;
    let mut areas = Vec::new();
    for (frame, address) in &found[1..] {
        if check(net, address).await.is_err() {
            areas.push(bus.extents(frame).await?);
        }
    }
    Ok((found, areas))
}

/// The part of `inner` that `outer` holds.
pub(super) fn clamp(inner: Extents, outer: Extents) -> Extents {
    let (x, y) = (inner.0.max(outer.0), inner.1.max(outer.1));
    let right = (inner.0 + inner.2).min(outer.0 + outer.2);
    let bottom = (inner.1 + inner.3).min(outer.1 + outer.3);
    (x, y, (right - x).max(0), (bottom - y).max(0))
}

/// Paints `hidden` black in the pixels of `area`, 4 bytes each.
pub(super) fn paint_over(pixels: &mut [u8], area: Extents, hidden: Extents) {
    let (x, y, width, height) = clamp(hidden, area);
    for row in (y - area.1)..(y - area.1 + height) {
        let start = ((row * area.2 + x - area.0) * 4) as usize;
        if width > 0 {
            pixels[start..start + width as usize * 4].fill(0);
        }
    }
}

fn block(x: i32, y: i32, text: String) -> TextBlock {
    TextBlock {
        x,
        y,
        role: "p".into(),
        text,
    }
}

/// Splits what was read into elements and loose text.
fn sort_items(
    items: Vec<Item>,
    visible: Option<Extents>,
) -> (Vec<(Option<i64>, Element)>, Vec<TextBlock>) {
    let fields: Vec<Extents> = items
        .iter()
        .filter(|i| matches!(i.role, role::ENTRY | role::PASSWORD_TEXT))
        .map(|i| i.rect)
        .collect();
    let (mut elements, mut text) = (Vec::new(), Vec::new());
    for item in items {
        let (x, y, w, h) = item.rect;
        if w <= 0 || h <= 0 || visible.is_some_and(|area| !overlaps(item.rect, area)) {
            continue;
        }
        let Some(role) = role_name(item.role) else {
            // What a field contains belongs to the field.
            if !item.name.is_empty() && !fields.iter().any(|f| inside(item.rect, *f)) {
                text.push(block(x, y, item.name));
            }
            continue;
        };
        let states = [
            (item.states.has(state::FOCUSED), State::Focused),
            (item.states.has(state::CHECKED), State::Checked),
            (!item.states.has(state::SENSITIVE), State::Disabled),
        ];
        let element = Element {
            id: 0,
            role: role.into(),
            name: item.name,
            rect: Rect {
                x,
                y,
                width: w as u32,
                height: h as u32,
            },
            states: states
                .into_iter()
                .filter_map(|(on, state)| on.then_some(state))
                .collect(),
            value: item.value,
            href: None,
        };
        elements.push((item.key, element));
    }
    (elements, text)
}

/// `None` when a document changed address meanwhile.
pub(super) async fn capture(
    bus: &A11y,
    net: &NetPolicy,
    screen: (u32, u32),
    window: Window,
    view_id: u64,
    ids: &mut doghot_view::IdMap,
    full_page: bool,
) -> Result<Option<View>, String> {
    let (page, url) = window.page.ok_or("no web page is visible")?;
    check(net, &url)
        .await
        .map_err(|reason| format!("blocked: {reason}"))?;
    let before = documents(bus, &page).await?;
    let mut nodes = bus.descendants(&page, READ, MAX_NODES as i32 + 1).await?;
    let cut = nodes.len() > MAX_NODES;
    nodes.truncate(MAX_NODES);

    let mut omitted = 0;
    let mut blocked: HashSet<String> = HashSet::new();
    for (frame, address) in &before[1..] {
        if check(net, address).await.is_err() {
            omitted += 1;
            let inner = bus.descendants(frame, READ, 0).await?;
            blocked.extend(inner.iter().map(|node| node.1.as_str().to_owned()));
        }
    }
    nodes.retain(|node| !blocked.contains(node.1.as_str()));

    let items = all(nodes.iter().map(|node| read_item(bus, node)).collect()).await;
    let (title, area) = tokio::try_join!(bus.name(&page), bus.extents(&page))?;
    // Text read while a document moved elsewhere has no checked address.
    if before[0].1 != url || documents(bus, &page).await? != before {
        return Ok(None);
    }

    let items = items.into_iter().flatten().collect();
    let (mut elements, mut text) = sort_items(items, (!full_page).then_some(area));
    if omitted > 0 {
        let note = format!("[{omitted} embedded frames omitted: address not allowed]");
        text.push(block(0, i32::MAX - 1, note));
    }
    if cut {
        let note = format!("[page truncated: only the first {MAX_NODES} nodes were read]");
        text.push(block(0, i32::MAX, note));
    }
    ids.assign(&url, &mut elements);
    Ok(Some(View {
        id: view_id,
        timestamp: String::new(),
        screen_width: screen.0,
        screen_height: screen.1,
        state: RestState::Active,
        focus: None,
        scroll_x: 0,
        scroll_y: 0,
        scroll_height: 0,
        url,
        title,
        tabs: Vec::new(),
        elements: elements.into_iter().map(|(_, element)| element).collect(),
        text,
        dialog: window.dialog,
        pending: None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_bar_must_show_the_host_of_the_page() {
        assert!(bar_shows("a.test:81/login", "http://a.test:81/login"));
        assert!(bar_shows("a.test", "https://www.a.test/"));
        for bar in [
            "",
            "b.test/a.test",
            "a.test.b.test",
            "a.test@b.test",
            "a.test:82",
        ] {
            assert!(!bar_shows(bar, "http://a.test/"), "{bar}");
        }
    }

    #[test]
    fn a_blocked_frame_is_painted_over() {
        let area = (10, 20, 4, 3);
        let mut pixels = vec![9_u8; 4 * 3 * 4];
        paint_over(&mut pixels, area, (12, 21, 100, 1));
        paint_over(&mut pixels, area, (500, 500, 10, 10));
        let black: Vec<usize> = (0..12).filter(|i| pixels[i * 4] == 0).collect();
        assert_eq!(black, [6, 7]);
    }

    #[test]
    fn long_text_is_cut_on_a_character() {
        assert_eq!(clip("corto"), "corto");
        let cut = clip(&"ñ".repeat(MAX_CHARS + 1));
        assert_eq!(cut, format!("{}...[truncated]", "ñ".repeat(MAX_CHARS)));
    }

    #[test]
    fn what_a_field_contains_is_not_loose_text() {
        let item = |role, name: &str, rect| Item {
            key: None,
            role,
            name: name.into(),
            rect,
            states: States::default(),
            value: None,
        };
        let items = vec![
            item(role::PASSWORD_TEXT, "Pass", (10, 10, 100, 20)),
            item(role::STATIC, "typed", (12, 12, 50, 16)),
            item(role::STATIC, "label", (12, 40, 50, 16)),
            item(role::STATIC, "far below", (12, 4000, 50, 16)),
        ];
        let (elements, text) = sort_items(items, Some((0, 0, 1280, 800)));
        assert_eq!(elements.len(), 1);
        assert_eq!(elements[0].1.value, None);
        assert_eq!(text.len(), 1);
        assert_eq!(text[0].text, "label");
    }
}
