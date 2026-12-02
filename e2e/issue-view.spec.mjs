import { expect, test } from "./fixtures.mjs";
import { createIssue, signIn, startRunWorker } from "./runs.mjs";

const pixel = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
  "base64",
);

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
