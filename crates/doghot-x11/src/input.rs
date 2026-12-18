//! XTest input on the connected X display.
use std::{
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};
use x11rb::{
    connection::Connection,
    protocol::{
        xproto::{ConnectionExt, InputFocus, Window, CURRENT_TIME},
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

#[derive(Default)]
struct KeyboardMap {
    min_keycode: u8,
    per_keycode: u8,
    keysyms: Vec<u32>,
    remapped: Option<u8>,
}

/// Connection shared by the input and capture modules.
pub struct Display {
    pub(crate) connection: Arc<RustConnection>,
    pub(crate) screen_num: usize,
    pub(crate) root: Window,
    keyboard: Mutex<KeyboardMap>,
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
            keyboard: Mutex::new(KeyboardMap::default()),
        })
    }

    fn refresh_map(&self, map: &mut KeyboardMap) -> Result<()> {
        let setup = self.connection.setup();
        let min = setup.min_keycode;
        let count = setup.max_keycode.saturating_sub(min) + 1;
        let reply = self
            .connection
            .get_keyboard_mapping(min, count)
            .map_err(|e| Error::Reply(e.to_string()))?
            .reply()
            .map_err(|e| Error::Reply(e.to_string()))?;
        map.min_keycode = min;
        map.per_keycode = reply.keysyms_per_keycode;
        map.keysyms = reply.keysyms;
        Ok(())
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

    /// Send a keysym, temporarily mapping it if the server does not provide it.
    pub fn key(&self, keysym: u32, down: bool) -> Result<()> {
        let mut map = self
            .keyboard
            .lock()
            .map_err(|e| Error::Reply(e.to_string()))?;
        if map.keysyms.is_empty() {
            self.refresh_map(&mut map)?;
        }
        let stride = usize::from(map.per_keycode);
        if !down {
            if let Some(code) = map.remapped.take() {
                self.fake_key(code, false)?;
                let symbols = vec![0; stride.max(2)];
                self.connection
                    .change_keyboard_mapping(code, symbols.len() as u8, &symbols)
                    .map_err(|e| Error::Reply(e.to_string()))?
                    .check()
                    .map_err(|e| Error::Reply(e.to_string()))?;
                self.connection
                    .flush()
                    .map_err(|e| Error::Reply(e.to_string()))?;
                thread::sleep(Duration::from_millis(30));
                self.refresh_map(&mut map)?;
                return Ok(());
            }
        }
        let found = map
            .keysyms
            .iter()
            .enumerate()
            .find(|(_, symbol)| **symbol == keysym);
        let (code, shifted) = if let Some((index, _)) = found {
            (
                map.min_keycode + (index / stride) as u8,
                index % stride == 1,
            )
        } else if down {
            let setup = self.connection.setup();
            let code = (setup.min_keycode..=setup.max_keycode)
                .find(|code| {
                    let start = usize::from(*code - map.min_keycode) * stride;
                    map.keysyms[start..start + stride]
                        .iter()
                        .all(|value| *value == 0)
                })
                .unwrap_or(setup.max_keycode);
            let mut symbols = vec![0; stride.max(2)];
            symbols[0] = keysym;
            symbols[1] = keysym;
            self.connection
                .change_keyboard_mapping(code, symbols.len() as u8, &symbols)
                .map_err(|e| Error::Reply(e.to_string()))?
                .check()
                .map_err(|e| Error::Reply(e.to_string()))?;
            self.connection
                .flush()
                .map_err(|e| Error::Reply(e.to_string()))?;
            thread::sleep(Duration::from_millis(30));
            map.remapped = Some(code);
            self.refresh_map(&mut map)?;
            (code, false)
        } else {
            return Err(Error::Reply(format!("keysym 0x{keysym:x} is not mapped")));
        };
        if shifted {
            let shift = map
                .keysyms
                .iter()
                .position(|symbol| *symbol == 0xffe1)
                .map(|index| map.min_keycode + (index / stride) as u8)
                .ok_or_else(|| Error::Reply("Shift_L is not mapped".into()))?;
            if down {
                self.fake_key(shift, true)?;
                self.fake_key(code, true)?;
                return Ok(());
            }
            self.fake_key(code, false)?;
            return self.fake_key(shift, false);
        }
        self.fake_key(code, down)
    }

    fn fake_key(&self, code: u8, down: bool) -> Result<()> {
        self.connection
            .xtest_fake_input(if down { 2 } else { 3 }, code, 0, self.root, 0, 0, 0)
            .map_err(|e| Error::Reply(e.to_string()))?;
        self.connection
            .flush()
            .map_err(|e| Error::Reply(e.to_string()))
    }

    pub fn pointer(&self) -> (i32, i32) {
        self.connection
            .query_pointer(self.root)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| (i32::from(r.root_x), i32::from(r.root_y)))
            .unwrap_or((0, 0))
    }

    pub fn focus_under_pointer(&self) {
        if let Ok(cookie) = self.connection.query_pointer(self.root) {
            if let Ok(reply) = cookie.reply() {
                if reply.child != 0 {
                    let _ = self.connection.set_input_focus(
                        InputFocus::PARENT,
                        reply.child,
                        CURRENT_TIME,
                    );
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
