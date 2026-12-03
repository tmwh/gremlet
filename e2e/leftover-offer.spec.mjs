import { expect, test } from "./fixtures.mjs";
import { createIssue, runs, signIn, startRunWorker } from "./runs.mjs";

const script = [
  {
    when: "Hold the workspace",
    steps: [
      { do: "tool", name: "write", input: { path: "held.txt", text: "held\n" } },
      { do: "tool", name: "shell", input: { command: "sleep 15" } },
      { do: "say", text: "held-mark" },
    ],
  },
  {
    when: "Write the notes",
    steps: [
      { do: "tool", name: "write", input: { path: "notes.txt", text: "first notes\n" } },
      { do: "say", text: "notes-mark" },
    ],
  },
];

test("smoke/leftover offer: a person starts the next run from a returning worker's leftover, or discards one, but not while a run is under way", async ({
  page,
  platform,
  stub,
  scratch,
}) => {
  test.setTimeout(180_000);
  const api = await platform.setup();
  const { project, team } = await startRunWorker({ platform, api, stub, scratch }, script);
  const issue = await createIssue(api, {
    title: "Write the notes",
    project_id: project.id,
    assignee_team_id: team.id,
  });
  await expect
    .poll(async () => (await runs(api, issue))[0]?.state, { timeout: 60_000 })
    .toBe("ended");
  await expect
    .poll(async () => (await platform.checkpoints(issue.id)).latest, { timeout: 30_000 })
    .toMatch(/^ckp_/);

  const kept = await platform.leftover(issue.id);
  await signIn(page, platform);

  // RUN-17: the list says what a returning worker left behind, before anyone opens the issue.
  await page.goto(`${platform.origin}/issues`);
  const waiting = page.locator("[data-leftovers]");
  await expect(waiting.locator(`[data-leftover-issue="${issue.key}"]`)).toContainText(
    "one leftover",
  );
  await waiting.getByRole("link", { name: issue.key }).click();
  await expect(page).toHaveURL(new RegExp(`issue=${issue.key}`));
  const offer = page.locator("[data-leftover-offer]");
  const first = offer.locator(`[data-leftover="${kept}"]`);
  await expect(first).toContainText("came back after its run was ended and kept its work");
  await expect(first).toContainText("The next run can start from it.");
  await first.getByRole("button", { name: "Start from it" }).click();
  await expect(offer).toHaveCount(0);
  const taken = await platform.checkpoints(issue.id);
  expect(taken.items.find(({ id }) => id === kept)).toMatchObject({
    kind: "leftover",
    decided: true,
  });
  expect(taken.items.at(-1)).toMatchObject({ id: taken.latest, kind: "manual" });
  expect((await api(`/v1/issues/${issue.id}/session`)).leftovers).toEqual([]);

  await api(`/v1/issues/${issue.id}/comments`, {
    method: "POST",
    status: 201,
    data: { body: "Hold the workspace", client_key: "leftover-offer-0001" },
  });
  await expect
    .poll(async () => (await runs(api, issue)).find(({ state }) => state === "running")?.id, {
      timeout: 60_000,
    })
    .toBeTruthy();
  const second = (await runs(api, issue)).find(({ state }) => state === "running");
  const discarded = await platform.leftover(issue.id);
  await page.reload();
  const pending = offer.locator(`[data-leftover="${discarded}"]`);
  await pending.getByRole("button", { name: "Discard" }).click();
  await expect(page.getByRole("dialog")).toContainText("this cannot be taken back");
  await page.getByRole("dialog").getByRole("button", { name: "Discard it" }).click();
  await expect(offer.getByRole("alert")).toContainText("the issue has a run under way");
  await expect(pending).toBeVisible();

  await expect
    .poll(async () => (await runs(api, issue)).find(({ id }) => id === second.id)?.state, {
      timeout: 60_000,
    })
    .toBe("ended");
  const after = await platform.checkpoints(issue.id);
  expect(
    after.items.find(({ run_id }) => run_id === second.id),
    "the next run's first checkpoint builds on the one taken",
  ).toMatchObject({ base_id: taken.latest });

  await pending.getByRole("button", { name: "Discard" }).click();
  await expect(page.getByRole("dialog")).toContainText("this cannot be taken back");
  await page.getByRole("dialog").getByRole("button", { name: "Discard it" }).click();
  await expect(offer).toHaveCount(0);
  expect(
    (await platform.checkpoints(issue.id)).items.find(({ id }) => id === discarded),
  ).toMatchObject({ kind: "leftover", decided: true });
  expect((await api(`/v1/issues/${issue.id}/session`)).leftovers).toEqual([]);

  await page.goto(`${platform.origin}/issues`);
  await expect(page.locator("[data-leftovers]")).toHaveCount(0);
});
