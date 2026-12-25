//! XTest input on the connected X display.
use std::sync::{Arc, Mutex};
use x11rb::{
    connection::Connection,
    protocol::{
        xproto::{ConnectionExt, InputFocus, Window},
        xtest::ConnectionExt as XTestExt,
    },
    rust_connection::RustConnection,
};
mod keyboard;

#[derive(Debug)]
pub enum Error {
    Connect(String),
    Reply(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Connection shared by the input and capture modules.
pub struct Display {
    pub(crate) connection: Arc<RustConnection>,
    pub(crate) root: Window,
    keyboard: Mutex<keyboard::KeyboardMap>,
}

impl Display {
    pub fn connect(name: &str) -> Result<Self> {
        let (connection, screen_num) =
            x11rb::connect(Some(name)).map_err(|e| Error::Connect(e.to_string()))?;
        let root = connection.setup().roots[screen_num].root;
        Ok(Self {
            connection: Arc::new(connection),
            root,
            keyboard: Mutex::new(keyboard::KeyboardMap::default()),
        })
    }

    pub fn move_to(&self, x: i32, y: i32) {
        let _ = self
            .connection
            .xtest_fake_input(6, 0, 0, self.root, x as i16, y as i16, 0);
        let _ = self.connection.flush();
    }

    pub fn button(&self, button: u8, down: bool) {
        let _ = self.connection.xtest_fake_input(
            if down { 4 } else { 5 },
            button,
            0,
            self.root,
            0,
            0,
            0,
        );
        let _ = self.connection.flush();
    }

    pub fn pointer(&self) -> (i32, i32) {
        self.connection
            .query_pointer(self.root)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| (i32::from(r.root_x), i32::from(r.root_y)))
            .unwrap_or((0, 0))
    }

    /// Gives the keys to the window under the pointer, or to the one chosen
    /// with `bring_up`.
    pub fn focus_under_pointer(&self) {
        match crate::windows::chosen() {
            0 => {}
            id => return self.focus(id),
        }
        if let Ok(cookie) = self.connection.query_pointer(self.root) {
            if let Ok(reply) = cookie.reply() {
                if reply.child != 0 {
                    let _ = self
                        .connection
                        .set_input_focus(InputFocus::PARENT, reply.child, 0u32);
                    let _ = self.connection.flush();
                }
            }
        }
    }

    pub fn scroll(&self, dx: i32, dy: i32) {
        for _ in 0..dx.unsigned_abs().min(100) {
            self.button(if dx < 0 { 6 } else { 7 }, true);
            self.button(if dx < 0 { 6 } else { 7 }, false);
        }
        for _ in 0..dy.unsigned_abs().min(100) {
            self.button(if dy < 0 { 4 } else { 5 }, true);
            self.button(if dy < 0 { 4 } else { 5 }, false);
        }
    }
}
