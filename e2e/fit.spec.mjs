import { mkdir } from "node:fs/promises";
import { resolve } from "node:path";
import { expect, test } from "./fixtures.mjs";
import { createIssue, runs, signIn, startRunWorker } from "./runs.mjs";

const widths = [320, 360, 390, 430];
// Soot is the default and narrowest; Machine room sets the whole interface in monospace.
const themes = ["soot", "machine"];
const shots = process.env.GREMLET_FIT_SHOTS;

// Runs in the page: what scrolls the page sideways, sticks out of the screen, or is cut off.
function misfits() {
  const width = document.documentElement.clientWidth;
  const found = [];
  const name = (el) => {
    const label = el.getAttribute("aria-label") ?? el.textContent?.trim().slice(0, 40) ?? "";
    return `<${el.tagName.toLowerCase()}${el.getAttribute("role") ? ` role=${el.getAttribute("role")}` : ""}> "${label}"`;
  };
  const scrolls = (el) => {
    for (let node = el.parentElement; node && node !== document.body; node = node.parentElement) {
      const { overflowX } = getComputedStyle(node);
      if (overflowX === "auto" || overflowX === "scroll") return true;
    }
    return false;
  };
  const page = document.scrollingElement;
  if (page.scrollWidth > width + 1)
    found.push(`the page scrolls sideways (${page.scrollWidth} px wide)`);
  const reported = [];
  for (const el of document.body.querySelectorAll("*")) {
    if (reported.some((parent) => parent.contains(el))) continue;
    const style = getComputedStyle(el);
    if (style.display === "none" || style.visibility === "hidden") continue;
    const box = el.getBoundingClientRect();
    if (box.width <= 1 || box.height <= 1 || el.closest("[aria-hidden='true'], [inert]")) continue;
    if (!scrolls(el) && (box.right > width + 1 || box.left < -1)) {
      found.push(`${name(el)} reaches ${Math.round(box.left)} to ${Math.round(box.right)} px`);
      reported.push(el);
      continue;
    }
    if (
      (style.overflowX === "auto" || style.overflowX === "scroll") &&
      el.scrollWidth > el.clientWidth + 1 &&
      !el.matches("pre, code, [data-scrolls-sideways]")
    ) {
      const edge = el.getBoundingClientRect().right;
      const culprit = [...el.querySelectorAll("*")].find(
        (child) => child.getBoundingClientRect().right > edge + 1 && !child.firstElementChild,
      );
      found.push(
        `${name(el)} scrolls sideways (${el.scrollWidth} px in ${el.clientWidth} px)${culprit ? ` because of ${name(culprit)} ${culprit.className}` : ""}`,
      );
      reported.push(el);
      continue;
    }
    const cut =
      (style.overflowX === "hidden" || style.overflowX === "clip") &&
      style.textOverflow !== "ellipsis" &&
      el.scrollWidth > el.clientWidth + 1 &&
      el.textContent?.trim();
    if (cut) {
      found.push(`${name(el)} cuts off its text (${el.scrollWidth} px in ${el.clientWidth} px)`);
      reported.push(el);
    }
  }
  return found;
}

