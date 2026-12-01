import { expect, test } from "./fixtures.mjs";
import { signIn } from "./runs.mjs";

const phone = { width: 390, height: 844 };

test("smoke/US-21.2 a phone gets the bottom bar, lists that push to detail, and the More screen", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const project = await api("/v1/projects", {
    method: "POST",
    status: 201,
    data: { name: "Shop", key: "SHOP" },
  });
  const team = await api("/v1/teams", {
    method: "POST",
    status: 201,
    data: { project_id: project.id, name: "Core team", harness: "codex", lead: { name: "Rivet" } },
  });
  await page.setViewportSize(phone);
  await signIn(page, platform);
  const bar = page.getByRole("navigation", { name: "Sections" });
  await expect(bar.getByRole("link")).toHaveText(["Inbox", "Issues", "Teams", "Workers", "More"]);
  await expect(bar.getByRole("link", { name: "Issues" })).toHaveAttribute("aria-current", "page");
  await expect(page.getByRole("button", { name: "Toggle Sidebar" })).toBeHidden();
  for (const link of await bar.getByRole("link").all()) {
    const box = await link.boundingBox();
    expect(box?.height).toBeGreaterThanOrEqual(44);
  }

  await bar.getByRole("link", { name: "Teams" }).click();
  await expect(page).toHaveURL(`${platform.origin}/teams`);
  await page
    .getByRole("main")
    .getByRole("link", { name: /Core team/ })
    .first()
    .click();
  await expect(page).toHaveURL(`${platform.origin}/teams/${team.id}`);
  await page.getByRole("link", { name: "Back" }).click();
  await expect(page).toHaveURL(`${platform.origin}/teams`);

  await bar.getByRole("link", { name: "More" }).click();
  const more = page.getByRole("main");
  await expect(more.getByRole("heading", { name: "More", level: 1 })).toBeVisible();
  for (const name of [
    "Projects",
    "Usage",
    "Notifications",
    "Accounts",
    "Settings",
    "Design system",
    "Push notifications",
  ]) {
    await expect(more.getByRole("link", { name: new RegExp(`^${name}`) })).toBeVisible();
  }
  await expect(more.getByText(/^Not available yet/)).toHaveCount(0);
  await more.getByRole("link", { name: /^Notifications/ }).click();
  await expect(page).toHaveURL(`${platform.origin}/settings/notifications#push-rules`);
  await expect(page.getByRole("heading", { name: "What is pushed" })).toBeVisible();
  await bar.getByRole("link", { name: "More" }).click();
  await expect(page).toHaveURL(`${platform.origin}/more`);
  await more.getByRole("link", { name: /^Push notifications/ }).click();
  await expect(page).toHaveURL(`${platform.origin}/settings/notifications#push-this-device`);
  await expect(page.getByRole("heading", { name: "Push on this device" })).toBeVisible();
  await bar.getByRole("link", { name: "More" }).click();
  await expect(page).toHaveURL(`${platform.origin}/more`);
  await expect(more.getByRole("button", { name: "Pause all teams" })).toBeVisible();
  await more.getByRole("link", { name: /^Usage/ }).click();
  await expect(bar.getByRole("link", { name: "More" })).toHaveAttribute("aria-current", "page");
  await page.getByRole("link", { name: "Back" }).click();
  await expect(page).toHaveURL(`${platform.origin}/more`);

  await page.setViewportSize({ width: 1280, height: 900 });
  await expect(bar).toBeHidden();
  await expect(page.getByRole("link", { name: "Back" })).toBeHidden();
  await expect(page.getByRole("button", { name: "Toggle Sidebar" })).toBeVisible();
});

