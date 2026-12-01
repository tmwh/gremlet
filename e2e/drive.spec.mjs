import { expect, test } from "./fixtures.mjs";
import { signIn } from "./runs.mjs";

test("smoke/Drive: the organization's Drive takes a file, keeps its versions, restores one and brings back a deleted file", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  await signIn(page, platform);
  await page.goto(`${platform.origin}/drive/organization/`);
  await expect(page.locator("[data-drive-empty]")).toBeVisible();

  await page.getByRole("button", { name: "New file" }).click();
  await page.getByLabel("Path", { exact: true }).fill("reports/plan.md");
  await page.getByLabel("Text", { exact: true }).fill("# Plan\n\nShip on Monday.");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page).toHaveURL(/\/drive\/organization\/reports\/plan\.md$/);
  await expect(page.getByRole("heading", { name: "plan.md" })).toBeVisible();
  await expect(page.getByText("Ship on Monday.")).toBeVisible();

  await page.getByRole("button", { name: "Edit", exact: true }).click();
  await page.getByLabel("Text", { exact: true }).fill("# Plan\n\nShip on Tuesday.");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByText("Ship on Tuesday.")).toBeVisible();
  await expect(page.getByText(/Version 2/).first()).toBeVisible();

  await page.getByRole("link", { name: "History" }).click();
  await page.locator("[data-version='1']").getByRole("button", { name: "Restore" }).click();
  await expect(page.getByText("Ship on Monday.")).toBeVisible();
  const read = await api("/v1/drive/file?scope=organization&path=reports/plan.md");
  expect(read.version.version).toBe(3);

  await page.getByRole("button", { name: "Delete", exact: true }).click();
  await expect(page.locator("[data-drive-folder]")).toBeVisible();
  await expect(page.locator("[data-drive-empty]")).toBeVisible();
  await page.getByRole("link", { name: "Show deleted files" }).click();
  await expect(page.locator("[data-drive-deleted]")).toContainText("reports/plan.md");
  await page.locator("[data-drive-deleted]").click();
  await expect(page.locator('[data-drive-file-state="deleted"]')).toBeVisible();
  await page.locator("[data-version='3']").getByRole("button", { name: "Restore" }).click();
  await expect(page.getByText("Restored as version 4.")).toBeVisible();
  await page.goto(`${platform.origin}/drive/organization/reports/`);
  await expect(page.locator('[data-drive-entry="reports/plan.md"]')).toBeVisible();

  await page.getByRole("button", { name: "New file" }).click();
  await page.getByLabel("Path", { exact: true }).fill("reports/Plan.md");
  await page.getByLabel("Text", { exact: true }).fill("again");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.locator("[data-drive-problem]")).toContainText("too close to reports/plan.md");
});
