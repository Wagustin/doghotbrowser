use super::*;
use serde_json::json;

fn mk_view(title: &str, url: &str, text: serde_json::Value, els: serde_json::Value) -> View {
    serde_json::from_value(json!({
        "id": 1, "timestamp": "", "screen_width": 1280, "screen_height": 800,
        "state": "active", "focus": null, "scroll_x": 0, "scroll_y": 0, "scroll_height": 800,
        "url": url, "title": title, "elements": els, "text": text,
        "dialog": null, "pending": null
    }))
    .unwrap()
}

#[test]
fn formats_headings_links_and_dedupes() {
    let text = json!([
        {"x": 0, "y": 0, "role": "nav", "text": "Home About"},
        {"x": 0, "y": 10, "role": "h1", "text": "Main Heading"},
        {"x": 0, "y": 20, "role": "h2", "text": "Sub Heading"},
        {"x": 0, "y": 30, "role": "h5", "text": "Deep Heading"},
        {"x": 0, "y": 50, "role": "p", "text": "Body copy."},
        {"x": 0, "y": 60, "role": "p", "text": "Body copy."},
        {"x": 0, "y": 70, "role": "p", "text": "Cookie Policy"},
        {"x": 0, "y": 80, "role": "footer", "text": "Copyright 2026"}
    ]);
    let els = json!([
        {"id": 1, "role": "link", "name": "Sub Heading", "rect": {"x": 0, "y": 20, "width": 100, "height": 20}, "value": null, "href": "https://example.com/sub"},
        {"id": 2, "role": "link", "name": "Breaking portal headline story", "rect": {"x": 0, "y": 40, "width": 100, "height": 20}, "value": null, "href": "https://example.com/news/1"},
        {"id": 3, "role": "heading", "name": "Section Lead", "rect": {"x": 0, "y": 45, "width": 100, "height": 20}, "value": null},
        {"id": 4, "role": "link", "name": "Short", "rect": {"x": 0, "y": 46, "width": 100, "height": 20}, "value": null, "href": "https://example.com/s"}
    ]);
    let md = to_markdown(&mk_view("Example", "https://example.com", text, els));
    assert_eq!(
        md,
        "# Example\nURL: https://example.com\n\n# Main Heading\n\n## [Sub Heading](https://example.com/sub)\n\n#### Deep Heading\n\n- [Breaking portal headline story](https://example.com/news/1)\n\n## Section Lead\n\nBody copy."
    );
}

#[test]
fn truncates_on_utf8_boundary_within_limit() {
    let long = "é".repeat(12_000);
    let text = json!([{"x": 0, "y": 0, "role": "p", "text": long}]);
    let md = to_markdown(&mk_view("Long", "", text, json!([])));
    assert!(md.len() <= MAX_BYTES && md.ends_with("...[truncated]"));
}

#[test]
fn renders_table_rows_compactly_with_single_newlines() {
    let text = json!([
        {"x": 10, "y": 10, "role": "h2", "text": "Tipo de Cambio"},
        {"x": 10, "y": 40, "role": "tr", "text": "| Interbancario | 3,4720 | 3,4660 |"},
        {"x": 10, "y": 70, "role": "tr", "text": "| Cotizacion | 3,4730 | 3,4675 |"},
        {"x": 10, "y": 110, "role": "p", "text": "Fuente: BANK."}
    ]);
    let md = to_markdown(&mk_view(
        "BANK",
        "https://www.bank.example/",
        text,
        json!([]),
    ));
    assert!(
        md.contains("| Interbancario | 3,4720 | 3,4660 |\n| Cotizacion | 3,4730 | 3,4675 |"),
        "got:\n{md}"
    );
    assert!(md.contains("|\n\nFuente: BANK."), "got:\n{md}");
}

#[test]
fn separates_aside_and_right_rail_from_article_paragraphs() {
    let p1 = "Este es el primer parrafo largo de una noticia real en la ciudad con mas de ochenta caracteres.";
    let p2 = "Este es el segundo parrafo largo con detalles adicionales sobre la investigacion en curso.";
    let p3 = "Este es el tercer parrafo largo que confirma la estructura principal del articulo editorial.";
    let text = json!([
        {"x": 60, "y": 100, "role": "p", "text": p1},
        {"x": 850, "y": 140, "role": "aside", "text": "Nota recomendada lateral"},
        {"x": 60, "y": 200, "role": "p", "text": p2},
        {"x": 60, "y": 300, "role": "p", "text": p3}
    ]);
    let els = json!([
        {"id": 1, "role": "link", "name": "Otra noticia en columna derecha", "rect": {"x": 860, "y": 220, "width": 200, "height": 40}, "value": null, "href": "https://news.example/otra"}
    ]);
    let md = to_markdown(&mk_view("News", "https://news.example/nota", text, els));
    let (main, aside) = md
        .split_once("## Related / Sidebar")
        .expect("missing sidebar section");
    assert!(main.contains(p1) && main.contains(p2) && main.contains(p3));
    assert!(!main.contains("Nota recomendada lateral"));
    assert!(!main.contains("Otra noticia en columna derecha"));
    assert!(aside.contains("Nota recomendada lateral"));
    assert!(aside.contains("Otra noticia en columna derecha"));
}

