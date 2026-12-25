use super::{Display, Error, Result};
use std::{thread, time::Duration};
use x11rb::{
    connection::Connection,
    protocol::{xproto::ConnectionExt, xtest::ConnectionExt as XTestExt},
};

#[derive(Default)]
pub(super) struct KeyboardMap {
    min_keycode: u8,
    per_keycode: u8,
    keysyms: Vec<u32>,
    remapped: Option<u8>,
}

impl Display {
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

    /// Gives each keysym the server lacks its own spare keycode. Remapping one
    /// shared keycode per character lost characters when typing fast.
    pub fn map_missing(&self, keysyms: &[u32]) -> Result<Vec<u8>> {
        let mut map = self
            .keyboard
            .lock()
            .map_err(|e| Error::Reply(e.to_string()))?;
        self.refresh_map(&mut map)?;
        let stride = usize::from(map.per_keycode).max(1);
        let mut missing: Vec<u32> = Vec::new();
        for &keysym in keysyms {
            if !map.keysyms.contains(&keysym) && !missing.contains(&keysym) {
                missing.push(keysym);
            }
        }
        let spare: Vec<u8> = map
            .keysyms
            .chunks(stride)
            .enumerate()
            .filter(|(_, symbols)| symbols.iter().all(|value| *value == 0))
            .map(|(index, _)| map.min_keycode + index as u8)
            .collect();
        if missing.len() > spare.len() {
            return Err(Error::Reply("not enough spare keycodes".into()));
        }
        let mut codes = Vec::with_capacity(missing.len());
        for (keysym, code) in missing.into_iter().zip(spare) {
            let mut symbols = vec![0; stride.max(2)];
            symbols[0] = keysym;
            symbols[1] = keysym;
            self.change_mapping(code, symbols)?;
            codes.push(code);
        }
        if !codes.is_empty() {
            self.refresh_map(&mut map)?;
        }
        Ok(codes)
    }

    /// Returns keycodes taken by `map_missing`.
    pub fn unmap(&self, codes: &[u8]) -> Result<()> {
        let mut map = self
            .keyboard
            .lock()
            .map_err(|e| Error::Reply(e.to_string()))?;
        let stride = usize::from(map.per_keycode).max(2);
        for &code in codes {
            self.change_mapping(code, vec![0; stride])?;
        }
        self.refresh_map(&mut map)
    }

    /// Send a keysym, temporarily mapping it if the server does not provide it.
    pub fn key(&self, keysym: u32, down: bool) -> Result<()> {
        if down && self.keys_go_to_chooser() {
            return Err(Error::Reply("a file chooser has the keyboard".into()));
        }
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
                self.change_mapping(code, vec![0; stride.max(2)])?;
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
            self.change_mapping(code, symbols)?;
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
                return self.fake_key(code, true);
            }
            self.fake_key(code, false)?;
            return self.fake_key(shift, false);
        }
        self.fake_key(code, down)
    }

    fn change_mapping(&self, code: u8, symbols: Vec<u32>) -> Result<()> {
        self.connection
            .change_keyboard_mapping(1, code, symbols.len() as u8, &symbols)
            .map_err(|e| Error::Reply(e.to_string()))?
            .check()
            .map_err(|e| Error::Reply(e.to_string()))?;
        self.connection
            .flush()
            .map_err(|e| Error::Reply(e.to_string()))
    }

    fn fake_key(&self, code: u8, down: bool) -> Result<()> {
        self.connection
            .xtest_fake_input(if down { 2 } else { 3 }, code, 0, self.root, 0, 0, 0)
            .map_err(|e| Error::Reply(e.to_string()))?;
        self.connection
            .flush()
            .map_err(|e| Error::Reply(e.to_string()))
    }
}
