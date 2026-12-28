//! Compact TypeScript-style API catalog returned by `searchTools` and `GET /catalog`.

const ENTRIES: &[(&str, &str)] = &[
    (
        "view",
        "// [read] Page view string\ndoghot.view(opts?: { mode?: \"full\" | \"compact\" | \"delta\" | \"screenshot\"; budget?: number }): string;",
    ),
    (
        "viewJson",
        "// [read] Structured view (scope=\"page\" includes offscreen elements)\ndoghot.viewJson(opts?: { scope?: \"viewport\" | \"page\"; includeText?: boolean; budget?: number }): { url: string; title: string; scrollY: number; scrollHeight: number; dialog: string | null; pointer: [number, number]; elements: Array<{ id: number; role: string; name: string; x: number; y: number; w: number; h: number; value?: string; href?: string; offscreen?: boolean }>; text?: Array<{ role: string; text: string; x: number; y: number }> };",
    ),
    ("url", "// [read] Current page URL\ndoghot.url(): string;"),
    ("title", "// [read] Current page title\ndoghot.title(): string;"),
    ("read", "// [read] Full-page Markdown summary\ndoghot.read(opts?: object): string;"),
    (
        "find",
        "// [read] Resolve one element (viewport first, falls back to full page)\ndoghot.find(sel: string | { role?: string; name?: string; text?: string; nth?: number; scope?: \"viewport\" | \"page\" }, opts?: { scope?: \"viewport\" | \"page\" }): { id: number; role: string; name: string; x: number; y: number; w: number; h: number; value?: string; href?: string; offscreen?: boolean };",
    ),
    (
        "findAll",
        "// [read] Resolve all matching elements (defaults to full page)\ndoghot.findAll(sel: string | { role?: string; name?: string; text?: string; scope?: \"viewport\" | \"page\" }, opts?: { scope?: \"viewport\" | \"page\" }): Array<{ id: number; role: string; name: string; x: number; y: number; w: number; h: number; value?: string; href?: string; offscreen?: boolean }>;",
    ),
    (
        "waitFor",
        "// [read] Wait for urlIncludes, gone, role, name, or text\ndoghot.waitFor(cond: string | { urlIncludes?: string; gone?: object; role?: string; name?: string; text?: string; nth?: number }, opts?: { timeout?: number }): { matched: string; url?: string; element?: object; text?: string };",
    ),
    (
        "tabs.list",
        "// [read] List tabs. Live ones keep their page and forms; parked: true means closed and saved only as a link\ndoghot.tabs.list(): { targetInfos: any[]; parkedTabs: Array<{ title: string; url: string }> };",
    ),
    (
        "secrets.list",
        "// [read] Safe credential metadata only (never values)\ndoghot.secrets.list(): Array<{ id: string; origins: string[]; fields: string[]; require_approval: boolean }>;",
    ),
    ("rest.status", "// [read] Pending rest proposals\ndoghot.rest.status(): any[];"),
    (
        "audit",
        "// [read] Recent secret-safe audit entries\ndoghot.audit(): Array<{ ts: number; source: string; tool: string; target: string; ok: boolean; ms: number; note: string }>;",
    ),
    (
        "downloads",
        "// [read] Files in the download dir (DOGHOT_DOWNLOAD_DIR), name and size\ndoghot.downloads(): Array<{ name: string; size: number }>;",
    ),
    (
        "recipes",
        "// [read/write] Saved JS recipes (list/get read-only; save/delete write)\ndoghot.recipes.list(): Array<{ name: string; desc: string; updated_ts: number }>;\ndoghot.recipes.get(name: string): string;\ndoghot.recipes.save(name: string, code: string, desc?: string): { saved: string; desc: string; updated_ts: number };\ndoghot.recipes.delete(name: string): { deleted: boolean; name: string };\ndoghot.recipes.run(name: string, params?: object): any;",
    ),
    (
        "navigate",
        "// [write] Navigate active tab (anti-SSRF guarded), auto-waits for load and JS hydration\ndoghot.navigate(url: string, opts?: { wait?: \"load\" | \"none\"; timeout?: number }): { ok: boolean; url: string; title: string; ms: number; dialog: string | null; blocked?: \"cloudflare\" | \"vignette\" | null };",
    ),
    (
        "click",
        "// [write] Smart X11 click on #id, id, \"x,y\", or locator; auto-scrolls, auto-waits, settles & recovers #google_vignette\ndoghot.click(target: number | string | { role?: string; name?: string; text?: string; nth?: number }, opts?: { button?: string; count?: number; timeout?: number; followTab?: boolean }): Effect;",
    ),
    (
        "fill",
        "// [write] Smart X11 click + clear + type into target or locator; auto-waits & settles; ambiguous role-only locators fail fast with matching candidates (pass name/text or nth when multiple inputs exist)\ndoghot.fill(target: number | string | { role?: string; name?: string; text?: string; nth?: number }, text: string, opts?: { clear?: boolean; wpm?: number; timeout?: number }): Effect;",
    ),
    (
        "dismissCookies",
        "// [write] Multi-pass cookie/popup/modal dismissal with Escape fallback (alias: doghot.dismissPopups())\ndoghot.dismissCookies(): { dismissed: boolean; count: number; method?: string } & Partial<Effect>;",
    ),
    ("move", "// [write] Real X11 pointer move\ndoghot.move(target: number | string): string;"),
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
        "dialog",
        "// [write] Accept or dismiss an open JavaScript dialog (alert, confirm, prompt, beforeunload)\ndoghot.dialog(accept: boolean, text?: string): string;",
    ),
    ("wait", "// [write] Sleep in ms (max 30000)\ndoghot.wait(ms: number): string;"),
    (
        "tabs.new",
        "// [write] Open a tab and switch to it. The others stay open with their forms, up to a maximum; past it this fails and closes nothing\ndoghot.tabs.new(url?: string): string;",
    ),
    (
        "tabs.activate",
        "// [write] Switch to a tab by targetId (preferred) or index\ndoghot.tabs.activate(id: string | number): string;",
    ),
    (
        "tabs.close",
        "// [write] Close a tab by targetId (preferred) or index\ndoghot.tabs.close(id: string | number): string;",
    ),
    (
        "secrets.fill",
        "// [write] Origin-locked blind fill; scrolls to the field by itself (may trigger human approval)\ndoghot.secrets.fill(id: string, field: \"username\" | \"password\" | \"totp\", target: string): string; // target is the #id of the input in the current view",
    ),
    (
        "rest.answer",
        "// [write] Answer rest proposal with keep or close\ndoghot.rest.answer(id: string, answer: \"keep\" | \"close\"): string;",
    ),
    (
        "upload",
        "// [write] Attach a file from the upload dir (DOGHOT_UPLOAD_DIR) to a file input\ndoghot.upload(target: number | string, path: string): string; // target: #id of the input or its button; \"file:0\" picks a hidden input by position",
    ),
    ("reset", "// [write] Closes EVERY tab and loses their forms; never while the person still needs them\ndoghot.reset(): string;"),
    (
        "handoff",
        "// [write] Ask a person for help (CAPTCHA, 2FA code, payment, approval_needed, refused or expired approval), or with {watch: true} let them look when they ask to see what you do. Send them only the url (opening it signs them in, it works once). Write the reason in the person's language. For help end your turn; when watching, keep working. One link shows all open tabs: open them all first, then ask once and list what to do in each.\ndoghot.handoff(reason: string, opts?: { watch?: boolean }): { url: string; expiresInSecs: number; next: string };",
    ),
    (
        "helpers",
        "// [prelude] Error wrapper, Effect type, and ergonomic aliases\ntype Effect = { ok: boolean; action: string; url: string; urlChanged: boolean; title: string; dialog: string | null; blocked?: \"cloudflare\" | \"vignette\" | null; interstitialDismissed?: boolean; newTabs?: Array<{ id: number; url: string; title: string }>; added: any[]; removed: number };\ndoghot.try(fn: () => any): { ok: true; value: any } | { ok: false; error: string };\ndoghot.dismissPopups(): { dismissed: boolean; count: number; method?: string } & Partial<Effect>;\ndoghot.clickByText(text: string, opts?: object): Effect;\ndoghot.typeInto(target: any, text: string, opts?: object): Effect;\ndoghot.waitForText(text: string, opts?: { timeout?: number }): any;\ndoghot.waitForElement(sel: any, opts?: { timeout?: number }): any;\ndoghot.waitForNavigation(urlIncludes?: string, opts?: { timeout?: number }): any;",
    ),
];

