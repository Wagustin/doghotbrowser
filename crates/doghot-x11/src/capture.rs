//! Root-window capture using the portable X11 GetImage request.
use crate::input::{Display, Error, Result};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt, ImageFormat};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Display {
    pub fn capture(&self) -> Result<Frame> {
        let screen = &self.connection.setup().roots[self.screen_num];
        let width = u32::from(screen.width_in_pixels);
        let height = u32::from(screen.height_in_pixels);
        let image = self
            .connection
            .get_image(
                ImageFormat::Z_PIXMAP,
                self.root,
                0,
                0,
                screen.width_in_pixels,
                screen.height_in_pixels,
                u32::MAX,
            )
            .map_err(|e| Error::Reply(e.to_string()))?
            .reply()
            .map_err(|e| Error::Reply(e.to_string()))?;
        let depth = screen.root_depth;
        let bpp = self
            .connection
            .setup()
            .pixmap_formats
            .iter()
            .find(|format| format.depth == depth)
            .map(|format| format.bits_per_pixel)
            .unwrap_or(32);
        let stride = (width as usize * bpp as usize).div_ceil(8);
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        let little_endian = self.connection.setup().image_byte_order
            == x11rb::protocol::xproto::ImageOrder::LSB_FIRST;
        for row in 0..height as usize {
            for col in 0..width as usize {
                let offset = row * stride + col * (bpp as usize / 8);
                if offset + 2 >= image.data.len() {
                    return Err(Error::Reply("truncated X image".into()));
                }
                let (red, green, blue) = if little_endian {
                    (
                        image.data[offset + 2],
                        image.data[offset + 1],
                        image.data[offset],
                    )
                } else {
                    (
                        image.data[offset + 1],
                        image.data[offset + 2],
                        image.data[offset + 3],
                    )
                };
                rgba.extend_from_slice(&[red, green, blue, 255]);
            }
        }
        Ok(Frame {
            width,
            height,
            rgba,
        })
    }
}
