import { mkdir } from "node:fs/promises";
import { resolve } from "node:path";
import { misfits } from "./fit-check.mjs";
import { expect, test } from "./fixtures.mjs";
import { createIssue, signIn, startRunWorker } from "./runs.mjs";

const shots = process.env.GREMLET_FIT_SHOTS;
const widths = [320, 360, 390, 430];
const table = [
  "| Owner | When | Operations | Tuesday |",
  "| - | - | - | - |",
  "| Rivet | Monday | Deployments | Reviewed |",
].join("\n");

// Runs in the page: what a thumb or a zoom-on-focus phone trips on.
function touchFaults() {
  const found = [];
  const shown = (el) => {
    const style = getComputedStyle(el);
    const box = el.getBoundingClientRect();
    return (
      style.display !== "none" && style.visibility !== "hidden" && box.width > 1 && box.height > 1
    );
  };
  const label = (el) =>
    el.getAttribute("aria-label") ?? el.textContent?.trim().slice(0, 30) ?? el.tagName;
  for (const el of document.querySelectorAll(
    "input:not([type=checkbox]):not([type=radio]):not([type=file]), textarea, select",
  )) {
    if (shown(el) && Number.parseFloat(getComputedStyle(el).fontSize) < 16)
      found.push(`the field "${label(el)}" has ${getComputedStyle(el).fontSize} text`);
  }
  for (const el of document.querySelectorAll(
    "nav[aria-label='Settings sections'] a, #drive-title ~ * button, section[aria-labelledby='drive-title'] button, section[aria-labelledby='drive-title'] nav a, [role=dialog] button",
  )) {
    if (shown(el) && el.getBoundingClientRect().height < 43.5)
      found.push(`"${label(el)}" is ${Math.round(el.getBoundingClientRect().height)} px high`);
  }
  for (const cell of document.querySelectorAll("[data-markdown] td, [data-markdown] th")) {
    const walker = document.createTreeWalker(cell, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      for (const word of node.textContent.matchAll(/\S+/g)) {
        const range = document.createRange();
        range.setStart(node, word.index);
        range.setEnd(node, word.index + word[0].length);
        if (range.getClientRects().length > 1)
          found.push(`the word "${word[0]}" breaks inside a table cell`);
      }
    }
  }
  return found;
}

test("smoke/US-21.2 the settings pages, usage, the template import and the Drive fit a phone and keep their tap targets", async ({
  page,
  platform,
}) => {
  test.setTimeout(300_000);
  const api = await platform.setup();
  const project = (await api("/v1/projects")).items[0];
  await api("/v1/drive/file", {
    method: "POST",
    status: 200,
    data: { scope: "organization", path: "reports/plan.md", text: `# Plan\n\n${table}\n` },
  });
  await createIssue(api, {
    title: "Fix the cart total when a coupon and a gift card are both applied at checkout",
    project_id: project.id,
  });
  await api(`/v1/projects/${project.id}/update`, {
    method: "POST",
    data: {
      instructions: "# Ship small\n\nOne change per pull request, with the test that proves it.",
    },
  });
  await api("/v1/rules", {
    method: "POST",
    data: {
      owner_type: "project",
      project_id: project.id,
      key: "review-before-merging-anything-that-touches-checkout",
      description: "A second person reads every change to checkout before it merges",
      load_mode: "always",
      selector: {},
      body: "Ask for a review.",
      enabled: true,
    },
  });
  await signIn(page, platform);

  const routes = [
    "/settings/templates",
    "/settings/approvals",
    "/settings/guards",
    "/settings/rules",
    "/settings/github",
    "/usage",
    `/projects/${project.id}?tab=issues`,
    `/projects/${project.id}?tab=context`,
    "/drive/organization/",
    "/drive/organization/reports/",
    "/drive/organization/reports/plan.md",
    "/drive/organization/reports/plan.md?history=true",
    "/drive/member/",
    `/drive/project/${project.id}/`,
  ];
  const main = page.getByRole("main");
  const text = (value) => main.getByText(value).filter({ visible: true }).first();
  const projectReady = main.getByRole("button", { name: "Pause project" });
  const markdownTable = main.locator("[data-markdown] table");
  const empty = text(/^Nothing in .+ here yet\.$/);
  const content = {
    "/settings/templates": [main.locator("[data-template]")],
    "/settings/approvals": [
      text("Nothing waits for a decision."),
      text("Nothing has been decided yet."),
    ],
    "/settings/guards": [main.getByRole("textbox").first()],
    "/settings/rules": [text("The organization owns no rules yet.")],
    "/settings/github": [text(/GREMLET_PUBLIC_URL/)],
    "/usage": [text("Nothing has been used in this period.")],
    [`/projects/${project.id}?tab=issues`]: [
      projectReady,
      main.locator("[data-issue-row]").first(),
    ],
    [`/projects/${project.id}?tab=context`]: [
      projectReady,
      text("review-before-merging-anything-that-touches-checkout"),
    ],
    "/drive/organization/": [text(/ B used$/), text(/^\d+ files?$/)],
    "/drive/organization/reports/": [
      text(/ B used$/),
      main.getByRole("link", { name: /plan\.md/ }),
    ],
    "/drive/organization/reports/plan.md": [markdownTable],
    "/drive/organization/reports/plan.md?history=true": [markdownTable, text("Current")],
    "/drive/member/": [text(/ B used$/), empty],
    [`/drive/project/${project.id}/`]: [text(/ B used$/), empty],
  };
  const problems = [];
  const check = async (where) => {
    await page.evaluate(() =>
      Promise.all(
        document
          .getAnimations()
          .filter((a) => a.effect?.getComputedTiming().endTime !== Number.POSITIVE_INFINITY)
          .map((a) => a.finished.catch(() => undefined)),
      ),
    );
    for (const problem of [
      ...(await page.evaluate(misfits)),
      ...(await page.evaluate(touchFaults)),
    ])
      problems.push(`${where}: ${problem}`);
  };
  for (const width of widths) {
    await page.setViewportSize({ width, height: 800 });
    for (const route of routes) {
      await page.goto(`${platform.origin}${route}`);
      await expect(page.locator("[data-slot='skeleton']")).toHaveCount(0);
      await expect(page.getByText(/^Loading\b/)).toHaveCount(0);
      for (const ready of content[route]) await expect(ready, route).toBeVisible();
      await page.evaluate(() => document.fonts.ready);
      await check(`${width} px ${route}`);
      if (shots) {
        const dir = resolve(shots, String(width));
        await mkdir(dir, { recursive: true });
        await page.screenshot({
          path: resolve(dir, `${route.replace(/^\//, "").replace(/[^a-z0-9]+/gi, "-")}.png`),
          fullPage: true,
        });
      }
    }
    await page.goto(`${platform.origin}/settings/templates`);
    await page.getByRole("button", { name: "Import a template file" }).click();
    await expect(page.getByRole("dialog")).toBeVisible();
    await check(`${width} px import dialog`);
    await page.goto(`${platform.origin}/drive/organization/`);
    await page.getByRole("button", { name: "New file" }).click();
    await expect(page.getByRole("dialog")).toBeVisible();
    await check(`${width} px new file dialog`);
    await page.setViewportSize({ width, height: 568 });
    const box = await page.getByRole("dialog").boundingBox();
    if (!box || box.y < 0 || box.y + box.height > 568)
      problems.push(`${width} px: the new file dialog does not fit a 568 px screen`);
  }
  for (const width of widths) {
    await page.setViewportSize({ width, height: 800 });
    await page.goto(`${platform.origin}/settings/security`);
    const pill = page.locator("nav[aria-label='Settings sections'] a[aria-current=page]");
    await expect(pill).toBeInViewport({ ratio: 1 });
  }
  expect(problems).toEqual([]);
});

