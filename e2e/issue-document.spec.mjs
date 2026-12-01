import { execFileSync } from "node:child_process";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { resolve } from "node:path";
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

const before = "# Plan\n\nShip on Friday after review.\n\nKept as it was.\n";
const after =
  "# Plan\n\nShip on Monday after review.\n\nKept as it was.\n\nA closing paragraph.\n\n<script>alert(1)</script>\n\n[unsafe](javascript:alert(1))\n";

const script = [
  {
    when: "Revise the plan",
    steps: [
      {
        do: "tool",
        name: "shell",
        input: {
          command: `printf '%b' '${after.replaceAll("\n", "\\n").replaceAll("'", "'\\''")}' > docs/plan.md && git add docs/plan.md && git -c user.name=Rivet -c user.email=rivet@example.invalid commit --quiet -m 'Revise the plan'`,
        },
      },
      {
        do: "tool",
        server: "gremlet",
        name: "deliverable_submit",
        input: {
          issue: "@issue",
          kind: "document",
          repository_id: "@repo",
          path: "docs/plan.md",
          title: "The plan",
        },
      },
      { do: "say", text: "document-submitted-mark" },
    ],
  },
];

test("smoke/issue document opens rendered, with what changed and as a file diff, from a run's deliverable", async ({
  page,
  platform,
  stub,
  scratch,
}) => {
  test.setTimeout(150_000);
  const api = await platform.setup();
  const origin = resolve(scratch, "origin.git");
  const seed = resolve(scratch, "seed");
  await mkdir(resolve(seed, "docs"), { recursive: true });
  git(scratch, "init", "--quiet", "--bare", "-b", "main", origin);
  git(seed, "init", "--quiet", "-b", "main");
  await writeFile(resolve(seed, "docs/plan.md"), before);
  git(seed, "add", "docs/plan.md");
  git(seed, "commit", "--quiet", "-m", "Start");
  git(seed, "push", "--quiet", origin, "main");

  const scriptFile = resolve(scratch, "document-script.json");
  await writeFile(scriptFile, JSON.stringify({ lead: [], subagents: [] }));
  await api("/v1/organization/keys", {
    method: "POST",
    data: { harness: "codex", api_key: "e2e-not-a-real-key" },
  });
  const workerId = await pairWorker(platform, api, "writer");
  platform.worker("writer").run("--stub-harness", stub.program, "--stub-script", scriptFile);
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
  const issue = await createIssue(api, { title: "Revise the plan", project_id: project.id });
  await writeFile(
    scriptFile,
    (await readFile(scriptFile, "utf8")).replace(
      '"lead":[]',
      `"lead":${JSON.stringify(script)
        .replaceAll("@issue", issue.id)
        .replaceAll("@repo", project.repositories[0].id)}`,
    ),
  );
  await api(`/v1/issues/${issue.id}/assign`, { method: "POST", data: { team_id: team.id } });

  await signIn(page, platform);
  await page.goto(platform.origin + "/issues?issue=" + issue.key);
  await expect(
    page
      .getByRole("log", { name: "Conversation" })
      .getByText("document-submitted-mark", { exact: true }),
  ).toBeVisible({ timeout: 90_000 });
  await expect
    .poll(async () => (await api(`/v1/issues/${issue.id}/deliverables`)).items[0]?.content, {
      timeout: 30_000,
    })
    .toBe("ready");

  await page.getByRole("tab", { name: /^Deliverables/ }).click();
  const card = page.locator("[data-deliverable]", { hasText: "The plan" });
  await expect(card).toHaveAttribute("data-deliverable-state", "submitted");
  await card.getByRole("button", { name: "Read" }).click();

  const view = page.locator("[data-document-view]");
  await expect(view.locator("h1")).toHaveText("Plan");
  await expect(view).toContainText("Ship on Monday after review.");
  await expect(view.locator("[data-document-raw]")).toBeVisible();
  await expect(view.locator("script")).toHaveCount(0);
  await expect(view.getByRole("link")).toHaveCount(0);
  await expect(view).toContainText("<script>alert(1)</script>");
  await expect(view).toContainText("[unsafe](javascript:alert(1))");

  await view.getByRole("tab", { name: "What changed" }).click();
  await expect(view.locator("[data-document-counts]")).toContainText(
    "1 changed, 3 added, 0 removed",
  );
  await expect(view.locator("del[data-md-removed]")).toHaveText("Friday");
  await expect(view.locator("ins[data-md-added]")).toHaveText("Monday");
  await expect(view.locator("[data-md-block=added]")).toHaveCount(3);

  await view.getByRole("tab", { name: "Source" }).click();
  await expect(view.locator("[data-diff-line=del] [data-diff-text]").first()).toContainText(
    "Friday",
  );
  await expect(view.locator("[data-diff-line=add] [data-diff-text]").first()).toContainText(
    "Monday",
  );

  await view.getByRole("button", { name: "Back to the issue" }).click();
  await expect(card).toBeVisible();
});
