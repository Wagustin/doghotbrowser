use crate::{RestState, State, View};

impl View {
    pub fn to_lines(&self) -> String {
        let focus = self
            .focus
            .map_or_else(|| "none".to_owned(), |id| format!("#{id}"));
        let mut out = format!(
            "@view {} t={} screen={}x{} state={} focus={} scroll={},{}{}{}\n",
            self.id,
            self.timestamp,
            self.screen_width,
            self.screen_height,
            self.state,
            focus,
            self.scroll_x,
            self.scroll_y,
            "/",
            self.scroll_height
        );
        for tab in &self.tabs {
            let star = if tab.active { "*" } else { "" };
            let states = states(&tab.states);
            out.push_str(&format!(
                "tab {}{} \"{}\" {}{}\n",
                tab.id,
                star,
                escape(&tab.title),
                tab.origin,
                states
            ));
        }
        for el in &self.elements {
            let states = states(&el.states);
            let value = el
                .value
                .as_ref()
                .map_or(String::new(), |v| format!(" = \"{}\"", escape(v)));
            out.push_str(&format!(
                "#{} {} \"{}\" {},{},{},{}{}{}\n",
                el.id,
                el.role,
                escape(&el.name),
                el.rect.x,
                el.rect.y,
                el.rect.width,
                el.rect.height,
                states,
                value
            ));
        }
        for block in &self.text {
            out.push_str(&format!(
                "txt {},{} {} \"{}\"\n",
                block.x,
                block.y,
                block.role,
                escape(&block.text)
            ));
        }
        out.push_str(&format!(
            "dlg {}\n",
            self.dialog.as_deref().unwrap_or("none")
        ));
        if let Some(pending) = &self.pending {
            out.push_str(pending);
            out.push('\n');
        }
        out
    }
    pub fn to_svg(&self) -> String {
        let mut out = format!(
            "<svg viewBox=\"0 0 {} {}\" data-view=\"{}\">",
            self.screen_width, self.screen_height, self.id
        );
        for e in &self.elements {
            let class = format!(
                "{}{}",
                e.role,
                if e.states.contains(&State::Focused) {
                    " focused"
                } else {
                    ""
                }
            );
            let baseline = if e.role == "searchbox" { 4 } else { 3 };
            out.push_str(&format!("<rect id=\"e{}\" class=\"{}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/><text x=\"{}\" y=\"{}\">{} {}</text>", e.id, class, e.rect.x, e.rect.y, e.rect.width, e.rect.height, e.rect.x, e.rect.y + e.rect.height as i32 - baseline, e.id, xml(&e.name)));
        }
        out.push_str("</svg>");
        out
    }
}
fn states(values: &[State]) -> String {
    if values.is_empty() {
        String::new()
    } else {
        format!(
            " [{}]",
            values
                .iter()
                .map(|s| format!("{s:?}").to_lowercase())
                .collect::<Vec<_>>()
                .join(",")
        )
    }
}
fn escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}
fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
impl std::fmt::Display for RestState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}",
            match self {
                Self::Active => "active",
                Self::Light => "light",
                Self::Deep => "deep",
            }
        )
    }
}
