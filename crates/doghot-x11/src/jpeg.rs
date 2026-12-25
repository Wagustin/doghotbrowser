//! A small baseline JPEG encoder for screenshots: no subsampling, which keeps
//! coloured text sharp, and the same tables for the three components.
use std::f32::consts::PI;

/// Annex K of the standard, in rows.
#[rustfmt::skip]
const QUANT: [u32; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55,
    14, 13, 16, 24, 40, 57, 69, 56, 14, 17, 22, 29, 51, 87, 80, 62,
    18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113, 92,
    49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];
#[rustfmt::skip]
const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5,
    12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51,
    58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];
/// How many codes there are of each length, and what they mean.
const DC_COUNTS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const DC_SYMBOLS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const AC_COUNTS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 125];
#[rustfmt::skip]
const AC_SYMBOLS: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07,
    0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0,
    0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28,
    0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
    0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7,
    0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5,
    0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2,
    0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

/// The code and its length in bits for each symbol.
type Codes = [(u32, u32); 256];

fn codes(counts: &[u8; 16], symbols: &[u8]) -> Codes {
    let mut out = [(0, 0); 256];
    let (mut code, mut next) = (0, 0);
    for (length, count) in (1..).zip(counts) {
        for _ in 0..*count {
            out[usize::from(symbols[next])] = (code, length);
            code += 1;
            next += 1;
        }
        code <<= 1;
    }
    out
}

struct Bits {
    out: Vec<u8>,
    held: u32,
    count: u32,
}

impl Bits {
    /// At most 16 bits at a time.
    fn put(&mut self, value: u32, length: u32) {
        self.held = (self.held << length) | value;
        self.count += length;
        while self.count >= 8 {
            self.count -= 8;
            let byte = (self.held >> self.count) as u8;
            self.out.push(byte);
            if byte == 0xff {
                self.out.push(0);
            }
        }
        self.held &= (1 << self.count) - 1;
    }

    /// The bits of a coefficient; a negative one is written as one less.
    fn put_number(&mut self, value: i32, length: u32) {
        let bits = if value < 0 { value - 1 } else { value };
        self.put(bits as u32 & ((1 << length) - 1), length);
    }
}

fn length_of(value: i32) -> u32 {
    32 - value.unsigned_abs().leading_zeros()
}

fn segment(out: &mut Vec<u8>, marker: u8, body: &[u8]) {
    out.extend([0xff, marker]);
    out.extend((body.len() as u16 + 2).to_be_bytes());
    out.extend(body);
}

