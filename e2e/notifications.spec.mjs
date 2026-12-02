import { createECDH, randomBytes } from "node:crypto";
import { expect, test } from "./fixtures.mjs";
import { createIssue, runs, signIn, startRunWorker } from "./runs.mjs";

const gremlet = (name, input) => ({ do: "tool", server: "gremlet", name, input });

test("smoke/US-21.1 notifications: the badge counts what needs you, cards settle in place, read marks are per card, push rules save at once, and signing out removes this browser's push", async ({
  page,
  platform,
  stub,
  scratch,
}) => {
  test.setTimeout(180_000);
  const api = await platform.setup();
  const owner = (await api("/v1/members")).items.find((member) => member.role === "owner");
  const { team } = await startRunWorker({ platform, api, stub, scratch }, [
    {
      when: "Tune the cache",
      steps: [
        gremlet("comment_add", {
          issue: "SHOP-1",
          body: "Can you look at the eviction numbers?",
          mentions: [owner.id],
        }),
        gremlet("ask_question", {
          prompt: "Which eviction policy?",
          options: [
            { label: "LRU", effect: "Evicts the least recently used entry" },
            { label: "LFU", effect: "Evicts the least frequently used entry" },
          ],
        }),
        { do: "say", text: "asked" },
      ],
    },
  ]);
  const issue = await createIssue(api, { title: "Tune the cache", assignee_team_id: team.id });
  await expect
    .poll(async () => (await runs(api, issue))[0]?.state, { timeout: 30_000 })
    .toBe("ended");
  await expect
    .poll(async () => await api("/v1/notifications/count"))
    .toEqual({ unread: 2, action_required: 1, updates_unread: 1 });

  await signIn(page, platform);
  const nav = page.getByRole("navigation", { name: "Workspace navigation" });
  const badge = nav.getByRole("link", { name: /^Inbox/ }).locator("[data-needs-count]");
  await expect(badge).toHaveAttribute("data-needs-count", "1");

  await page.goto(`${platform.origin}/inbox`);
  const needs = page.getByRole("list", { name: "Needs you" });
  const ask = needs.locator('[data-notification="ask"]');
  await expect(ask).toHaveCount(1);
  await expect(ask).toHaveAttribute("data-unread", "true");
  await expect(ask).toContainText("Question");
  await expect(ask.locator('[data-request="question"]')).toContainText("Which eviction policy?");
  await expect(ask).toHaveAttribute("aria-label", /Answer: Which eviction policy\?$/);
  await expect(needs.locator('[data-notification="run_needs_you"]')).toHaveCount(0);
  await expect(needs.locator('[data-notification="mention"]')).toHaveCount(0);

  const tabs = page.getByRole("navigation", { name: "Inbox lists" });
  await expect(tabs.locator("[data-unread-updates]")).toBeVisible();
  await tabs.getByRole("link", { name: /^Updates/ }).click();
  await expect(page).toHaveURL(/tab=updates/);
  const updates = page.getByRole("list", { name: "Updates" });
  const mention = updates.locator('[data-notification="mention"]');
  await expect(mention).toContainText("Mentioned: Can you look at the eviction numbers?");
  await expect(mention).toContainText(issue.key);
  await expect(updates.locator('[data-notification="ask"]')).toHaveCount(0);

  await mention.getByRole("button", { name: "Mark as read" }).click();
  await expect(mention).not.toHaveAttribute("data-unread", /.*/);
  await expect(tabs.locator("[data-unread-updates]")).toHaveCount(0);
  await expect.poll(async () => (await api("/v1/notifications/count")).unread).toBe(1);
  await mention.getByRole("button", { name: "Mark as unread" }).click();
  await expect(mention).toHaveAttribute("data-unread", "true");
  await page.getByRole("checkbox", { name: "Unread only" }).check();
  await expect(page).toHaveURL(/unread=true/);
  await expect(mention).toBeVisible();
  await page.getByRole("button", { name: "Mark all as read" }).click();
  await expect(page.getByText("2 marked as read.")).toBeVisible();
  await expect(updates).toHaveCount(0);
  await expect(page.getByText("Nothing unread.")).toBeVisible();
  await expect(badge).toHaveAttribute("data-needs-count", "1");
  expect(await api("/v1/notifications/count")).toEqual({
    unread: 0,
    action_required: 1,
    updates_unread: 0,
  });

  await tabs.getByRole("link", { name: /^Needs you/ }).click();
  await ask.getByRole("button", { name: /LRU/ }).click();
  const settled = needs.locator("[data-settled]");
  await expect(settled).toContainText("It no longer needs you.");
  await expect(settled).toContainText("Settled by you at");
  await expect(settled.first()).toBeVisible();
  await expect(settled.getByRole("button")).toHaveCount(0);
  await expect
    .poll(async () => (await api("/v1/notifications/count")).action_required, { timeout: 30_000 })
    .toBe(0);
  await expect(badge).toHaveCount(0);
  await page.reload();
  await expect(page.getByText("Nothing needs you. The gremlins have it.")).toBeVisible();

  await page.goto(`${platform.origin}/settings/notifications`);
  await expect(page.getByRole("region", { name: "Your devices" })).toContainText(
    "No device gets pushes yet.",
  );
  await expect(page.locator("[data-push-state]")).toHaveAttribute(
    "data-push-state",
    /^(off|blocked|unsupported|checking)$/,
  );
  const mentions = page.getByRole("switch", { name: "Someone mentioned you" });
  const asks = page.getByRole("switch", { name: "A question, a secret or a step by hand" });
  await expect(mentions).not.toBeChecked();
  await expect(asks).toBeChecked();
  await mentions.click();
  await expect(mentions).toBeChecked();
  await expect(page.getByText("You changed these.")).toBeVisible();
  await expect
    .poll(async () => (await api("/v1/notification-rules")).push_kinds)
    .toContain("mention");
  await page.getByRole("button", { name: "Back to the defaults" }).click();
  await expect(mentions).not.toBeChecked();
  await expect(page.getByText("You changed these.")).toHaveCount(0);
  expect((await api("/v1/notification-rules")).default).toBe(true);

  for (const width of [320, 390]) {
    await page.setViewportSize({ width, height: 800 });
    for (const path of ["/inbox?tab=updates", "/settings/notifications"]) {
      await page.goto(`${platform.origin}${path}`);
      await expect(page.locator("main")).toBeVisible();
      expect(
        await page.evaluate(
          () => document.scrollingElement.scrollWidth <= document.documentElement.clientWidth + 1,
        ),
      ).toBe(true);
    }
    const read = page.getByRole("list", { name: "Updates" });
    await page.goto(`${platform.origin}/inbox?tab=updates`);
    await expect(
      read.locator('[data-notification="mention"]').getByRole("button", { name: "Mark as unread" }),
    ).toBeVisible();
  }
  const bar = page.getByRole("navigation", { name: "Sections" });
  await expect(bar.locator("[data-needs-count]")).toHaveCount(0);

  const organization = await api("/v1/organization");
  const device = await api("/v1/push-subscriptions", {
    method: "POST",
    status: 201,
    data: {
      endpoint: "https://push.example.test/send/this-browser",
      keys: {
        p256dh: createECDH("prime256v1").generateKeys().toString("base64url"),
        auth: randomBytes(16).toString("base64url"),
      },
      device: "Chrome on macOS",
    },
  });
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.evaluate(
    ([key, id]) => localStorage.setItem(key, id),
    [
      `gremlet.push.${JSON.stringify(["company", platform.origin, organization.id, owner.id])}`,
      device.id,
    ],
  );
  await page.goto(`${platform.origin}/settings/notifications`);
  const devices = page.getByRole("list", { name: "Your devices" });
  await expect(devices.locator(`[data-device="${device.id}"]`)).toContainText("This device");
  await expect(devices).toContainText("No push has reached it yet");
  await page.getByRole("button", { name: "Sign out" }).click();
  await expect(page).toHaveURL(/sign-in/);
  expect((await api("/v1/push-subscriptions")).items).toEqual([]);
  expect(
    await page.evaluate(() =>
      Object.keys(localStorage).filter((key) => key.startsWith("gremlet.push.")),
    ),
  ).toEqual([]);
});