const HINTS: &str = "\
JS Code Mode hints:
- \"[stored secret hidden by doghot]\" means the text matched a stored secret, not that it was typed wrong.
- Code runs inside `(function() { ... })()` — use `return` to emit your compact summary.
- `query` is strictly read-only (`view`, `viewJson`, `url`, `title`, `read`, `find`, `findAll`, `waitFor`, `tabs.list`, `secrets.list`, `rest.status`, `audit`, `downloads`, `recipes.list`, `recipes.get`).
- `execute` unlocks navigation, smart X11 `click`/`fill`/`dismissCookies`, input, `dialog`, `upload`, tabs, blind `secrets.fill`, `recipes.save`/`delete`, `reset` and `handoff`.
- Generic helpers: `doghot.call(name, args)` and `doghot.callJson(name, args)`.

// Canonical 1-turn example (zero manual wait(); pass name/text when multiple inputs exist):
doghot.navigate(\"https://example.com\");
doghot.dismissCookies();
doghot.fill({ role: \"combobox\", name: \"Search\" }, \"query\");
doghot.click({ role: \"option\", text: \"Result\" });
return { url: doghot.url(), title: doghot.title(), md: doghot.read().slice(0, 3000) };";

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
    // The hints are long and do not change: send them only with the full list.
    if q.is_empty() {
        format!("{}\n\n{HINTS}", matched.join("\n"))
    } else {
        matched.join("\n")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn tabs_say_they_stay_open() {
        assert!(super::search_tools(Some("tabs")).contains("stay open"));
    }
}
