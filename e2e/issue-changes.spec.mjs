import { execFileSync } from "node:child_process";
import { mkdir, writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { misfits } from "./fit-check.mjs";
import { expect, test } from "./fixtures.mjs";
import { createIssue, pairWorker, signIn } from "./runs.mjs";

const git = (cwd, ...args) =>
  execFileSync("/usr/bin/git", args, {
    cwd,
    env: {
      PATH: "/usr/bin:/bin",
      GIT_AUTHOR_NAME: "Seed",
      GIT_AUTHOR_EMAIL: "seed@example.invalid",
      GIT_COMMITTER_NAME: "Seed",
      GIT_COMMITTER_EMAIL: "seed@example.invalid",
    },
  });

const script = [
  {
    when: "Change the retry",
    steps: [
      {
        do: "tool",
        name: "shell",
        input: {
          command:
            "printf 'const max = 5;\\n' > retry.ts && git add retry.ts && git -c user.name=Rivet -c user.email=rivet@example.invalid commit --quiet -m 'Raise the retry cap' && printf '# Plan\\n\\nNext step.\\n' > PLAN.md",
        },
      },
      { do: "say", text: "changes-done-mark" },
    ],
  },
];

test("smoke/issue-changes shows a run's commit and its uncommitted file after the worker is gone", async ({
  page,
  platform,
  stub,
  scratch,
}) => {
  test.setTimeout(120_000);
  const api = await platform.setup();
  const origin = resolve(scratch, "origin.git");
  const seed = resolve(scratch, "seed");
  await mkdir(seed, { recursive: true });
  git(scratch, "init", "--quiet", "--bare", "-b", "main", origin);
  git(seed, "init", "--quiet", "-b", "main");
  await writeFile(resolve(seed, "retry.ts"), "const max = 3;\n");
  git(seed, "add", "retry.ts");
  git(seed, "commit", "--quiet", "-m", "Start");
  git(seed, "push", "--quiet", origin, "main");

  const scriptFile = resolve(scratch, "changes-script.json");
  await writeFile(scriptFile, JSON.stringify({ lead: script, subagents: [] }));
  await api("/v1/organization/keys", {
    method: "POST",
    data: { harness: "codex", api_key: "e2e-not-a-real-key" },
  });
  const workerId = await pairWorker(platform, api, "writer");
  const worker = platform
    .worker("writer")
    .run("--stub-harness", stub.program, "--stub-script", scriptFile);
  await expect
    .poll(async () => (await api("/v1/workers")).items.find((w) => w.id === workerId)?.status)
    .toBe("online");
  const project = await api("/v1/projects", {
    method: "POST",
    status: 201,
    data: {
      name: "Shop",
      key: "SHOP",
      repository: { provider: "git", remote_url: "file://" + origin, default_branch: "main" },
    },
  });
  const team = await api("/v1/teams", {
    method: "POST",
    status: 201,
    data: {
      project_id: project.id,
      name: "Core team",
      harness: "codex",
      repo_access: "write",
      lead: { name: "Rivet", role_description: "Core team lead" },
    },
  });
  const issue = await createIssue(api, { title: "Change the retry", assignee_team_id: team.id });
  await signIn(page, platform);
  await page.goto(platform.origin + "/issues?issue=" + issue.key);
  const log = page.getByRole("log", { name: "Conversation" });
  await expect(log.getByText("changes-done-mark", { exact: true })).toBeVisible({
    timeout: 60_000,
  });
  await expect
    .poll(async () => (await api("/v1/issues/" + issue.id + "/changes")).run_id, {
      timeout: 30_000,
    })
    .not.toBeNull();

  await worker.stop();
  await page.reload();
  const changes = page.getByRole("tab", { name: /^Changes/ });
  await expect(changes).toContainText("2");
  await changes.click();
  await expect(page.getByText(/^As of the report at/)).toBeVisible();
  await expect(page.getByText("Raise the retry cap")).toBeHidden();
  await page.getByText(/^1 commits?$/).click();
  await expect(page.getByText("Raise the retry cap")).toBeVisible();
  await page.getByRole("button", { name: /retry\.ts/ }).click();
  await expect(page.locator("[data-diff-line=add] [data-diff-text]")).toHaveText([
    "const max = 5;",
  ]);
  await expect(page.locator("[data-diff-line=del] [data-diff-text]")).toHaveText([
    "const max = 3;",
  ]);

  await page.getByRole("tab", { name: /^Not committed/ }).click();
  await page.getByRole("button", { name: /PLAN\.md/ }).click();
  await expect(page.locator("[data-diff-line=add] [data-diff-text]")).toHaveText([
    "# Plan",
    " ",
    "Next step.",
  ]);

  for (const width of [320, 360]) {
    await page.setViewportSize({ width, height: 700 });
    for (const tab of [/^Committed/, /^Not committed/]) {
      await page.getByRole("tab", { name: tab }).click();
      expect(await page.evaluate(misfits), `${width} px ${tab}`).toEqual([]);
    }
  }
});