#[test]
fn keeps_natural_order_on_multi_column_homepage() {
    let text = json!([
        {"x": 860, "y": 100, "role": "h2", "text": "Destacada derecha"}
    ]);
    let els = json!([
        {"id": 1, "role": "link", "name": "Titular columna izquierda portada", "rect": {"x": 60, "y": 80, "width": 300, "height": 30}, "value": null, "href": "https://ex.com/1"},
        {"id": 2, "role": "link", "name": "Titular columna derecha portada", "rect": {"x": 860, "y": 120, "width": 300, "height": 30}, "value": null, "href": "https://ex.com/2"}
    ]);
    let md = to_markdown(&mk_view("Portal", "https://ex.com", text, els));
    assert!(!md.contains("## Related / Sidebar"), "got:\n{md}");
}

#[test]
fn groups_side_by_side_tables_with_column_headings_without_deduping() {
    let text = json!([
        {"x": 134, "y": 1766, "role": "h3", "text": "TC Interbancario (USD)"},
        {"x": 134, "y": 1805, "role": "table", "text": "| Dic. 18 | Dic. 17 |\n| Mínimo | 3,4720 | 3,4660 |"},
        {"x": 482, "y": 1766, "role": "h3", "text": "Cotización (USD)"},
        {"x": 482, "y": 1805, "role": "table", "text": "| Dic. 18 | Dic. 17 |\n| Apertura | 3,4730 | 3,4675 |"},
        {"x": 830, "y": 1766, "role": "h3", "text": "(S/ por €)"},
        {"x": 830, "y": 1805, "role": "table", "text": "| Dic. 18 | Dic. 17 |\n| Cierre | 3,716 | 3,718 |"}
    ]);
    let md = to_markdown(&mk_view(
        "BANK",
        "https://www.bank.example/",
        text,
        json!([]),
    ));
    assert_eq!(md.matches("| Dic. 18 | Dic. 17 |").count(), 3, "got:\n{md}");
    assert!(
        md.contains("### TC Interbancario (USD)\n\n| Dic. 18 | Dic. 17 |\n| Mínimo"),
        "got:\n{md}"
    );
    assert!(
        md.contains("### Cotización (USD)\n\n| Dic. 18 | Dic. 17 |\n| Apertura"),
        "got:\n{md}"
    );
    assert!(
        md.contains("### (S/ por €)\n\n| Dic. 18 | Dic. 17 |\n| Cierre | 3,716"),
        "got:\n{md}"
    );
}

#[test]
fn drops_pre_h1_chrome_and_moves_widgets_beside_h1_to_sidebar() {
    let p1 = "Primer parrafo suficientemente largo de una noticia principal para activar el modo articulo.";
    let p2 =
        "Segundo parrafo suficientemente largo con informacion adicional sobre el reporte oficial.";
    let p3 =
        "Tercer parrafo suficientemente largo que cierra el cuerpo editorial principal de la nota.";
    let text = json!([
        {"x": 60, "y": 240, "role": "span", "text": "Sintoniza tu región"},
        {"x": 116, "y": 473, "role": "h1", "text": "Titular real de noticia"},
        {"x": 60, "y": 560, "role": "p", "text": p1},
        {"x": 60, "y": 640, "role": "p", "text": p2},
        {"x": 60, "y": 720, "role": "p", "text": p3}
    ]);
    let els = json!([
        {"id": 1, "role": "link", "name": "Barra superior ticker de portada", "rect": {"x": 200, "y": 350, "width": 160, "height": 20}, "value": null, "href": "https://news.example/t"},
        {"id": 2, "role": "heading", "name": "En Vivo", "rect": {"x": 960, "y": 500, "width": 100, "height": 24}, "value": null}
    ]);
    let md = to_markdown(&mk_view("News", "https://news.example/nota", text, els));
    let (main, aside) = md
        .split_once("## Related / Sidebar")
        .expect("missing sidebar");
    assert!(!main.contains("Sintoniza tu región"), "got:\n{main}");
    assert!(!main.contains("Barra superior ticker"), "got:\n{main}");
    assert!(!main.contains("En Vivo"), "got:\n{main}");
    assert!(
        main.contains("# Titular real de noticia") && main.contains(p1),
        "got:\n{main}"
    );
    assert!(aside.contains("En Vivo"), "got:\n{aside}");
}