/// Encodes pixels of 4 bytes, blue, green, red and one ignored. `None` when
/// the sizes do not fit. `quality` goes from 1 to 100, like in libjpeg.
pub fn encode(pixels: &[u8], width: u16, height: u16, quality: u32) -> Option<Vec<u8>> {
    let (w, h) = (usize::from(width), usize::from(height));
    if w == 0 || h == 0 || pixels.len() != w * h * 4 {
        return None;
    }
    let quality = quality.clamp(1, 100);
    let scale = if quality < 50 {
        5000 / quality
    } else {
        200 - quality * 2
    };
    let quant = QUANT.map(|q| ((q * scale + 50) / 100).clamp(1, 255));

    let mut out = vec![0xff, 0xd8];
    segment(&mut out, 0xe0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    let mut table = vec![0];
    table.extend(ZIGZAG.map(|at| quant[at] as u8));
    segment(&mut out, 0xdb, &table);
    let ([h1, h2], [w1, w2]) = (height.to_be_bytes(), width.to_be_bytes());
    let frame = [8, h1, h2, w1, w2, 3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0];
    segment(&mut out, 0xc0, &frame);
    for (class, counts, symbols) in [
        (0x00, &DC_COUNTS, &DC_SYMBOLS[..]),
        (0x10, &AC_COUNTS, &AC_SYMBOLS[..]),
    ] {
        let mut table = vec![class];
        table.extend(counts);
        table.extend(symbols);
        segment(&mut out, 0xc4, &table);
    }
    segment(&mut out, 0xda, &[3, 1, 0, 2, 0, 3, 0, 0, 63, 0]);

    let (dc, ac) = (
        codes(&DC_COUNTS, &DC_SYMBOLS),
        codes(&AC_COUNTS, &AC_SYMBOLS),
    );
    let mut wave = [[0_f32; 8]; 8];
    for (u, row) in wave.iter_mut().enumerate() {
        let size = if u == 0 { 0.125_f32.sqrt() } else { 0.5 };
        for (x, value) in row.iter_mut().enumerate() {
            *value = size * ((2 * x + 1) as f32 * u as f32 * PI / 16.0).cos();
        }
    }
    let mut bits = Bits {
        out,
        held: 0,
        count: 0,
    };
    let mut last = [0_i32; 3];
    for top in (0..h).step_by(8) {
        for left in (0..w).step_by(8) {
            let mut blocks = [[0_f32; 64]; 3];
            for i in 0..64 {
                // The edge is repeated in blocks that stick out.
                let (x, y) = ((left + i % 8).min(w - 1), (top + i / 8).min(h - 1));
                let at = (y * w + x) * 4;
                let [b, g, r] = [0, 1, 2].map(|c| f32::from(pixels[at + c]));
                blocks[0][i] = 0.299 * r + 0.587 * g + 0.114 * b - 128.0;
                blocks[1][i] = -0.168_736 * r - 0.331_264 * g + 0.5 * b;
                blocks[2][i] = 0.5 * r - 0.418_688 * g - 0.081_312 * b;
            }
            for (block, last) in blocks.iter().zip(&mut last) {
                let mut half = [0_f32; 64];
                for (i, value) in half.iter_mut().enumerate() {
                    let (y, u) = (i / 8, i % 8);
                    *value = (0..8).map(|x| block[y * 8 + x] * wave[u][x]).sum();
                }
                let numbers = ZIGZAG.map(|at| {
                    let (v, u) = (at / 8, at % 8);
                    let sum: f32 = (0..8).map(|y| half[y * 8 + u] * wave[v][y]).sum();
                    (sum / quant[at] as f32).round() as i32
                });
                let step = numbers[0] - *last;
                *last = numbers[0];
                let length = length_of(step);
                let (code, size) = dc[length as usize];
                bits.put(code, size);
                bits.put_number(step, length);
                let mut zeros = 0;
                for number in &numbers[1..] {
                    if *number == 0 {
                        zeros += 1;
                        continue;
                    }
                    while zeros > 15 {
                        let (code, size) = ac[0xf0];
                        bits.put(code, size);
                        zeros -= 16;
                    }
                    let length = length_of(*number);
                    let (code, size) = ac[(zeros << 4) | length as usize];
                    bits.put(code, size);
                    bits.put_number(*number, length);
                    zeros = 0;
                }
                if zeros > 0 {
                    let (code, size) = ac[0];
                    bits.put(code, size);
                }
            }
        }
    }
    // Fills the last byte with ones.
    bits.put(0x7f, 7);
    let mut out = bits.out;
    out.extend([0xff, 0xd9]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_picture_is_small_and_complete() {
        let white = vec![255; 20 * 10 * 4];
        let jpeg = encode(&white, 20, 10, 65).unwrap();
        assert!(jpeg.starts_with(&[0xff, 0xd8]) && jpeg.ends_with(&[0xff, 0xd9]));
        assert!(jpeg.len() < 400, "{}", jpeg.len());
        assert!(encode(&white, 20, 11, 65).is_none());
    }

    #[test]
    fn no_code_is_all_ones() {
        for (code, length) in codes(&AC_COUNTS, &AC_SYMBOLS) {
            assert!(length == 0 || code < (1 << length) - 1);
        }
        assert_eq!(codes(&DC_COUNTS, &DC_SYMBOLS)[11], (0b1_1111_1110, 9));
    }
}
