import { test, expect } from "@playwright/test";

for (const [width, height] of [
  [900, 640],
  [750, 545],
]) {
  test("desktop " + width, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height });
    await page.addInitScript(() => {
      const now = Math.floor(Date.now() / 1000);
      const fixture = {
        active: true,
        diagnostics: { physical: true, tunnel: true, session: "online" },
        configured: true,
        remember: false,
        zone: "teaching",
        config: {
          zone: "auto",
          auto_guard: true,
          interval: 60,
          timeout: 5,
          auth_timeout: 10,
        },
        state: "Online",
        last_check: now,
        next_check: now + 60,
        online_since: now - 8701,
        latency_ms: 12,
        username: "test",
        has_secret: true,
        network_id: "network",
      };
      Object.assign(window, {
        __TAURI_INTERNALS__: {
          transformCallback: () => 1,
          invoke: async (cmd: string, args: any) => {
            if (cmd === "preferences")
              return { tray: true, hidden: false, startup: false };
            switch (args?.request?.op) {
              case "logs":
                return ["Online", "Checking", "NoNetwork"].map((state, i) => ({
                  state,
                  detail: [
                    "Internet reachable",
                    "Checking connectivity",
                    "No usable route",
                  ][i],
                  ts: now - i * 120,
                }));
              case "stats":
                return {
                  quality: {
                    from: 1767225600,
                    to: 1767312000,
                    timeline_start: 1767225600,
                    timeline: Array.from({ length: 24 }, (_, i) =>
                      i === 8
                        ? [900, 2100, 600]
                        : i < 4
                          ? [0, 0, 0]
                          : [0, 3600, 0],
                    ),
                    gaps: [[1767225600, 1767240000]],
                    gap_count: 1,
                    longest: 54000,
                    auto_attempts: 2,
                    auto_successes: 1,
                    latency: { mean: 184, p95: 352, count: 54 },
                    versions: [
                      {
                        version: "2.0.0-beta.11",
                        monitored: 150,
                        online: 90,
                        latency: { p95: 352 },
                        attempts: 2,
                        successes: 1,
                      },
                    ],
                    page: 0,
                    issue_count: 1,
                    issues: [
                      {
                        start: 1767254400,
                        end: 1767255900,
                        recovered: true,
                        causes: ["dns", "portal"],
                        version: "2.0.0-beta.11",
                      },
                    ],
                  },
                  online_secs: 43200,
                  known_secs: 57580,
                  uncertain_secs: 20,
                  unknown_secs: 14400,
                  faults: { Degraded: 1, DnsFailure: 2 },
                  outages: 1,
                  attempts: 1,
                  avg_recovery_secs: 10,
                  daily: [
                    {
                      day: "2026-01-01",
                      online_secs: 43200,
                      known_secs: 57580,
                      uncertain_secs: 20,
                      unknown_secs: 14400,
                    },
                  ],
                };
              default:
                return fixture;
            }
          },
        },
      });
    });
    await page.goto("/");
    await expect(page.getByRole("heading", { name: "网络在线" })).toBeVisible();
    await expect(page.getByText("虚拟默认路由")).toBeVisible();
    await page.getByRole("button", { name: "浅色", exact: true }).click();
    await page.screenshot({ path: testInfo.outputPath("overview.png") });
    await page.getByRole("button", { name: "深色", exact: true }).click();
    await expect(page.locator(".campus .night").first()).toBeVisible();
    await page.screenshot({ path: testInfo.outputPath("night.png") });
    await page.getByRole("button", { name: "跟随系统", exact: true }).click();
    await expect(page.locator("html")).toHaveAttribute("data-theme", "system");
    await page.getByLabel("Language / 语言").selectOption("en");
    await page.getByRole("button", { name: "Settings" }).click();
    await page
      .getByRole("group", { name: "Theme picker" })
      .getByRole("button", { name: "Dark" })
      .click();
    await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
    await page.screenshot({ path: testInfo.outputPath("settings.png") });
    for (const name of [
      "Overview",
      "Diagnostics",
      "Statistics",
      "Activity",
      "About",
    ]) {
      await page.getByRole("button", { name, exact: true }).click();
      await expect(page.locator("h1")).toHaveText(name);
      if (name === "Statistics") {
        await expect(page.getByText("75%", { exact: true })).toBeVisible();
        await expect(page.getByText("80%", { exact: true })).toBeVisible();
        await expect(page.getByText("20 s", { exact: true })).toBeVisible();
        await expect(
          page.locator(".daily").getByRole("application"),
        ).toContainText("0h6h12h18h24h");
        await page.getByLabel("Language / 语言").selectOption("zh");
        await expect(
          page.getByText("验证在线率", { exact: true }),
        ).toBeVisible();
        await page.getByText("查看时段", { exact: false }).click();
        await expect(
          page.locator("details").getByText("4 h 0 min", { exact: true }),
        ).toBeVisible();
        await page.locator(".quality-strip button").nth(8).click();
        await expect(
          page.getByText("DNS 解析失败 · 需要校园网认证"),
        ).toBeVisible();
        await expect(page.getByText("50% · 1 / 2")).toBeVisible();
        await expect(
          page.getByText("15 min 0 s", { exact: false }).first(),
        ).toBeVisible();
        await page.screenshot({ path: testInfo.outputPath("stats.png") });
        await page.getByLabel("Language / 语言").selectOption("en");
      }
      expect(
        await page
          .locator("main")
          .evaluate((el) => el.scrollWidth - el.clientWidth),
      ).toBeLessThanOrEqual(1);
    }
  });
}

test("keyboard navigation protects edited settings at minimum size", async ({
  page,
}, testInfo) => {
  await page.setViewportSize({ width: 750, height: 545 });
  await page.addInitScript(() => {
    const state = {
      version: "2.0.0-alpha.3",
      configured: true,
      username: "fixture",
      has_secret: true,
      remember: false,
      active: true,
      zone: "teaching",
      state: "CredentialsInvalid",
      detail: "Update account credentials",
      config: {
        zone: "auto",
        interval: 60,
        timeout: 3,
        auth_timeout: 10,
        auto_guard: true,
        dorm_network: null,
      },
    };
    Object.assign(window, {
      __TAURI_INTERNALS__: {
        transformCallback: () => 1,
        invoke: async (cmd: string, args: any) => {
          if (cmd === "preferences")
            return { tray: true, hidden: false, startup: false };
          if (cmd === "check_updates") throw new Error("offline");
          if (args?.request?.op === "logs") return [];
          return state;
        },
      },
    });
  });
  await page.goto("/");
  await expect(page.getByRole("button", { name: "立即认证" })).toBeDisabled();
  await expect(page.getByText("undefined ms")).toHaveCount(0);
  await page.screenshot({ path: testInfo.outputPath("rejected.png") });
  await page.getByRole("button", { name: "前往设置" }).click();
  await page.getByLabel("检测间隔").fill("35");
  await page.keyboard.press("Control+6");
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByLabel("检测间隔")).toHaveValue("35");
  await page.getByText("填入默认值").click();
  await expect(page.getByLabel("检测间隔")).toHaveValue("60");
  await page.keyboard.press("Control+6");
  await page.getByRole("button", { name: "检查更新" }).click();
  await expect(
    page.getByRole("alert").filter({ hasText: "版本不一致" }),
  ).toBeVisible();
  await expect(
    page.getByRole("alert").filter({ hasText: "无法获取版本列表" }),
  ).toBeVisible();
  expect(
    await page
      .locator("main")
      .evaluate((el) => el.scrollWidth - el.clientWidth),
  ).toBeLessThanOrEqual(1);
});
