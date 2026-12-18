/// Convert a Unicode character to its X11 keysym.
pub fn keysym_for_char(c: char) -> u32 {
    match c {
        '\n' => 0xff0d,
        '\t' => 0xff09,
        '\u{20}'..='\u{7e}' | '\u{a0}'..='\u{ff}' => c as u32,
        _ => 0x0100_0000 | c as u32,
    }
}

/// Parse a key or modifier combination such as `ctrl+shift+t`.
pub fn parse_combo(s: &str) -> Result<Vec<u32>, String> {
    let parts: Vec<_> = s.split('+').collect();
    if parts.is_empty() || parts.iter().any(|part| part.is_empty()) {
        return Err("combo cannot be empty".into());
    }
    let mut modifiers = Vec::new();
    let mut key = None;
    for (index, part) in parts.iter().enumerate() {
        let name = part.to_ascii_lowercase();
        let modifier = match name.as_str() {
            "ctrl" | "control" => Some(0xffe3),
            "shift" => Some(0xffe1),
            "alt" => Some(0xffe9),
            "meta" | "super" | "cmd" => Some(0xffeb),
            _ => None,
        };
        if let Some(symbol) = modifier {
            if index + 1 == parts.len() {
                return Err("combo must end with a key".into());
            }
            modifiers.push(symbol);
            continue;
        }
        if index + 1 != parts.len() {
            return Err(format!("unknown modifier: {part}"));
        }
        let symbol = match name.as_str() {
            "enter" | "return" => 0xff0d,
            "tab" => 0xff09,
            "escape" | "esc" => 0xff1b,
            "backspace" => 0xff08,
            "delete" => 0xffff,
            "home" => 0xff50,
            "end" => 0xff57,
            "pageup" => 0xff55,
            "pagedown" => 0xff56,
            "left" | "arrowleft" => 0xff51,
            "up" | "arrowup" => 0xff52,
            "right" | "arrowright" => 0xff53,
            "down" | "arrowdown" => 0xff54,
            "space" => 0x20,
            _ if name.len() >= 2 && name.starts_with('f') => {
                let number = name[1..].parse::<u32>().ok();
                match number.filter(|n| (1..=12).contains(n)) {
                    Some(n) => 0xffbd + n,
                    None => return Err(format!("unknown key: {part}")),
                }
            }
            _ => {
                let mut chars = part.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => keysym_for_char(if modifiers.is_empty() {
                        c
                    } else {
                        c.to_lowercase().next().unwrap_or(c)
                    }),
                    _ => return Err(format!("unknown key: {part}")),
                }
            }
        };
        key = Some(symbol);
    }
    let mut result = modifiers;
    result.push(key.ok_or_else(|| "combo must contain a key".to_string())?);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_combos_and_unicode() {
        assert_eq!(parse_combo("ctrl+l").unwrap(), [0xffe3, 0x6c]);
        assert_eq!(parse_combo("Enter").unwrap(), [0xff0d]);
        assert_eq!(parse_combo("alt+Left").unwrap(), [0xffe9, 0xff51]);
        assert_eq!(parse_combo("shift+Tab").unwrap(), [0xffe1, 0xff09]);
        assert_eq!(parse_combo("ctrl+shift+t").unwrap(), [0xffe3, 0xffe1, 0x74]);
        assert_eq!(keysym_for_char('ñ'), 0xf1);
        assert_eq!(keysym_for_char('€'), 0x0100_20ac);
        assert!(parse_combo("foo+bar").is_err());
    }
}
