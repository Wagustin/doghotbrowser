use super::*;
use doghot_proto::RestState;

fn mk_view(url: &str, title: &str) -> View {
    View {
        id: 1,
        timestamp: "".into(),
        url: url.into(),
        title: title.into(),
        screen_width: 1280,
        screen_height: 800,
        state: RestState::Active,
        focus: None,
        scroll_x: 0,
        scroll_y: 0,
        scroll_height: 800,
        tabs: vec![],
        elements: vec![],
        text: vec![],
        dialog: None,
        pending: None,
    }
}

#[test]
fn detects_vignette_and_keeps_url_changed_false() {
    let prev = mk_view("https://news.example/", "News");
    let vig = mk_view("https://news.example/#google_vignette", "News");
    let cf = mk_view("https://law.example/", "Just a moment...");
    assert!(is_vignette_url(&vig.url));
    assert!(is_vignette_redirect(&prev.url, &vig.url));
    assert!(!is_vignette_redirect("https://a.pe/", &vig.url));
    assert_eq!(detect_block(&vig), Some("vignette"));
    assert_eq!(detect_block(&cf), Some("cloudflare"));
    let eff = build_effect("click", Some(&prev), &vig);
    assert_eq!(eff["urlChanged"], false);
    assert_eq!(eff["blocked"], "vignette");
}
