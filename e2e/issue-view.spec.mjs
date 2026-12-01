import { expect, test } from "./fixtures.mjs";
import { createIssue, signIn, startRunWorker } from "./runs.mjs";

const pixel = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
  "base64",
);

test("smoke/US-14.2 opens a new issue from a free team's chat and steers the working team's current issue", async ({
  page,
  platform,
  stub,
  scratch,
}) => {
  test.setTimeout(120_000);
  const api = await platform.setup();
  const { team } = await startRunWorker({ platform, api, stub, scratch }, [
    {
      when: "Chat check",
      steps: [
        { do: "say", text: "chat-start-mark" },
        { do: "tool", name: "shell", input: { command: "sleep 10" } },
        { do: "say", text: "chat-done {{steers}}" },
      ],
    },
    { when: "", steps: [{ do: "say", text: "fallback-mark" }] },
  ]);
  await signIn(page, platform);
  await page.goto(`${platform.origin}/teams/${team.id}`);
  const main = page.getByRole("main");
  await expect(main.getByRole("tab", { name: "Chat", exact: true })).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await expect(main.getByText("Rivet has nothing on its desk")).toBeVisible();
  await main
    .getByPlaceholder("Give Core team something to do")
    .fill("Chat check: tidy the webhook retries\nKeep it small.");
  await main.getByRole("button", { name: "New issue", exact: true }).last().click();
  await expect(page).toHaveURL(`${platform.origin}/issues?issue=SHOP-1`);
  const log = page.getByRole("log", { name: "Conversation" });
  await expect(
    page.getByRole("heading", { name: "Chat check: tidy the webhook retries" }),
  ).toBeVisible();
  await expect(log.getByText("chat-start-mark", { exact: true })).toBeVisible({ timeout: 30_000 });
  const [issue] = (await api(`/v1/issues?assignee_team_id=${team.id}`)).items;
  expect(issue).toMatchObject({
    key: "SHOP-1",
    description: "Chat check: tidy the webhook retries\nKeep it small.",
  });

  await page.goto(`${platform.origin}/teams/${team.id}`);
  const chat = main.getByRole("log", { name: "Conversation" });
  await expect(chat.getByText("chat-start-mark", { exact: true })).toBeVisible();
  await expect(main.getByRole("link", { name: "Open issue" })).toHaveAttribute(
    "href",
    "/issues?issue=SHOP-1",
  );
  const box = main.getByRole("textbox", { name: "Message" });
  await expect(box).toHaveAttribute("placeholder", "Steer Core team on SHOP-1");
  await box.fill("chat-steer-mark");
  await box.press("Enter");
  await expect(chat.getByText("chat-done chat-steer-mark", { exact: true })).toBeVisible({
    timeout: 30_000,
  });
  await expect
    .poll(async () => (await api(`/v1/issues/${issue.id}/comments`)).items[0])
    .toMatchObject({
      body: "chat-steer-mark",
      delivery: "steer",
      delivery_state: "accepted",
    });

  await box.fill("A separate request for later");
  await main.getByRole("button", { name: "How this message is delivered" }).click();
  await page.getByRole("menuitem", { name: /^New issue for Core team/ }).click();
  await expect(page).toHaveURL(`${platform.origin}/issues?issue=SHOP-2`);
  expect((await api("/v1/issues/SHOP-2")).assignee_team_id).toBe(team.id);
});

test("smoke/US-14.3 shows an attached image in place and each person's comment with its author", async ({
  browser,
  page,
  platform,
}) => {
  const api = await platform.setup();
  const organization = await api("/v1/organization");
  const member = await platform.addMember(organization.id);
  const project = await api("/v1/projects", {
    method: "POST",
    status: 201,
    data: { name: "Shop", key: "SHOP" },
  });
  const issue = await createIssue(api, { title: "Layout bug", project_id: project.id });
  await signIn(page, platform);
  await page.goto(`${platform.origin}/issues?issue=${issue.key}`);
  await page
    .getByLabel("Attach files")
    .setInputFiles({ name: "screen.png", mimeType: "image/png", buffer: pixel });
  await expect(page.getByRole("list", { name: "Files to attach" })).toContainText("screen.png");
  await page.getByRole("textbox", { name: "Message" }).fill("The header overlaps here.");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  const log = page.getByRole("log", { name: "Conversation" });
  const image = log.getByRole("img", { name: "screen.png" });
  await expect(image).toBeVisible();
  expect(await image.evaluate((img) => img.naturalWidth)).toBe(1);
  const [comment] = (await api(`/v1/issues/${issue.id}/comments`)).items;
  const { items } = await api(`/v1/issues/${issue.id}/attachments`);
  expect(items).toMatchObject([
    { comment_id: comment.id, filename: "screen.png", media_type: "image/png" },
  ]);

  const context = await browser.newContext();
  const other = await context.newPage();
  await signIn(other, platform, member);
  await other.goto(`${platform.origin}/issues?issue=${issue.key}`);
  await other.getByRole("textbox", { name: "Message" }).fill("I see it too.");
  await other.getByRole("button", { name: "Send", exact: true }).click();
  await expect(other.getByRole("log").getByRole("img", { name: "screen.png" })).toBeVisible();
  const memberLabel = "Acceptance Member";
  await expect(log.getByRole("article", { name: memberLabel })).toContainText("I see it too.");
  await expect(log.getByRole("article", { name: "You" })).toContainText(
    "The header overlaps here.",
  );
  await context.close();
});