// Runs in the page: a policy field squeezed until its value is cut.
function squeezedFields() {
  return [...document.querySelectorAll("[data-hiring-policy] input, [data-hiring-policy] select")]
    .filter((el) => el.getBoundingClientRect().width > 1 && el.getBoundingClientRect().width < 96)
    .map(
      (el) =>
        `the field "${el.getAttribute("aria-label")}" is ${Math.round(el.getBoundingClientRect().width)} px wide`,
    );
}

test("smoke/US-21.2 the hiring policy, the workspace policy with a repository open, and the workers pages fit a phone", async ({
  page,
  platform,
}) => {
  test.setTimeout(300_000);
  const api = await platform.setup();
  const project = await api("/v1/projects", {
    method: "POST",
    status: 201,
    data: {
      name: "Atlas",
      key: "ATL",
      repository: { provider: "git", remote_url: "file:///srv/git/acme/atlas.git" },
    },
  });
  const team = await api("/v1/teams", {
    method: "POST",
    status: 201,
    data: { project_id: project.id, name: "Core team", harness: "codex", lead: { name: "Rivet" } },
  });
  await signIn(page, platform);

  const problems = [];
  const check = async (where) => {
    for (const problem of [
      ...(await page.evaluate(misfits)),
      ...(await page.evaluate(squeezedFields)),
    ])
      problems.push(`${where}: ${problem}`);
  };
  const settle = async () => {
    await expect(page.locator("[data-slot='skeleton']")).toHaveCount(0);
    await expect(page.getByText(/^Loading\b/)).toHaveCount(0);
    await page.evaluate(() => document.fonts.ready);
  };
  for (const width of widths) {
    await page.setViewportSize({ width, height: 800 });
    for (const [route, ready] of [
      ["/settings/hiring", page.locator("[data-hiring-policy] input").first()],
      [`/projects/${project.id}?tab=settings`, page.getByRole("button", { name: "Pause project" })],
      ["/workers", page.getByText("No workers connected")],
      ["/workers/pair", page.getByText("Pair a computer")],
    ]) {
      await page.goto(`${platform.origin}${route}`);
      await settle();
      await expect(ready, route).toBeVisible();
      await check(`${width} px ${route}`);
    }
    for (const route of [
      `/projects/${project.id}?tab=workspace`,
      `/teams/${team.id}?tab=settings`,
    ]) {
      await page.goto(`${platform.origin}${route}`);
      await settle();
      const repository = page.locator("summary", { hasText: "acme/atlas.git" });
      await repository.click();
      await expect(page.getByText("What is fetched for acme/atlas.git")).toBeVisible();
      await expect(page.getByText(/rep_[0-9a-f]{8}/)).toHaveCount(0);
      await check(`${width} px ${route} with the repository open`);
    }
  }
  expect(problems).toEqual([]);
});

