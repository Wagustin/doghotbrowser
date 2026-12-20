//! Compact TypeScript-style API catalog returned by `searchTools` and `GET /catalog`.

const ENTRIES: &[(&str, &str)] = &[
    (
        "view",
        "// [read] Page view string\ndoghot.view(opts?: { mode?: \"full\" | \"compact\" | \"delta\" | \"screenshot\"; budget?: number }): string;",
    ),
    (
        "viewJson",
        "// [read] Structured page view; stores snapshot so doghot.click(el.id) works\ndoghot.viewJson(opts?: { includeText?: boolean; budget?: number }): { scrollY: number; scrollHeight: number; dialog: string | null; pointer: [number, number]; elements: Array<{ id: number; role: string; name: string; x: number; y: number; w: number; h: number; value?: string }>; text?: Array<{ role: string; text: string; x: number; y: number }> };",
    ),
    (
        "tabs.list",
        "// [read] List live and parked tabs\ndoghot.tabs.list(): { targetInfos: any[]; parkedTabs: Array<{ title: string; url: string }> };",
    ),
    (
        "secrets.list",
        "// [read] Safe credential metadata only (never values)\ndoghot.secrets.list(): Array<{ id: string; origins: string[]; fields: string[]; require_approval: boolean }>;",
    ),
    (
        "rest.status",
        "// [read] Pending rest proposals\ndoghot.rest.status(): any[];",
    ),
    (
        "audit",
        "// [read] Recent secret-safe audit entries\ndoghot.audit(): Array<{ ts: number; source: string; tool: string; target: string; ok: boolean; ms: number; note: string }>;",
    ),
    (
        "navigate",
        "// [write] Navigate active tab (anti-SSRF guarded)\ndoghot.navigate(url: string): string;",
    ),
    (
        "click",
        "// [write] Real X11 human-path click on #id, numeric id, or \"x,y\"\ndoghot.click(target: number | string, opts?: { button?: string; count?: number }): string;",
    ),
    (
        "move",
        "// [write] Real X11 pointer move\ndoghot.move(target: number | string): string;",
    ),
    (
        "drag",
        "// [write] Real X11 drag\ndoghot.drag(from: number | string, to: number | string, holdMs?: number): string;",
    ),
    (
        "scroll",
        "// [write] Smooth scroll (|dy|>30 treated as pixels, else notches)\ndoghot.scroll(dy: number, opts?: { dx?: number; at?: number | string }): string;",
    ),
    (
        "type",
        "// [write] Real X11 keyboard typing (Unicode + optional clear)\ndoghot.type(text: string, opts?: { clear?: boolean; wpm?: number }): string;",
    ),
    (
        "key",
        "// [write] Key combo like Enter, ctrl+l, alt+Left, shift+Tab\ndoghot.key(combo: string): string;",
    ),
    (
        "wait",
        "// [write] Sleep in ms (max 30000)\ndoghot.wait(ms: number): string;",
    ),
    (
        "tabs.new",
        "// [write] Open new tab (parks background tabs)\ndoghot.tabs.new(url?: string): string;",
    ),
    (
        "tabs.activate",
        "// [write] Activate or unpark tab by index\ndoghot.tabs.activate(id: number): string;",
    ),
    (
        "tabs.close",
        "// [write] Close live or parked tab by index\ndoghot.tabs.close(id: number): string;",
    ),
    (
        "secrets.fill",
        "// [write] Origin-locked blind fill (may trigger human approval)\ndoghot.secrets.fill(id: string, field?: \"username\" | \"password\" | \"totp\"): string;",
    ),
    (
        "rest.answer",
        "// [write] Answer rest proposal with keep or close\ndoghot.rest.answer(id: string, answer: \"keep\" | \"close\"): string;",
    ),
    (
        "reset",
        "// [write] Reset browser tabs/cache to clean about:blank\ndoghot.reset(): string;",
    ),
];

const HINTS: &str = "\
JS Code Mode hints:
- Code runs inside `(function() { ... })()` — use `return` to emit your compact summary.
- `query` is strictly read-only (`view`, `viewJson`, `tabs.list`, `secrets.list`, `rest.status`, `audit`).
- `execute` unlocks navigation, X11 input, tabs, blind `secrets.fill`, and `reset`.
- Generic helpers: `doghot.call(name, args)` and `doghot.callJson(name, args)`.";

pub fn search_tools(query: Option<&str>) -> String {
    let q = query.unwrap_or("").trim().to_ascii_lowercase();
    let matched: Vec<&str> = ENTRIES
        .iter()
        .filter(|(name, sig)| {
            q.is_empty()
                || name.to_ascii_lowercase().contains(&q)
                || sig.to_ascii_lowercase().contains(&q)
        })
        .map(|(_, sig)| *sig)
        .collect();
    if matched.is_empty() {
        return format!("No matching doghot methods for \"{q}\".\n\n{HINTS}");
    }
    format!("{}\n\n{HINTS}", matched.join("\n"))
}
