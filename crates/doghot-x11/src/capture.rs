//! Reads what the display shows, and text selected in one of its windows.
use crate::input::{Display, Error, Result};
use std::{thread, time::Duration};
use x11rb::{
    connection::Connection,
    protocol::{
        xproto::{AtomEnum, ConnectionExt, CreateWindowAux, ImageFormat, WindowClass},
        Event,
    },
    CURRENT_TIME,
};

fn failed(error: impl std::fmt::Display) -> Error {
    Error::Reply(error.to_string())
}

impl Display {
    /// The pixels of a part of the screen, 4 bytes each: blue, green, red and
    /// one unused.
    pub fn pixels(&self, x: i16, y: i16, width: u16, height: u16) -> Result<Vec<u8>> {
        let image = self
            .connection
            .get_image(
                ImageFormat::Z_PIXMAP,
                self.root,
                x,
                y,
                width,
                height,
                u32::MAX,
            )
            .map_err(failed)?
            .reply()
            .map_err(failed)?;
        if image.data.len() != usize::from(width) * usize::from(height) * 4 {
            return Err(Error::Reply("the screen does not use 32 bits".into()));
        }
        Ok(image.data)
    }

    /// Forgets the selected text, so that `selected_text` only answers what is
    /// selected afterwards.
    pub fn clear_selection(&self) {
        let primary = AtomEnum::PRIMARY.into();
        let _ = self
            .connection
            .set_selection_owner(x11rb::NONE, primary, CURRENT_TIME);
        let _ = self.connection.flush();
    }
}

/// The text selected with the keyboard or the mouse, `None` without any. It
/// blocks for up to a second and uses a connection of its own, because the
/// answer comes as an event.
pub fn selected_text(display: &str) -> Result<Option<String>> {
    let (c, screen) = x11rb::connect(Some(display)).map_err(failed)?;
    let root = c.setup().roots[screen].root;
    let window = c.generate_id().map_err(failed)?;
    c.create_window(
        0,
        window,
        root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        x11rb::COPY_FROM_PARENT,
        &CreateWindowAux::new(),
    )
    .map_err(failed)?;
    let atom = |name: &[u8]| -> Result<u32> {
        let cookie = c.intern_atom(false, name).map_err(failed)?;
        Ok(cookie.reply().map_err(failed)?.atom)
    };
    let (utf8, place) = (atom(b"UTF8_STRING")?, atom(b"SELECTED_TEXT")?);
    let primary = AtomEnum::PRIMARY.into();
    c.convert_selection(window, primary, utf8, place, CURRENT_TIME)
        .map_err(failed)?;
    c.flush().map_err(failed)?;
    for _ in 0..50 {
        match c.poll_for_event().map_err(failed)? {
            Some(Event::SelectionNotify(answer)) => {
                if answer.property == x11rb::NONE {
                    return Ok(None);
                }
                let text = c
                    .get_property(false, window, place, utf8, 0, 4_096)
                    .map_err(failed)?
                    .reply()
                    .map_err(failed)?;
                return Ok(String::from_utf8(text.value).ok());
            }
            Some(_) => {}
            None => thread::sleep(Duration::from_millis(20)),
        }
    }
    Ok(None)
}
