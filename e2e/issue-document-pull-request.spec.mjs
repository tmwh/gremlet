import { writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { test as base, expect } from "./fixtures.mjs";
import { createIssue, pairWorker, signIn } from "./runs.mjs";

const plan = "# Plan\n\nShip on Monday after review.\n";

const github = async ({ githubFake }, use) => {
  await use((origin) => ({
    GREMLET_PUBLIC_URL: origin,
    GREMLET_GITHUB_URL: githubFake.url,
    GREMLET_GITHUB_API_URL: githubFake.url,
  }));
};

const test = base.extend({
  githubSeed: async ({ browserName: _browserName }, use) => {
    await use({
      repositories: [
        {
          owner: "acme",
          name: "shop",
          branches: [{ name: "revise", files: { "docs/plan.md": plan } }],
          pulls: [{ head: "revise", title: "Revise the plan" }],
        },
      ],
    });
  },
  platformEnv: github,
});

// The repository a run pushes before it opens its pull request: nothing is on the remote but
// main, so the pull request and the change report are at the same head.
const pushed = base.extend({
  githubSeed: async ({ browserName: _browserName }, use) => {
    await use({ repositories: [{ owner: "acme", name: "shop" }] });
  },
  platformEnv: github,
});

test("smoke/pull-request-document shows the pull request line over a changed document, and the document reads rendered beside it", async ({
  page,
  platform,
  stub,
  scratch,
  githubFake,
}) => {
  test.setTimeout(240_000);
  const api = await platform.setup();
  const [pull] = githubFake.pulls;
  expect(pull).toMatchObject({ repository: "acme/shop", number: 101 });

  await signIn(page, platform);
  await page.goto(`${platform.origin}/settings/github`);
  const section = page.getByRole("region", { name: "GitHub", exact: true });
  await section.getByRole("button", { name: "Create the GitHub App" }).click();
  await expect(page).toHaveURL(/\/settings\/github\?github=created/);
  await section.getByRole("button", { name: "Install on GitHub" }).click();
  await expect(page).toHaveURL(/\/settings\/github\?github=installed/);

  const script = [
    {
      when: "Revise the plan",
      steps: [
        {
          do: "tool",
          name: "shell",
          input: {
            command: `mkdir -p docs && printf '%s\\n' '# Plan' '' 'Ship on Monday after review.' > docs/plan.md && git add docs/plan.md && git -c user.name=Rivet -c user.email=rivet@example.invalid commit --quiet -m 'Revise the plan'`,
          },
        },
        {
          do: "tool",
          server: "gremlet",
          name: "deliverable_submit",
          input: {
            issue: "@issue",
            kind: "pull_request",
            title: "Revise the plan",
            url: `${githubFake.url}acme/shop/pull/${pull.number}`,
          },
        },
        { do: "say", text: "pull-request-submitted-mark" },
      ],
    },
  ];
  const scriptFile = resolve(scratch, "pull-request-script.json");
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
      repository: {
        provider: "github",
        remote_url: `${githubFake.url}acme/shop.git`,
        default_branch: "main",
      },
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
    JSON.stringify({
      lead: JSON.parse(JSON.stringify(script).replaceAll("@issue", issue.id)),
      subagents: [],
    }),
  );
  await api(`/v1/issues/${issue.id}/assign`, { method: "POST", data: { team_id: team.id } });

  await page.goto(`${platform.origin}/issues?issue=${issue.key}`);
  await expect(
    page
      .getByRole("log", { name: "Conversation" })
      .getByText("pull-request-submitted-mark", { exact: true }),
  ).toBeVisible({ timeout: 120_000 });
  await expect
    .poll(
      async () =>
        (await api(`/v1/issues/${issue.id}/changes`)).repositories[0]?.committed.find(
          (file) => file.path === "docs/plan.md",
        )?.document?.after ?? null,
      { timeout: 30_000 },
    )
    .not.toBeNull();

  await page.getByRole("tab", { name: /^Changes/ }).click();
  const line = page.locator(`[data-pull-request="${pull.number}"]`);
  await expect(line).toContainText(`Pull request #${pull.number}`);
  await expect(line.locator("[data-pull-request-state=open]")).toBeVisible();
  await expect(line).toContainText(pull.head_sha.slice(0, 7));
  await expect(line.getByRole("link", { name: "Open on GitHub" })).toHaveAttribute(
    "href",
    new RegExp(`/acme/shop/pull/${pull.number}$`),
  );
  await expect(line.locator("[data-pull-request-differs]")).toContainText(
    "the newer commits are not pushed",
  );
  await expect(line.locator("[data-pull-request-review]")).toHaveText("Waiting for review");

  await page
    .locator('[data-changed-file="docs/plan.md"]')
    .getByRole("button", { name: "Read rendered" })
    .click();
  const view = page.locator("[data-changed-document]");
  await expect(view.locator("h1")).toHaveText("Plan");
  await expect(view).toContainText("Ship on Monday after review.");
  await view.getByRole("button", { name: "Back to the changes" }).click();
  await expect(line).toBeVisible();
});

