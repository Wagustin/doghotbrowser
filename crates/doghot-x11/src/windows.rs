//! The top-level windows of the display. No window manager runs on it, so
//! nobody else raises them or decides which one gets the keys.
use crate::input::Display;
use std::sync::atomic::{AtomicU32, Ordering};
use x11rb::{
    connection::Connection,
    protocol::xproto::{
        AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt, EventMask, InputFocus,
        MapState, StackMode, WindowClass,
    },
};

/// The window that gets the keys, for every connection; 0 when none is chosen.
static KEYS_TO: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TopWindow {
    pub id: u32,
    /// x, y, width and height.
    pub area: (i32, i32, i32, i32),
    /// The window this one is a dialog of, 0 when it stands alone.
    pub owner: u32,
    /// A file chooser of GTK, which no page can imitate.
    pub chooser: bool,
}

/// The window at the end of the owners of `id`.
fn root_owner(windows: &[TopWindow], mut id: u32) -> u32 {
    for _ in 0..windows.len() {
        match windows.iter().find(|w| w.id == id) {
            Some(w) if windows.iter().any(|o| o.id == w.owner) => id = w.owner,
            _ => break,
        }
    }
    id
}

pub(crate) fn chosen() -> u32 {
    KEYS_TO.load(Ordering::Relaxed)
}

/// Goes back to giving the keys to the window under the pointer.
pub fn forget_keys_window() {
    KEYS_TO.store(0, Ordering::Relaxed);
}

impl Display {
    /// Visible windows from bottom to top, without menus and tooltips.
    pub fn windows(&self) -> Vec<TopWindow> {
        let tree = self.connection.query_tree(self.root).ok();
        let Some(tree) = tree.and_then(|c| c.reply().ok()) else {
            return Vec::new();
        };
        let ids = tree.children.into_iter();
        ids.filter_map(|id| self.top_window(id)).collect()
    }

    fn top_window(&self, id: u32) -> Option<TopWindow> {
        let c = &self.connection;
        let state = c.get_window_attributes(id).ok()?.reply().ok()?;
        if state.map_state != MapState::VIEWABLE
            || state.override_redirect
            || state.class != WindowClass::INPUT_OUTPUT
        {
            return None;
        }
        let area = c.get_geometry(id).ok()?.reply().ok()?;
        let (name, kind) = (AtomEnum::WM_TRANSIENT_FOR, AtomEnum::WINDOW);
        let owner = c.get_property(false, id, name, kind, 0, 1).ok()?;
        let owner = owner.reply().ok()?;
        let owner = owner.value32().and_then(|mut ids| ids.next()).unwrap_or(0);
        let chooser = self.is_chooser(id);
        Some(TopWindow {
            id,
            area: (
                area.x.into(),
                area.y.into(),
                area.width.into(),
                area.height.into(),
            ),
            owner,
            chooser,
        })
    }

    fn atom(&self, name: &str) -> Option<u32> {
        let cookie = self.connection.intern_atom(false, name.as_bytes()).ok()?;
        Some(cookie.reply().ok()?.atom)
    }

    fn property(&self, id: u32, name: u32) -> Vec<u8> {
        let c = &self.connection;
        let cookie = c.get_property(false, id, name, AtomEnum::ANY, 0, 256).ok();
        let reply = cookie.and_then(|c| c.reply().ok());
        reply.map(|reply| reply.value).unwrap_or_default()
    }

    fn is_chooser(&self, id: u32) -> bool {
        let role = self.atom("WM_WINDOW_ROLE");
        role.is_some_and(|role| self.property(id, role) == b"GtkFileChooserDialog")
    }

    pub fn title(&self, id: u32) -> String {
        let title = self.property(id, AtomEnum::WM_NAME.into());
        String::from_utf8_lossy(&title).into_owned()
    }

    /// True when a file chooser took the keys that were meant for the window
    /// chosen with `bring_up`.
    pub(crate) fn keys_go_to_chooser(&self) -> bool {
        let wanted = chosen();
        wanted != 0
            && self
                .focused_window()
                .is_some_and(|now| now != wanted && self.is_chooser(now))
    }

    /// Gives the keys to one window, a file chooser included.
    pub fn give_keys(&self, id: u32) {
        KEYS_TO.store(id, Ordering::Relaxed);
        self.focus(id);
    }

    pub fn has_keys(&self, id: u32) -> bool {
        self.focused_window() == Some(id)
    }

    /// Closes a window the way the button of its title bar does.
    pub fn ask_to_close(&self, id: u32) {
        let (Some(protocols), Some(delete)) =
            (self.atom("WM_PROTOCOLS"), self.atom("WM_DELETE_WINDOW"))
        else {
            return;
        };
        let data = [delete, x11rb::CURRENT_TIME, 0, 0, 0];
        let message = ClientMessageEvent::new(32, id, protocols, data);
        let c = &self.connection;
        let _ = c.send_event(false, id, EventMask::NO_EVENT, message);
        let _ = c.flush();
    }

    /// The window a click at a point goes to; for a dialog, its owner. A file
    /// chooser counts by itself, because clicks must not reach it.
    pub fn window_at(&self, x: i32, y: i32) -> Option<u32> {
        let windows = self.windows();
        let top = windows.iter().rev().find(|w| {
            let (left, top, width, height) = w.area;
            x >= left && y >= top && x < left + width && y < top + height
        })?;
        if top.chooser {
            return Some(top.id);
        }
        Some(root_owner(&windows, top.id))
    }

    /// The window that has the keyboard.
    pub fn focused_window(&self) -> Option<u32> {
        let reply = self.connection.get_input_focus().ok()?.reply().ok()?;
        Some(reply.focus)
    }

    /// Puts a window and its dialogs above the rest and gives it the keys, or
    /// gives them to its dialog. True when something had to change.
    pub fn bring_up(&self, id: u32, dialog: bool) -> bool {
        let windows = self.windows();
        let owned = |w: &&TopWindow| w.id != id && root_owner(&windows, w.id) == id;
        let family: Vec<u32> = windows.iter().filter(owned).map(|w| w.id).collect();
        let top = windows.last().map(|top| root_owner(&windows, top.id));
        let raised = top == Some(id);
        if !raised {
            for window in std::iter::once(&id).chain(&family) {
                let above = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
                let _ = self.connection.configure_window(*window, &above);
            }
        }
        let keys = family.last().filter(|_| dialog).copied().unwrap_or(id);
        KEYS_TO.store(keys, Ordering::Relaxed);
        let focused = self.focused_window() == Some(keys);
        if !focused {
            self.focus(keys);
        }
        let _ = self.connection.flush();
        !(raised && focused)
    }

    pub fn focus(&self, id: u32) {
        let c = &self.connection;
        let _ = c.set_input_focus(InputFocus::PARENT, id, 0u32);
        let _ = c.flush();
    }

    pub fn place(&self, id: u32, x: i32, y: i32) {
        let place = ConfigureWindowAux::new().x(x).y(y);
        let _ = self.connection.configure_window(id, &place);
        let _ = self.connection.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialogs_belong_to_the_window_that_opened_them() {
        let window = |id, owner| TopWindow {
            id,
            area: (0, 0, 1, 1),
            owner,
            chooser: false,
        };
        let windows = [window(1, 0), window(2, 1), window(3, 2), window(4, 99)];
        assert_eq!(root_owner(&windows, 3), 1);
        assert_eq!(root_owner(&windows, 1), 1);
        assert_eq!(root_owner(&windows, 4), 4);
        // A loop must not hang.
        root_owner(&[window(1, 2), window(2, 1)], 1);
    }
}
