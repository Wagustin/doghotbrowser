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
        let mut block_domains = parse_csv_env("DOGHOT_BLOCK_DOMAINS");
        // The agent holds the one time code, so its browser must not open its
        // own published viewer and act there as the person.
        let viewer = std::env::var("DOGHOT_VIEWER_URL").unwrap_or_default();
        if let Some(host) = viewer.trim().to_ascii_lowercase().strip_prefix("https://") {
            let host = host.split(['/', ':']).next().unwrap_or("");
            if !host.is_empty() {
                block_domains.push(host.to_owned());
            }
        }
        Self {
            allow_local,
            allow_domains: parse_csv_env("DOGHOT_ALLOW_DOMAINS"),
            block_domains,
        }
    }

    /// Checks where an open page is. Pages without an address of their own,
    /// such as `about:blank` or an error page, are fine.
    pub async fn check_page(&self, url: &str) -> Result<(), String> {
        let inner = url.strip_prefix("blob:").unwrap_or(url);
        let internal = ["about:", "data:", "chrome-error:", "chrome://new"];
        if inner.is_empty() || internal.iter().any(|prefix| inner.starts_with(prefix)) {
            return Ok(());
        }
        self.check_url_resolved(inner).await
    }

    /// `check_url` plus a DNS lookup, so a public name cannot point inside.
    pub async fn check_url_resolved(&self, raw: &str) -> Result<(), String> {
        self.check_url(raw)?;
        let url = raw.trim();
        let Some((scheme, rest)) = url.split_once("://") else {
            return Ok(());
        };
        if self.allow_local || !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
            return Ok(());
        }
        let Some(host) = extract_host(rest) else {
            return Ok(());
        };
        let allowed = std::env::var("DOGHOT_ALLOW_PRIVATE_HOSTS").unwrap_or_default();
        if allowed
            .split(',')
            .any(|h| h.trim().eq_ignore_ascii_case(&host))
        {
            return Ok(());
        }
        // A failed lookup is left to the browser, which reports it.
        let lookup = tokio::net::lookup_host((host.as_str(), 443));
        let Ok(Ok(addresses)) =
            tokio::time::timeout(std::time::Duration::from_secs(3), lookup).await
        else {
            return Ok(());
        };
        for address in addresses {
            if is_restricted_host(&address.ip().to_string()) {
                return Err(format!(
                    "blocked host '{host}': it resolves to an internal address (anti-SSRF)"
                ));
            }
        }
        Ok(())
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
        // The browser reads these as something else than what is checked here.
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let disguised = |c: char| (c.is_numeric() && !c.is_ascii_digit()) || "。．｡".contains(c);
        let host = authority.rsplit('@').next().unwrap_or_default();
        if authority.contains('\\') || host.contains('%') || host.chars().any(disguised) {
            return Err(format!("blocked URL with a disguised host: {url}"));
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
    // "localhost." names the same host as "localhost".
    let host_port = host_port.replace(".:", ":");
    let host_port = host_port.trim_end_matches('.');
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

/// Reads IPv4 the way browsers do (`inet_aton`): one to four parts, decimal, octal or hex,
/// where the last part fills every remaining byte, so `127.1` is `127.0.0.1`.
fn parse_loose_ipv4(host: &str) -> Option<Ipv4Addr> {
    let parts: Vec<&str> = host.strip_suffix('.').unwrap_or(host).split('.').collect();
    if parts.len() > 4 {
        return None;
    }
    let numbers = parts
        .iter()
        .map(|part| {
            let (digits, radix) = if let Some(hex) = part.strip_prefix("0x") {
                // A bare `0x` is zero to the browser.
                (if hex.is_empty() { "0" } else { hex }, 16)
            } else if part.len() > 1 && part.starts_with('0') {
                (&part[1..], 8)
            } else {
                (*part, 10)
            };
            u32::from_str_radix(digits, radix).ok()
        })
        .collect::<Option<Vec<u32>>>()?;
    let (last, head) = numbers.split_last()?;
    let last_bits = 8 * (4 - head.len() as u32);
    if head.iter().any(|&n| n > 255) || u64::from(*last) >= 1_u64 << last_bits {
        return None;
    }
    let mut value = *last;
    for (index, &n) in head.iter().enumerate() {
        value |= n << (24 - 8 * index);
    }
    Some(Ipv4Addr::from(value))
}

fn is_restricted_ipv4(v4: Ipv4Addr) -> bool {
    let [first, second, ..] = v4.octets();
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || v4.is_documentation()
        // Carrier-grade NAT, also used by VPN overlays.
        || (first == 100 && (64..128).contains(&second))
}

fn is_restricted_host(host: &str) -> bool {
    if host == "localhost"
        || host.ends_with(".localhost")
        || host == "metadata.google.internal"
        || host == "metadata.goog"
    {
        return true;
    }
    if let Some(v4) = parse_loose_ipv4(host) {
        return is_restricted_ipv4(v4);
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => is_restricted_ipv4(v4),
        Ok(IpAddr::V6(v6)) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_restricted_ipv4(v4);
            }
            let seg0 = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || (seg0 & 0xfe00) == 0xfc00
                || (seg0 & 0xffc0) == 0xfe80
        }
        Err(_) => false,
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
            "http://127.1/",
            "http://0x7f.1/",
            "http://0177.0.0.1/",
            "http://2130706433/",
            "http://[::ffff:127.0.0.1]/",
            "http://100.100.1.1/",
            "http://0x/",
            "http://0x7f.0x.0x.1/",
        ] {
            assert!(p.check_url(bad).is_err(), "expected block for {bad}");
        }
        assert!(p.check_url("https://quotes.example").is_ok());
        assert!(p.check_url("http://8.8.8.8/").is_ok());
        assert!(p.check_url("http://100.200.1.1/").is_ok());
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

    #[tokio::test]
    async fn names_that_resolve_inside_are_blocked() {
        let policy = NetPolicy {
            allow_local: false,
            allow_domains: vec![],
            block_domains: vec![],
        };
        assert!(policy.check_url("http://localhost./").is_err());
        // Ubuntu lists this name in /etc/hosts as ::1.
        assert!(policy
            .check_url_resolved("http://ip6-localhost/")
            .await
            .is_err());
    }
}