pushed(
  "smoke/Changes shows the pull request at the head the change report is at, and reads the changed document beside it",
  async ({ page, platform, stub, scratch, githubFake }) => {
    test.setTimeout(240_000);
    const api = await platform.setup();

    await signIn(page, platform);
    await page.goto(`${platform.origin}/settings/github`);
    const section = page.getByRole("region", { name: "GitHub", exact: true });
    await section.getByRole("button", { name: "Create the GitHub App" }).click();
    await expect(page).toHaveURL(/\/settings\/github\?github=created/);
    await section.getByRole("button", { name: "Install on GitHub" }).click();
    await expect(page).toHaveURL(/\/settings\/github\?github=installed/);

    const script = [
      {
        when: "Move the plan",
        steps: [
          {
            do: "tool",
            name: "shell",
            input: {
              command: `git checkout -q -b revise && mkdir -p docs && printf '%s\\n' '# Plan' '' 'Ship on Tuesday after review.' > docs/plan.md && git add docs/plan.md && git -c user.name=Rivet -c user.email=rivet@example.invalid commit --quiet -m 'Move the plan' && git push -q -u origin revise`,
            },
          },
          {
            do: "tool",
            server: "gremlet",
            name: "pull_request_create",
            input: {
              head: "revise",
              title: "Move the plan",
              body: "Ships the revised plan.",
            },
          },
          { do: "say", text: "pull-request-at-head-mark" },
        ],
      },
    ];
    const scriptFile = resolve(scratch, "pull-request-at-head-script.json");
    await writeFile(scriptFile, JSON.stringify({ lead: script, subagents: [] }));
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
        repository: {
          provider: "github",
          remote_url: `${githubFake.url}acme/shop.git`,
          default_branch: "main",
        },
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
    const issue = await createIssue(api, { title: "Move the plan", project_id: project.id });
    await api(`/v1/issues/${issue.id}/assign`, { method: "POST", data: { team_id: team.id } });

    await page.goto(`${platform.origin}/issues?issue=${issue.key}`);
    await expect(
      page
        .getByRole("log", { name: "Conversation" })
        .getByText("pull-request-at-head-mark", { exact: true }),
    ).toBeVisible({ timeout: 120_000 });

    await expect
      .poll(
        async () => (await api(`/v1/issues/${issue.id}/changes`)).repositories[0]?.head_sha ?? null,
        { timeout: 30_000 },
      )
      .not.toBeNull();
    const head = (await api(`/v1/issues/${issue.id}/changes`)).repositories[0].head_sha;
    const deliverable = (await api(`/v1/issues/${issue.id}/deliverables`)).items.find(
      ({ pull_request }) => pull_request,
    );
    expect(deliverable.pull_request.head_sha).toBe(head);

    await page.getByRole("tab", { name: /^Changes/ }).click();
    const line = page.locator(`[data-pull-request="${deliverable.pull_request.number}"]`);
    await expect(line).toContainText(`Pull request #${deliverable.pull_request.number}`);
    await expect(line).toContainText(head.slice(0, 7));
    await expect(line.locator("[data-pull-request-state=open]")).toBeVisible();
    await expect(line.locator("[data-pull-request-review]")).toHaveText("Waiting for review");
    await expect(line.locator("[data-pull-request-differs]")).toHaveCount(0);

    await page
      .locator('[data-changed-file="docs/plan.md"]')
      .getByRole("button", { name: "Read rendered" })
      .click();
    const view = page.locator("[data-changed-document]");
    await expect(view.locator("h1")).toHaveText("Plan");
    await expect(view).toContainText("Ship on Tuesday after review.");
  },
);
