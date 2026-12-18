pub(super) fn parse_duration(s: &str) -> Result<u64, String> {
    let (number, unit) = ["ms", "s", "m", "h"]
        .iter()
        .find_map(|unit| s.strip_suffix(unit).map(|n| (n, *unit)))
        .unwrap_or((s, "s"));
    let value: u64 = number
        .parse()
        .map_err(|_| format!("invalid duration '{s}'"))?;
    value
        .checked_mul(match unit {
            "ms" => 1,
            "s" => 1_000,
            "m" => 60_000,
            "h" => 3_600_000,
            _ => 1,
        })
        .ok_or_else(|| format!("duration '{s}' is too large"))
}

#[cfg(test)]
mod tests {
    use super::parse_duration;

    #[test]
    fn parses_supported_units_and_bare_seconds() {
        for (input, expected) in [
            ("500ms", 500),
            ("10s", 10_000),
            ("5m", 300_000),
            ("1h", 3_600_000),
            ("12", 12_000),
        ] {
            assert_eq!(parse_duration(input).unwrap(), expected);
        }
    }

    #[test]
    fn rejects_invalid_and_overflowing_durations() {
        for input in ["", "ms", "1d", "-2s", "18446744073709551615s"] {
            assert!(parse_duration(input).is_err(), "accepted {input}");
        }
    }
}