test("smoke/US-21.2 every screen fits a phone from 320 to 430 px wide in a narrow and a wide theme", async ({
  page,
  platform,
  stub,
  scratch,
}) => {
  test.setTimeout(600_000);
  const api = await platform.setup();
  const { project, team } = await startRunWorker({ platform, api, stub, scratch }, [
    {
      when: "Ask check",
      steps: [
        {
          do: "tool",
          server: "gremlet",
          name: "ask_question",
          input: {
            prompt: "Which retry limit should webhook delivery use for the slow partner endpoints?",
            options: [
              { label: "Three attempts", effect: "Keeps the limit at three and adds a setting" },
              {
                label: "Exponential-backoff-with-jitter-and-a-dead-letter-queue",
                effect: "Retries for up to a day, then parks the delivery for a person to look at",
              },
              { label: "No limit", effect: "Retries until the endpoint answers" },
            ],
          },
        },
        {
          do: "tool",
          server: "gremlet",
          name: "ask_secret",
          input: {
            prompt: "The partner's webhook signing key",
            name: "PARTNER_WEBHOOK_SIGNING_KEY",
          },
        },
        {
          do: "tool",
          server: "gremlet",
          name: "ask_manual_step",
          input: {
            prompt: "Sign in to the partner console",
            command:
              "partnerctl login --profile production --region eu-west-1 --scopes webhooks:write,deliveries:read",
          },
        },
        {
          do: "tool",
          server: "gremlet",
          name: "ask_approval",
          input: {
            summary: "Post the retry plan on the issue",
            tool: "comment_add",
            input: {
              issue: "SHOP-2",
              body: "Retry plan: three attempts, then a dead-letter queue.",
            },
          },
        },
        {
          do: "tool",
          name: "shell",
          input: {
            command:
              "curl -sS https://partner.example.com/api/v2/webhooks/deliveries?status=failed&limit=100",
          },
          ask: true,
        },
      ],
    },
    {
      when: "Fit check",
      steps: [
        {
          do: "say",
          text: "Starting on the retry limit for webhook delivery. I will run the slow integration test first.",
        },
        {
          do: "tool",
          name: "shell",
          input: {
            command:
              "cargo test --locked -p gremlet-worker --test checkouts -- shared_checkout_parks_untracked_work",
          },
        },
        {
          do: "tool",
          name: "read",
          input: {
            path: "crates/gremlet-worker/src/run/workspace/shared/checkouts_and_recovery_copies.rs",
          },
        },
        {
          do: "say",
          text: "Done: https://example.com/a/very/long/link/that/does/not/break/naturally/anywhere/at/all",
        },
      ],
    },
  ]);
  const issue = await createIssue(api, {
    title: "Fit check: add a retry limit to webhook delivery and cover it with an integration test",
    description: "Supercalifragilisticexpialidocious-identifier-without-any-spaces-in-it",
    project_id: project.id,
    assignee_team_id: team.id,
  });
  await expect
    .poll(async () => (await runs(api, issue))[0]?.outcome, { timeout: 30_000 })
    .toBe("finished");
  await api(`/v1/issues/${issue.id}/comments`, {
    method: "POST",
    status: 201,
    data: {
      body: "Keep it at three attempts, and put the limit in the organization settings.",
      delivery: "queue",
      client_key: "fit-1",
    },
  });
  const asking = [];
  for (const title of ["Ask check", "Ask check for someone else"]) {
    const asked = await createIssue(api, {
      title,
      project_id: project.id,
      assignee_team_id: team.id,
    });
    await expect
      .poll(async () => (await runs(api, asked))[0]?.state, { timeout: 30_000 })
      .toBe("ended");
    asking.push(asked);
  }
  const organization = await api("/v1/organization");
  const member = await platform.addMember(organization.id);
  await api(`/v1/issues/${asking[1].id}/update`, {
    method: "POST",
    data: { responsible_member_id: member.memberId },
  });
  const [worker] = (await api("/v1/workers")).items;
  await api("/v1/rules", {
    method: "POST",
    data: {
      owner_type: "organization",
      key: "review-checklist-for-every-pull-request-in-every-team",
      description: "What every pull request needs before review, with tests and a written summary",
      load_mode: "always",
      selector: { disciplines: ["engineering"] },
      body: "Tests first.",
      enabled: true,
    },
  });
  await api("/v1/memory/flaky-proto-check-after-a-rebase", {
    method: "POST",
    data: {
      team_id: team.id,
      description:
        "The breaking-change check fails once after a rebase; rerun it before investigating",
      body: "Rerun once.",
    },
  });
  await signIn(page, platform);

  const routes = [
    "/inbox",
    "/inbox?tab=updates",
    "/issues",
    `/issues?issue=${issue.key}`,
    ...asking.map((asked) => `/issues?issue=${asked.key}`),
    "/issues?dialog=new-issue",
    "/issues?dialog=palette",
    "/teams",
    `/teams/${team.id}`,
    `/teams/${team.id}?tab=queue`,
    `/teams/${team.id}?tab=roster`,
    `/teams/${team.id}?tab=context`,
    `/teams/${team.id}?tab=settings`,
    "/projects",
    `/projects/${project.id}`,
    `/projects/${project.id}?tab=workspace`,
    `/projects/${project.id}?tab=settings`,
    "/workers",
    "/workers/pair?code=K7Q4-MXAB",
    `/workers/${worker.id}`,
    "/usage",
    "/settings",
    "/settings/notifications",
    "/settings/api-keys",
    "/settings/security",
    "/more",
    "/design",
  ];
  const askRoutes = new Set(asking.map((asked) => `/issues?issue=${asked.key}`));
  const harnessButton = (page, name) =>
    page.getByRole("list", { name: "Harnesses" }).getByRole("button", { name }).first();
  const contextView = async (page, view, button) => {
    await page.getByRole("button", { name: view, exact: true }).click();
    await page.getByRole("button", { name: button }).click();
  };
  const dialogs = [
    [`/teams/${team.id}?tab=context`, "rule", (page) => contextView(page, "Rules", "New rule")],
    [
      `/teams/${team.id}?tab=context`,
      "memory",
      (page) => contextView(page, "Memory", "Add an entry"),
    ],
    ["/workers", "add-worker", (page) => page.getByRole("button", { name: "Add worker" }).click()],
    [
      "/workers",
      "add-worker-server",
      async (page) => {
        await page.getByRole("button", { name: "Add worker" }).click();
        await page
          .getByRole("dialog")
          .getByRole("radio", { name: /A shared Linux server/ })
          .check();
      },
    ],
    [
      `/workers/${worker.id}`,
      "remove",
      (page) => page.getByRole("button", { name: "Remove worker" }).click(),
    ],
    [
      `/workers/${worker.id}`,
      "sign-in",
      async (page) => {
        await harnessButton(page, /^(Sign in|Use this login)$/).click();
        const read = page.getByRole("dialog").getByRole("button", { name: "Read the notice" });
        if (await read.isVisible()) await read.click();
        await expect(page.getByRole("dialog").getByRole("checkbox")).toBeVisible();
      },
    ],
    [
      "/settings/api-keys",
      "key",
      (page) =>
        page
          .getByRole("list", { name: "API keys by harness" })
          .getByRole("button", { name: /^(Add|Replace) key$/ })
          .first()
          .click(),
    ],
  ];
  const problems = [];
  for (const theme of themes) {
    await page.evaluate((id) => localStorage.setItem("gremlet.theme-id", id), theme);
    for (const width of widths) {
      await page.setViewportSize({ width, height: 800 });
      for (const route of routes) {
        await page.goto(`${platform.origin}${route}`);
        await expect(page.locator("nav[aria-label='Sections']")).toBeVisible();
        if (route !== "/design") {
          await expect(page.locator("[data-slot='skeleton']")).toHaveCount(0);
          await expect(page.getByText(/^Loading\b/)).toHaveCount(0);
        }
        if (askRoutes.has(route)) await expect(page.locator("[data-request]")).toHaveCount(5);
        await page.evaluate(() => document.fonts.ready);
        for (const problem of await page.evaluate(misfits))
          problems.push(`${theme} ${width} px ${route}: ${problem}`);
        if (shots) {
          const dir = resolve(shots, theme, String(width));
          await mkdir(dir, { recursive: true });
          const file = route.replace(/^\//, "").replace(/[^a-z0-9]+/gi, "-") || "root";
          await page.screenshot({ path: resolve(dir, `${file}.png`), fullPage: true });
        }
      }
      for (const [route, name, open] of dialogs) {
        await page.goto(`${platform.origin}${route}`);
        await expect(page.getByText(/^Loading\b/)).toHaveCount(0);
        await open(page);
        await expect(page.getByRole("dialog")).toBeVisible();
        for (const problem of await page.evaluate(misfits))
          problems.push(`${theme} ${width} px ${route} ${name} dialog: ${problem}`);
        if (shots) {
          const dir = resolve(shots, theme, String(width));
          await page.screenshot({ path: resolve(dir, `dialog-${name}.png`) });
        }
      }
    }
  }
  expect(problems).toEqual([]);
});