test("smoke/US-14.4 a retried or double-clicked send adds the comment once", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const project = await api("/v1/projects", {
    method: "POST",
    status: 201,
    data: { name: "Shop", key: "SHOP" },
  });
  const issue = await createIssue(api, { title: "Retry", project_id: project.id });
  await signIn(page, platform);
  await page.goto(`${platform.origin}/issues?issue=${issue.key}`);
  const comments = async () =>
    (await api(`/v1/issues/${issue.id}/comments`)).items.map((c) => c.body);
  let lost = 0;
  await page.route(`**/v1/issues/${issue.id}/comments`, async (route) => {
    if (route.request().method() !== "POST" || lost > 0) return route.fallback();
    lost += 1;
    await route.fetch();
    await route.abort("connectionreset");
  });
  const box = page.getByRole("textbox", { name: "Message" });
  await box.fill("Sent while the connection dropped.");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText("Not sent. Nothing was lost");
  await expect.poll(comments).toEqual(["Sent while the connection dropped."]);
  await page.getByRole("button", { name: "Retry", exact: true }).click();
  await expect(box).toHaveValue("");
  await expect.poll(comments).toEqual(["Sent while the connection dropped."]);

  await box.fill("Sent with a double click.");
  await page.getByRole("button", { name: "Send", exact: true }).dblclick();
  await expect(box).toHaveValue("");
  await expect
    .poll(comments)
    .toEqual(["Sent while the connection dropped.", "Sent with a double click."]);
  await expect(
    page.getByRole("log").getByText("Sent while the connection dropped.", { exact: true }),
  ).toHaveCount(1);
});

test("smoke/US-13.1 shows each permission decision on the run as its own quiet line", async ({
  page,
  platform,
  stub,
  scratch,
}) => {
  test.setTimeout(120_000);
  const api = await platform.setup();
  const { team } = await startRunWorker({ platform, api, stub, scratch }, [
    {
      when: "Permission check",
      steps: [
        { do: "tool", name: "shell", input: { command: "ls" }, ask: true },
        { do: "say", text: "permission-done-mark" },
      ],
    },
  ]);
  const issue = await createIssue(api, { title: "Permission check", assignee_team_id: team.id });
  await signIn(page, platform);
  await page.goto(`${platform.origin}/issues?issue=${issue.key}`);
  const log = page.getByRole("log", { name: "Conversation" });
  await expect(log.getByText("permission-done-mark", { exact: true })).toBeVisible({
    timeout: 30_000,
  });
  const line = log.locator("[data-permission]");
  await expect(line).toHaveCount(1);
  await expect(line).toHaveAttribute("data-permission", "denied");
  await expect(line).toContainText("shell denied until a person approves it");
  await expect(line).toContainText("ls");
});

test("smoke/US-13.6 opens a shell in the issue's workspace beside a running run, reattaches after a reload, and closes it", async ({
  page,
  platform,
  stub,
  scratch,
}) => {
  test.setTimeout(150_000);
  const api = await platform.setup();
  const { team } = await startRunWorker({ platform, api, stub, scratch }, [
    {
      when: "Terminal check",
      steps: [
        { do: "say", text: "terminal-start-mark" },
        { do: "tool", name: "shell", input: { command: "sleep 25" } },
        { do: "say", text: "terminal-done-mark" },
      ],
    },
  ]);
  const issue = await createIssue(api, { title: "Terminal check", assignee_team_id: team.id });
  await signIn(page, platform);
  await page.goto(`${platform.origin}/issues?issue=${issue.key}`);
  const log = page.getByRole("log", { name: "Conversation" });
  await expect(log.getByText("terminal-start-mark", { exact: true })).toBeVisible({
    timeout: 30_000,
  });

  await page.getByRole("button", { name: "Terminal", exact: true }).click();
  await expect(page).toHaveURL(`${platform.origin}/issues?issue=${issue.key}&pane=terminal`);
  const pane = page.getByRole("complementary", { name: "Issue context" });
  await expect(pane.getByRole("tab", { name: "Terminal" })).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await expect(pane).toContainText("The team keeps working and does not see what you do here.");
  await pane.getByRole("button", { name: "Open a terminal" }).click();
  await expect(pane.getByRole("button", { name: "Close", exact: true })).toBeVisible({
    timeout: 20_000,
  });
  const screen = pane.getByRole("log", { name: `Terminal in the workspace of ${issue.key}` });
  async function typeUntil(command, expected) {
    await expect(async () => {
      await screen.click();
      await page.keyboard.type(`${command}\n`);
      await expect(screen).toContainText(expected, { timeout: 3_000 });
    }).toPass({ timeout: 30_000 });
  }
  await typeUntil("echo gremlet-$((40+2))", "gremlet-42");

  await page.reload();
  await expect(pane.getByRole("button", { name: "Close", exact: true })).toBeVisible({
    timeout: 20_000,
  });
  await typeUntil("echo gremlet-$((40+3))", "gremlet-43");
  await expect(log.getByText("terminal-done-mark", { exact: true })).toBeVisible({
    timeout: 60_000,
  });

  await pane.getByRole("button", { name: "Close", exact: true }).click();
  await expect(pane.locator("[data-close-reason]")).toHaveAttribute("data-close-reason", "closed");
  await expect(pane).toContainText("You closed this terminal.");
  await expect(pane.getByRole("button", { name: "Open again" })).toBeVisible();
  expect((await api(`/v1/workspace-terminals?issue=${issue.id}`)).items).toEqual([]);
});
