use doghot_proto::{Element, Rect, RestState, State, TextBlock, View};

fn example() -> View {
    View {
        id: 1,
        timestamp: "2026-12-18T14:03:11Z".into(),
        screen_width: 1280,
        screen_height: 800,
        state: RestState::Active,
        focus: Some(7),
        scroll_x: 0,
        scroll_y: 1240,
        scroll_height: 9800,
        url: String::new(),
        title: String::new(),
        tabs: vec![],
        elements: vec![
            Element {
                id: 1,
                role: "button".into(),
                name: "Main menu".into(),
                rect: Rect {
                    x: 38,
                    y: 217,
                    width: 32,
                    height: 32,
                },
                states: vec![],
                value: None,
                href: None,
            },
            Element {
                id: 7,
                role: "searchbox".into(),
                name: "Search Wikipedia".into(),
                rect: Rect {
                    x: 400,
                    y: 214,
                    width: 380,
                    height: 34,
                },
                states: vec![State::Focused],
                value: None,
                href: None,
            },
        ],
        text: vec![TextBlock {
            x: 62,
            y: 300,
            role: "h1".into(),
            text: "Rust (programming language)".into(),
        }],
        dialog: None,
        pending: None,
    }
}

#[test]
fn lines_match_golden() {
    assert_eq!(
        example().to_lines(),
        include_str!("golden/view_example.txt")
    );
}
#[test]
fn svg_matches_golden() {
    assert_eq!(example().to_svg(), include_str!("golden/view_example.svg"));
}
