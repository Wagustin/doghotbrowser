//! Network destination policy (Anti-SSRF + optional domain allow/block lists).
use std::net::{IpAddr, Ipv4Addr};

#[derive(Clone, Debug, Default)]
pub struct NetPolicy {
    pub allow_local: bool,
    pub allow_domains: Vec<String>,
    pub block_domains: Vec<String>,
}

impl NetPolicy {
    pub fn from_env() -> Self {
        let allow_local = std::env::var("DOGHOT_ALLOW_LOCAL").ok().is_some_and(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        });
        Self {
            allow_local,
            allow_domains: parse_csv_env("DOGHOT_ALLOW_DOMAINS"),
            block_domains: parse_csv_env("DOGHOT_BLOCK_DOMAINS"),
        }
    }

    pub fn check_url(&self, raw: &str) -> Result<(), String> {
        let url = raw.trim();
        if url.is_empty() || url == "about:blank" || url.starts_with("data:text/html") {
            return Ok(());
        }
        let Some((scheme_raw, rest)) = url.split_once("://") else {
            return Err(format!("blocked URL without scheme: {url}"));
        };
        let scheme = scheme_raw.to_ascii_lowercase();
        if scheme == "file" {
            return if self.allow_local {
                Ok(())
            } else {
                Err("blocked file:// URL (set DOGHOT_ALLOW_LOCAL=1 to allow)".into())
            };
        }
        if scheme != "http" && scheme != "https" {
            return Err(format!("blocked unsupported URL scheme '{scheme}'"));
        }
        let host = extract_host(rest).ok_or_else(|| "blocked URL with invalid host".to_owned())?;
        if !self.allow_local && is_restricted_host(&host) {
            return Err(format!(
                "blocked internal/metadata host '{host}' (anti-SSRF)"
            ));
        }
        if self.block_domains.iter().any(|d| host_matches(&host, d)) {
            return Err(format!("blocked domain '{host}' by DOGHOT_BLOCK_DOMAINS"));
        }
        if !self.allow_domains.is_empty()
            && !self.allow_domains.iter().any(|d| host_matches(&host, d))
        {
            return Err(format!("host '{host}' not in DOGHOT_ALLOW_DOMAINS"));
        }
        Ok(())
    }
}

fn parse_csv_env(name: &str) -> Vec<String> {
    std::env::var(name)
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

fn extract_host(after_scheme: &str) -> Option<String> {
    let authority = after_scheme.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next()?;
    if host_port.is_empty() {
        return None;
    }
    let host = if let Some(rest) = host_port.strip_prefix('[') {
        rest.split(']').next()?
    } else {
        host_port.split(':').next()?
    };
    let lower = host.trim().to_ascii_lowercase();
    (!lower.is_empty()).then_some(lower)
}

fn normalize_ipv4(host: &str) -> Option<IpAddr> {
    // Try decimal integer form (32-bit number representing IPv4, e.g., 2130706433 = 127.0.0.1)
    if let Ok(val) = host.trim().parse::<u32>() {
        return Some(IpAddr::V4(Ipv4Addr::from(val)));
    }
    // Try short IPv4 form: "127.1" -> "127.0.0.1" or "0x7f.1" -> "127.0.0.1"
    // Only normalize if host contains dots and parts look like IP octets (numeric or 0x hex, no alpha)
    if host.contains('.') {
        let parts: Vec<&str> = host.split('.').collect();
        // Check if all parts are purely numeric or hex (no alphabetic chars = not a domain name)
        let all_ip_parts = parts.iter().all(|p| {
            p.chars().all(|c| c.is_ascii_digit()) || p.starts_with("0x") || p.starts_with("0X")
        });
        if all_ip_parts && !parts.is_empty() && parts.len() <= 4 {
            let mut padded = [0u16; 4];
            let len = parts.len().min(4);
            // Fill from the right: last part -> last octet, etc.
            for (i, part) in parts.iter().enumerate() {
                let idx = 4 - len + i;
                if idx < 4 {
                    let val = if part.starts_with("0x") || part.starts_with("0X") {
                        u16::from_str_radix(&part[2..], 16).unwrap_or(0)
                    } else {
                        part.parse::<u16>().unwrap_or(0)
                    };
                    padded[idx] = val;
                }
            }
            return Some(IpAddr::V4(Ipv4Addr::new(
                padded[0] as u8,
                padded[1] as u8,
                padded[2] as u8,
                padded[3] as u8,
            )));
        }
    }
    // Try IPv4-mapped IPv6 form: "[::ffff:127.0.0.1]"
    // (handled by the IpAddr parse below for full [::ffff:127.0.0.1] addresses)
    None
}

fn is_restricted_host(host: &str) -> bool {
    if host == "localhost"
        || host.ends_with(".localhost")
        || host == "metadata.google.internal"
        || host == "metadata.goog"
    {
        return true;
    }
    // First try normalizing short/hex IPv4 forms
    if let Some(ip) = normalize_ipv4(host) {
        match ip {
            IpAddr::V4(v4) => {
                return v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_broadcast()
                    || v4.is_documentation();
            }
            IpAddr::V6(v6) => {
                let seg0 = v6.segments()[0];
                return v6.is_loopback()
                    || v6.is_unspecified()
                    || (seg0 & 0xfe00) == 0xfc00
                    || (seg0 & 0xffc0) == 0xfe80;
            }
        }
    }
    // Fall back to direct parse (handles full IPv6, [::ffff:127.0.0.1] etc.)
    let Ok(ip) = host.parse::<IpAddr>() else {
        return false;
    };
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_documentation()
        }
        IpAddr::V6(v6) => {
            let seg0 = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || (seg0 & 0xfe00) == 0xfc00
                || (seg0 & 0xffc0) == 0xfe80
        }
    }
}

pub(super) fn host_matches(host: &str, domain: &str) -> bool {
    host == domain
        || host
            .strip_suffix(domain)
            .is_some_and(|prefix| prefix.ends_with('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_ssrf_metadata_private_and_file_by_default() {
        let p = NetPolicy::default();
        for bad in [
            "http://169.254.169.254/computeMetadata/v1/",
            "http://metadata.google.internal/",
            "file:///etc/passwd",
            "http://127.0.0.1:7300/",
            "http://10.0.0.1/",
            "http://192.168.1.5/",
            "http://[::1]:7300/",
            "javascript:alert(1)",
            "chrome://settings",
        ] {
            assert!(p.check_url(bad).is_err(), "expected block for {bad}");
        }
        assert!(p.check_url("https://quotes.example").is_ok());
        assert!(p.check_url("about:blank").is_ok());
        assert!(p.check_url("data:text/html,<h1>ok</h1>").is_ok());
    }

    #[test]
    fn enforces_allow_block_domains_and_allow_local() {
        let p = NetPolicy {
            allow_local: false,
            allow_domains: vec!["quotes.example".into()],
            block_domains: vec!["ads.quotes.example".into()],
        };
        assert!(p.check_url("https://quotes.example/explorer").is_ok());
        assert!(p.check_url("https://api.quotes.example/").is_ok());
        assert!(p.check_url("https://ads.quotes.example/").is_err());
        assert!(p.check_url("https://example.com/").is_err());

        let local = NetPolicy {
            allow_local: true,
            ..Default::default()
        };
        assert!(local.check_url("http://127.0.0.1:7300/").is_ok());
        assert!(local.check_url("file:///tmp/page.html").is_ok());
    }
}
