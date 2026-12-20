//! Minimal RFC 4648 Base32, RFC 3174 SHA-1, RFC 2104 HMAC-SHA1, and RFC 6238 TOTP.
use hmac::{Hmac, Mac};
use sha2::{Sha256, Sha512};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn generate_now(secret_b32: &str) -> Result<String, String> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    generate(secret_b32, now)
}

pub fn generate(secret_b32: &str, unix_secs: u64) -> Result<String, String> {
    let (secret, digits, period, algo) = parse_spec(secret_b32)?;
    let key = base32_decode(secret)?;
    if key.is_empty() {
        return Err("empty TOTP secret".into());
    }
    let counter = (unix_secs / period).to_be_bytes();
    let digest = match algo.to_ascii_uppercase().as_str() {
        "SHA1" => hmac_sha1(&key, &counter).to_vec(),
        "SHA256" => {
            let mut mac =
                Hmac::<Sha256>::new_from_slice(&key).map_err(|_| "invalid HMAC-SHA256 key")?;
            mac.update(&counter);
            mac.finalize().into_bytes().to_vec()
        }
        "SHA512" => {
            let mut mac =
                Hmac::<Sha512>::new_from_slice(&key).map_err(|_| "invalid HMAC-SHA512 key")?;
            mac.update(&counter);
            mac.finalize().into_bytes().to_vec()
        }
        _ => return Err("unsupported TOTP algorithm".into()),
    };
    let offset = (digest[digest.len() - 1] & 0x0f) as usize;
    let bin = ((u32::from(digest[offset]) & 0x7f) << 24)
        | (u32::from(digest[offset + 1]) << 16)
        | (u32::from(digest[offset + 2]) << 8)
        | u32::from(digest[offset + 3]);
    let width = digits as usize;
    Ok(format!("{:0width$}", bin % 10_u32.pow(digits)))
}

fn parse_spec(raw: &str) -> Result<(&str, u32, u64, &str), String> {
    let mut parts = raw.trim().split('|');
    let secret = parts.next().unwrap_or("");
    let digits = match parts.next() {
        Some(s) => s.trim().parse::<u32>().map_err(|_| "invalid TOTP digits")?,
        None => 6,
    };
    let period = match parts.next() {
        Some(s) => s.trim().parse::<u64>().map_err(|_| "invalid TOTP period")?,
        None => 30,
    };
    let algo = parts.next().map_or("SHA1", str::trim);
    if parts.next().is_some() {
        return Err("invalid TOTP specification".into());
    }
    if !(6..=8).contains(&digits) {
        return Err("TOTP digits must be between 6 and 8".into());
    }
    if period == 0 {
        return Err("TOTP period must be positive".into());
    }
    Ok((secret, digits, period, algo))
}

fn base32_decode(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for ch in input.chars() {
        if ch.is_ascii_whitespace() || ch == '=' || ch == '-' {
            continue;
        }
        let val = match ch.to_ascii_uppercase() {
            'A'..='Z' => (ch.to_ascii_uppercase() as u8 - b'A') as u32,
            '2'..='7' => (ch as u8 - b'2' + 26) as u32,
            _ => return Err("invalid base32 character in TOTP secret".into()),
        };
        buf = (buf << 5) | val;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Ok(out)
}

fn hmac_sha1(key: &[u8], msg: &[u8]) -> [u8; 20] {
    let mut k_block = [0_u8; 64];
    if key.len() > 64 {
        let h = sha1(key);
        k_block[..20].copy_from_slice(&h);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Vec::with_capacity(64 + msg.len());
    for b in k_block {
        inner.push(b ^ 0x36);
    }
    inner.extend_from_slice(msg);
    let inner_hash = sha1(&inner);
    let mut outer = Vec::with_capacity(84);
    for b in k_block {
        outer.push(b ^ 0x5c);
    }
    outer.extend_from_slice(&inner_hash);
    sha1(&outer)
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64) * 8;
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0_u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5a827999_u32),
                20..=39 => (b ^ c ^ d, 0x6ed9eba1_u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdc_u32),
                _ => (b ^ c ^ d, 0xca62c1d6_u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0_u8; 20];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}
