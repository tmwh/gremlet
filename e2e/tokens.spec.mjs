import { expect, test } from "./fixtures.mjs";
import { signIn } from "./runs.mjs";

test("smoke/Tokens: a member makes a personal access token, uses it once, and revokes it", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const organization = (await api("/v1/organization")).id;
  await signIn(page, platform);
  await page.goto(`${platform.origin}/settings/tokens`);
  await expect(page.getByText(/^No tokens\./)).toBeVisible();

  await page.getByRole("button", { name: "New token" }).click();
  const dialog = page.getByRole("dialog");
  const create = dialog.getByRole("button", { name: "Create token" });
  await create.click();
  await expect(dialog.getByText("Give it a name.")).toBeVisible();
  await dialog.getByLabel("Name").fill("build server");
  await create.click();
  await expect(dialog.getByText("Choose where it is used.")).toBeVisible();
  await dialog.getByLabel(/CLI, REST and the change stream/).check();
  await create.click();
  await expect(dialog.getByText("Tick at least one thing it may do.")).toBeVisible();
  await dialog.locator("[data-scope='read']").check();
  await create.click();

  const shown = page.locator("[data-token-made] input[readonly]");
  await expect(shown).toBeVisible();
  const token = await shown.inputValue();
  expect(token.length).toBeGreaterThan(20);
  await page.getByRole("button", { name: "Done" }).click();
  await expect(page.locator("[data-token-state='active']")).toContainText("build server");
  await expect(page.locator("[data-token-state='active']")).toContainText(`…${token.slice(-4)}`);
  expect(await page.content()).not.toContain(token);

  const call = () =>
    fetch(new URL("/v1/projects", platform.origin), {
      headers: { Authorization: `Bearer ${token}`, "Gremlet-Organization": organization },
    });
  expect((await call()).status).toBe(200);

  await page.getByRole("button", { name: "Revoke build server" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Revoke", exact: true }).click();
  await expect(page.locator("[data-token-state='revoked']")).toContainText("build server");
  await expect(page.getByRole("button", { name: "Revoke build server" })).toHaveCount(0);
  expect((await call()).status).toBe(401);
});