test("smoke/US-21.2 the first screens of Issues, an issue and the inbox, and the paused banner, fit a phone", async ({
  page,
  platform,
  stub,
  scratch,
}) => {
  test.setTimeout(240_000);
  const api = await platform.setup();
  const { team } = await startRunWorker({ platform, api, stub, scratch }, [
    {
      when: "Tune the cache",
      steps: [
        {
          do: "tool",
          server: "gremlet",
          name: "ask_question",
          input: {
            prompt: "Which eviction policy?",
            options: [
              { label: "LRU", effect: "Evicts the least recently used entry" },
              { label: "LFU", effect: "Evicts the least frequently used entry" },
            ],
          },
        },
        { do: "say", text: "asked" },
      ],
    },
  ]);
  const asked = await createIssue(api, { title: "Tune the cache", assignee_team_id: team.id });
  for (const n of [1, 2, 3, 4, 5])
    await createIssue(api, {
      title: `Fit check ${n}: add a retry limit to webhook delivery and cover it with an integration test`,
      assignee_team_id: team.id,
    });
  await expect
    .poll(async () => (await api("/v1/notifications/count")).action_required, { timeout: 30_000 })
    .toBe(1);
  await signIn(page, platform);

  const problems = [];
  const check = async (where) => {
    for (const problem of await page.evaluate(misfits)) problems.push(`${where}: ${problem}`);
    if (shots) {
      await mkdir(resolve(shots, "first-screens"), { recursive: true });
      await page.screenshot({
        path: resolve(shots, "first-screens", `${where.replace(/[^a-z0-9]+/gi, "-")}.png`),
      });
    }
  };
  const main = page.getByRole("main");
  let teamGate = Promise.resolve();
  await page.route(/\/v1\/teams\/[^/?]+$/, async (route) => {
    await teamGate;
    await route.continue();
  });
  for (const width of widths) {
    await page.setViewportSize({ width, height: width === 320 ? 568 : 800 });
    const height = page.viewportSize().height;

    await page.goto(`${platform.origin}/issues`);
    const first = main.locator("[data-issue-row]").first();
    await expect(first).toBeVisible();
    const row = await first.boundingBox();
    if (row.y + row.height > height)
      problems.push(`${width} px Issues: the first issue starts at ${row.y} px`);
    await check(`${width} px Issues`);

    let release;
    teamGate = new Promise((ok) => {
      release = ok;
    });
    await page.goto(`${platform.origin}/issues?issue=${asked.key}`);
    const tabs = main.getByRole("tablist", { name: "Show" }).getByRole("tab");
    await expect(tabs.first()).toBeVisible();
    const loading = await tabs.first().evaluate((el) => el.getBoundingClientRect().top);
    release();
    await expect(
      main.locator("header").getByRole("link", { name: team.name, exact: true }),
    ).toBeVisible();
    const tops = new Set(
      await tabs.evaluateAll((els) => els.map((el) => el.getBoundingClientRect().top)),
    );
    if (tops.size > 1) problems.push(`${width} px issue: the tabs wrap onto ${tops.size} rows`);
    const loaded = Math.min(...tops);
    if (loaded !== loading)
      problems.push(`${width} px issue: the tabs move ${loaded - loading} px when the team loads`);
    const log = main.getByRole("log", { name: "Conversation" });
    if (await log.evaluate((el) => el.scrollHeight > el.clientHeight + 1))
      problems.push(`${width} px issue: the conversation scrolls inside the page`);
    await check(`${width} px issue`);

    await page.goto(`${platform.origin}/inbox`);
    const card = main.locator('[data-notification="ask"]');
    await expect(card).toBeVisible();
    await expect(card.getByText("Evicts the least recently used entry")).toBeVisible();
    const top = (await card.boundingBox()).y;
    if (top > 200)
      problems.push(`${width} px inbox: the first card starts at ${Math.round(top)} px`);
    const said = ((await card.textContent()) ?? "").split("Which eviction policy?").length - 1;
    if (said !== 1) problems.push(`${width} px inbox: the card says its subject ${said} times`);
    await check(`${width} px inbox`);
  }

  await api("/v1/holds", { method: "POST", status: 201, data: { organization: true } });
  for (const width of widths) {
    await page.setViewportSize({ width, height: 800 });
    await page.goto(`${platform.origin}/issues`);
    const banner = page.getByRole("status").filter({ hasText: "All teams are paused." });
    await expect(banner).toBeVisible();
    const box = await banner.boundingBox();
    if (box.height > 140) problems.push(`${width} px banner: ${Math.round(box.height)} px high`);
    await check(`${width} px banner`);
  }
  expect(problems).toEqual([]);
});
