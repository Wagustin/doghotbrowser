//! XTest input on the connected X display.
use std::sync::Arc;
use x11rb::{
    connection::Connection,
    protocol::{
        xproto::{ConnectionExt, Window},
        xtest::ConnectionExt as XTestExt,
    },
    rust_connection::RustConnection,
};

#[derive(Debug)]
pub enum Error {
    Connect(String),
    Reply(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Connection shared by the input and capture modules.
pub struct Display {
    pub(crate) connection: Arc<RustConnection>,
    pub(crate) screen_num: usize,
    pub(crate) root: Window,
}

impl Display {
    pub fn connect(name: &str) -> Result<Self> {
        let (connection, screen_num) =
            x11rb::connect(Some(name)).map_err(|e| Error::Connect(e.to_string()))?;
        let root = connection.setup().roots[screen_num].root;
        Ok(Self {
            connection: Arc::new(connection),
            screen_num,
            root,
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

    /// Sends an X keysym. Unicode keysyms use the standard `0x01000000 | codepoint` form.
    pub fn key(&self, keysym: u32, down: bool) {
        let setup = self.connection.setup();
        let count = setup.max_keycode.saturating_sub(setup.min_keycode) + 1;
        if let Ok(cookie) = self
            .connection
            .get_keyboard_mapping(setup.min_keycode, count)
        {
            if let Ok(reply) = cookie.reply() {
                if let Some(index) = reply.keysyms.iter().position(|symbol| *symbol == keysym) {
                    let keycode =
                        setup.min_keycode + (index / reply.keysyms_per_keycode as usize) as u8;
                    let _ = self.connection.xtest_fake_input(
                        if down { 2 } else { 3 },
                        keycode,
                        0,
                        self.root,
                        0,
                        0,
                        0,
                    );
                    let _ = self.connection.flush();
                }
            }
        }
    }

    /// Uses XTest wheel buttons, one press/release per requested notch.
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
