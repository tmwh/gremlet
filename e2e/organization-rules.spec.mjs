import { expect, test } from "./fixtures.mjs";
import { signIn } from "./runs.mjs";

test("smoke/Rules: the organization writes a rule, changes it, rolls it back and archives it", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  await signIn(page, platform);
  await page.goto(`${platform.origin}/settings/rules`);
  await expect(page.locator("[data-organization-rules-empty]")).toBeVisible();

  await page.getByRole("button", { name: "New rule" }).click();
  await page.getByLabel("Key", { exact: true }).fill("tests-first");
  await page.getByLabel("Description", { exact: true }).fill("Write tests first");
  await page.getByLabel("Text", { exact: true }).fill("Write the test, then the code.");
  await page.getByRole("button", { name: "Save rule" }).click();
  const row = page.locator('[data-rule="tests-first"]');
  await expect(row).toContainText("v1");
  const listed = await api("/v1/rules?owner_type=organization&kind=rule");
  expect(listed.items.map((rule) => rule.key)).toEqual(["tests-first"]);

  await row.click();
  await page
    .getByLabel("Text", { exact: true })
    .fill("Write the failing test first, then the code.");
  await page.getByRole("button", { name: "Save rule" }).click();
  await expect(row).toContainText("v2");

  await row.click();
  await page.getByRole("button", { name: "Roll back to v1" }).click();
  await expect(page.locator("[data-version='3']")).toBeVisible();
  await page.getByRole("button", { name: "Cancel" }).click();
  await expect(row).toContainText("v3");
  const [current] = (await api("/v1/rules?owner_type=organization&kind=rule")).items;
  expect(current.current_version).toBe(3);
  expect(current.version.body).toBe("Write the test, then the code.");

  await row.click();
  await page.getByRole("button", { name: "Archive" }).click();
  await expect(row).toContainText("Archived");
});