test("smoke/US-21.2 pause all teams from More shows the banner on every screen until resumed", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  await page.setViewportSize(phone);
  await signIn(page, platform);
  await page.goto(`${platform.origin}/more`);
  await page.getByRole("button", { name: "Pause all teams" }).click();
  const dialog = page.getByRole("alertdialog", { name: "Pause all teams?" });
  await expect(dialog).toContainText("No team starts new work until someone resumes all teams.");
  await dialog.getByRole("button", { name: "Pause all teams" }).click();
  const banner = page.getByRole("status").filter({ hasText: "All teams are paused." });
  await expect(banner).toContainText("You paused them on");
  const sections = page.getByRole("navigation", { name: "Sections" });
  const toast = page.locator("[data-sonner-toast]").filter({ hasText: "All teams paused" });
  await expect(toast).toBeVisible();
  const barBox = await sections.boundingBox();
  await expect
    .poll(async () => {
      const box = await toast.boundingBox();
      return box ? box.y + box.height : Number.POSITIVE_INFINITY;
    })
    .toBeLessThanOrEqual(barBox.y);
  const toastBox = await toast.boundingBox();
  await sections.getByRole("link", { name: "Issues" }).click({ trial: true, timeout: 2_000 });
  await expect(toast.getByRole("button", { name: "Undo" })).toBeVisible();
  await page.mouse.move(toastBox.x + toastBox.width / 3, toastBox.y + toastBox.height / 2);
  await expect(toast).toBeHidden({ timeout: 10_000 });
  await sections.getByRole("link", { name: "Issues" }).click();
  await expect(banner).toBeVisible();
  const active = async () =>
    (await api("/v1/holds")).items.filter((h) => h.scope_type === "organization" && !h.released_at);
  expect(await active()).toHaveLength(1);
  await banner.getByRole("button", { name: "Resume all teams" }).click();
  await expect(banner).toBeHidden();
  await expect.poll(active).toHaveLength(0);
});

test.describe("with the service worker", () => {
  test.use({ serviceWorkers: "allow" });

  test("smoke/US-21.2 installs as an app and a push opens its issue", async ({
    page,
    platform,
    context,
  }) => {
    await platform.setup();
    await page.setViewportSize(phone);
    await signIn(page, platform);
    const manifest = await page.evaluate(async () => {
      const link = document.querySelector('link[rel="manifest"]');
      return link ? (await fetch(link.href)).json() : null;
    });
    expect(manifest).toMatchObject({ name: "Gremlet", display: "standalone", start_url: "/" });
    expect(manifest.icons.map((icon) => icon.purpose)).toEqual(["any", "any", "maskable"]);

    await page.evaluate(() => navigator.serviceWorker.ready);
    await page.reload();
    expect(await page.evaluate(() => Boolean(navigator.serviceWorker.controller))).toBe(true);
    const [worker] = context.serviceWorkers();
    // The headless browser refuses notification permission, so record what the worker would show.
    await worker.evaluate(() => {
      self.shown = [];
      self.registration.showNotification = async (title, options) => {
        self.shown.push([title, options.body, options.data.url]);
      };
    });
    const cdp = await context.newCDPSession(page);
    const registered = new Promise((resolve) =>
      cdp.on("ServiceWorker.workerRegistrationUpdated", ({ registrations }) => {
        const found = registrations.find(
          (r) => r.scopeURL === `${platform.origin}/` && !r.isDeleted,
        );
        if (found) resolve(found.registrationId);
      }),
    );
    await cdp.send("ServiceWorker.enable");
    await cdp.send("ServiceWorker.deliverPushMessage", {
      origin: platform.origin,
      registrationId: await registered,
      data: JSON.stringify({
        kind: "ask",
        issue: "SHOP-7",
        title: "Rivet asks: which retry limit?",
      }),
    });
    await expect
      .poll(() => worker.evaluate(() => self.shown))
      .toEqual([["Rivet asks: which retry limit?", "SHOP-7", "/issues?issue=SHOP-7"]]);

    await worker.evaluate(() => {
      const tap = new Event("notificationclick");
      const pending = [];
      Object.defineProperty(tap, "notification", {
        value: { close() {}, data: { url: self.shown[0][2] } },
      });
      tap.waitUntil = (promise) => pending.push(promise);
      self.dispatchEvent(tap);
      return Promise.all(pending);
    });
    await expect(page).toHaveURL(`${platform.origin}/issues?issue=SHOP-7`);
  });
});
