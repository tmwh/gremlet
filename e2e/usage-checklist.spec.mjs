import { expect, test } from "./fixtures.mjs";
import { createIssue, signIn, startRunWorker } from "./runs.mjs";

const script = [{ when: "Plan the launch", steps: [{ do: "say", text: "plan-done-mark" }] }];

const noSideways = (page) =>
  page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);

test("smoke/usage sets a budget and a price, and the empty-instance checklist follows what exists", async ({
  page,
  platform,
  stub,
  scratch,
}) => {
  test.setTimeout(120_000);
  const api = await platform.setup();
  await signIn(page, platform);

  await page.goto(platform.origin + "/welcome");
  await expect(page.getByRole("heading", { name: "Nobody home yet" })).toBeVisible();
  const steps = page.locator("[data-step]");
  await expect(steps).toHaveCount(5);
  await expect(page.locator("[data-step=worker]")).toHaveAttribute("data-step-state", "current");
  await expect(page.locator("[data-step=issue]")).toHaveAttribute("data-step-state", "locked");
  await expect(page.getByRole("link", { name: "Get started" })).toBeVisible();

  await page.goto(platform.origin + "/usage");
  await expect(page.getByRole("heading", { name: "Usage and budgets" })).toBeVisible();
  await expect(page.locator("[data-tile=Tokens]")).toContainText("0");
  await expect(page.locator("[data-budgets-empty]")).toBeVisible();
  await expect(page.locator("[data-prices-empty]")).toContainText(
    "Money budgets work only after prices are set",
  );

  await page.getByLabel("Measure").selectOption("cost");
  await expect(page.locator("[data-cost-needs-prices]")).toBeVisible();
  await page.getByLabel("Measure").selectOption("run_seconds");
  await page.locator("[data-new-budget]").getByLabel("Limit").fill("1");
  await page.getByRole("button", { name: "New budget" }).click();
  const budget = page.locator("[data-budget]");
  await expect(budget).toContainText("The organization");
  await expect(budget).toContainText("0 h of 1 h");
  await expect(budget.locator("[data-budget-state=within]")).toBeVisible();
  await expect(page.getByRole("button", { name: "Raise" })).toHaveCount(0);

  const price = page.locator("[data-new-price]");
  await price.getByLabel("Provider").fill("openai");
  await price.getByLabel("Model").fill("gpt-e2e");
  await price.getByLabel(/^Input/).fill("2");
  await price.getByLabel(/^Output/).fill("8");
  await price.getByRole("button", { name: "Set price" }).click();
  await expect(page.locator("[data-price]")).toContainText("openai / gpt-e2e");
  await expect(page.locator("[data-prices-empty]")).toHaveCount(0);

  await page.setViewportSize({ width: 390, height: 844 });
  expect(await noSideways(page)).toBe(true);
  await page.goto(platform.origin + "/welcome");
  await expect(page.locator("[data-step=worker]")).toBeVisible();
  expect(await noSideways(page)).toBe(true);
  await page.setViewportSize({ width: 1280, height: 800 });

  const { team } = await startRunWorker({ platform, api, stub, scratch }, script);
  await createIssue(api, { title: "Plan the launch", assignee_team_id: team.id });
  await page.goto(platform.origin + "/welcome");
  for (const id of ["worker", "harness", "team", "issue"])
    await expect(page.locator(`[data-step=${id}]`)).toHaveAttribute("data-step-state", "done");
  await expect(page.locator("[data-step=repository]")).toHaveAttribute(
    "data-step-state",
    "current",
  );
  await expect(page.getByRole("link", { name: "Open Projects" })).toHaveAttribute(
    "href",
    "/projects",
  );
});
