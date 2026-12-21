const { test, expect } = require("@playwright/test");

test("viewer submits human token and requests control", async ({ page }) => {
  await page.route("**/status", (route) =>
    route.fulfill({ json: { state: "active", rest: "awake", human_in_control: false, proposals: [] } }),
  );
  await page.route("**/control", async (route) => {
    expect(route.request().headers().authorization).toBe("Bearer test-human-token");
    await route.fulfill({ status: 200, body: "ok" });
  });
  await page.goto("http://127.0.0.1:4173/");
  await page.locator("#token").fill("test-human-token");
  await page.getByRole("button", { name: "Tomar control" }).click();
  await expect(page.locator("#status")).toHaveText("Control humano activo");
  await expect(page.locator("#connection")).toHaveText("Conectado");
  await expect(page.locator("#desktop")).toHaveAttribute("src", /autoconnect=true/);
});

test("invalid token receives HTTP 401", async ({ page }) => {
  await page.route("**/status", (route) => route.fulfill({ json: {} }));
  await page.route("**/control", (route) => route.fulfill({ status: 401 }));
  await page.goto("http://127.0.0.1:4173/");
  await page.locator("#token").fill("invalid");
  await page.getByRole("button", { name: "Tomar control" }).click();
  await expect(page.locator("#status")).toHaveText("Token incorrecto (401)");
});

test("viewer reads authenticated approvals and shows their origin", async ({ page }) => {
  await page.route("**/status", (route) => route.fulfill({ json: { healthy: true } }));
  await page.route("**/approvals", async (route) => {
    expect(route.request().headers().authorization).toBe("Bearer test-human-token");
    await route.fulfill({ json: [{ id: "0123456789abcdef0123456789abcdef", action: "click", origin: "https://bank.example", detail: "Continue", created_at: 1 }] });
  });
  await page.route("**/audit", (route) => route.fulfill({ json: [] }));
  await page.goto("http://127.0.0.1:4173/");
  await page.locator("#token").fill("test-human-token");
  await expect(page.locator("#approvals")).toContainText("https://bank.example");
});
