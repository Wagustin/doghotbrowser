#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ServerMode {
    #[cfg_attr(feature = "code-js", default)]
    CodeJs,
    #[cfg_attr(not(feature = "code-js"), default)]
    Classic,
}

impl ServerMode {
    pub fn parse(raw: Option<&str>) -> Self {
        let s = raw.unwrap_or("").trim();
        if s.eq_ignore_ascii_case("classic") {
            return Self::Classic;
        }
        #[cfg(feature = "code-js")]
        if s.is_empty() || s.eq_ignore_ascii_case("code") || s.eq_ignore_ascii_case("code-js") {
            return Self::CodeJs;
        }
        Self::default()
    }

    pub fn from_env() -> Self {
        Self::parse(std::env::var("DOGHOT_MODE").ok().as_deref())
    }
}
