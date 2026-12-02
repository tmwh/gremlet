import { expect, test } from "./fixtures.mjs";
import { signIn } from "./runs.mjs";

test("smoke/an admin invites by link and the invited person joins from the link", async ({
  page,
  browser,
  platform,
}) => {
  const api = await platform.setup();
  await signIn(page, platform);
  await page.goto(platform.origin + "/settings/members");
  await page.getByLabel("Role", { exact: true }).selectOption("member");
  await page.getByLabel("Email (optional)").fill("dana@example.test");
  await page.getByRole("button", { name: "Make a link" }).click();
  const link = await page.getByLabel("Invitation link").inputValue();
  expect(new URL(link).pathname).toMatch(/^\/invite\/[A-Za-z0-9_-]{43}$/);
  await expect(page.getByText("Member · dana@example.test")).toBeVisible();

  const invited = await browser.newContext();
  try {
    const guest = await invited.newPage();
    await guest.goto(link);
    await expect(guest.getByRole("heading", { name: /^Join / })).toBeVisible();
    await expect(guest.getByLabel("Email")).toHaveValue("");
    await guest.getByLabel("Email").fill("eve@example.test");
    await guest.getByLabel("Name").fill("Dana");
    await guest.getByLabel("Password").fill("a long enough password");
    await guest.getByRole("button", { name: "Join" }).click();
    await expect(guest.getByText("This link does not work with this email address")).toBeVisible();
    await guest.getByLabel("Email").fill("dana@example.test");
    await guest.getByLabel("Password").fill("a long enough password");
    await guest.getByRole("button", { name: "Join" }).click();
    await expect(guest).toHaveURL(platform.origin + "/issues");

    await guest.goto(link);
    await expect(
      guest.getByRole("heading", { name: "This invitation link no longer works" }),
    ).toBeVisible();
  } finally {
    await invited.close();
  }

  const { items } = await api("/v1/members");
  expect(items).toEqual(
    expect.arrayContaining([expect.objectContaining({ name: "Dana", role: "member" })]),
  );
  await page.reload();
  await expect(page.getByText("Member · dana@example.test")).toHaveCount(0);
});
