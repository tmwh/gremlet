import { misfits } from "./fit-check.mjs";
import { expect, test } from "./fixtures.mjs";
import { signIn } from "./runs.mjs";

async function deviceToken(page, platform) {
  const started = await (
    await fetch(`${platform.origin}/oauth/device_authorization`, {
      method: "POST",
      headers: { "content-type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams({ client_id: "gremlet-cli", scope: "read" }),
    })
  ).json();
  await page.goto(`${platform.origin}/device?code=${started.user_code}`);
  await page.getByRole("button", { name: "Approve", exact: true }).click();
  await expect(page.locator('[data-device-state="approved"]')).toBeVisible();
  let token;
  await expect
    .poll(async () => {
      const answer = await fetch(`${platform.origin}/oauth/token`, {
        method: "POST",
        headers: { "content-type": "application/x-www-form-urlencoded" },
        body: new URLSearchParams({
          grant_type: "urn:ietf:params:oauth:grant-type:device_code",
          client_id: "gremlet-cli",
          device_code: started.device_code,
        }),
      });
      token = (await answer.json()).access_token;
      return answer.status;
    })
    .toBe(200);
  return token;
}

test("smoke/connected sign-ins: a member revokes a CLI sign-in and its token stops working", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const organization = (await api("/v1/organization")).id;
  await signIn(page, platform);
  await page.goto(`${platform.origin}/settings/tokens`);
  await expect(page.locator("[data-sign-ins-empty]")).toBeVisible();

  const token = await deviceToken(page, platform);
  const call = () =>
    fetch(`${platform.origin}/v1/projects`, {
      headers: { Authorization: `Bearer ${token}`, "Gremlet-Organization": organization },
    });
  expect((await call()).status).toBe(200);

  await page.goto(`${platform.origin}/settings/tokens`);
  const row = page.locator("[data-sign-in]");
  await expect(row).toHaveCount(1);
  await expect(row).toContainText("Gremlet CLI");
  await expect(row).toContainText("part of Gremlet");
  await expect(row.locator("[data-not-verified]")).toHaveCount(0);
  await row.getByRole("button", { name: /^Revoke/ }).click();
  const dialog = page.locator("[data-sign-in-confirm]");
  await expect(dialog).toContainText("has to ask you again");
  await dialog.getByRole("button", { name: "Disconnect" }).click();
  await expect(page.locator("[data-sign-ins-empty]")).toBeVisible();
  expect((await call()).status).toBe(401);
});

test("smoke/connected sign-ins: the list fits a phone", async ({ page, platform }) => {
  await platform.setup();
  await signIn(page, platform);
  await deviceToken(page, platform);
  const problems = [];
  for (const width of [320, 360, 390, 430]) {
    await page.setViewportSize({ width, height: 800 });
    await page.goto(`${platform.origin}/settings/tokens`);
    await expect(page.locator("[data-sign-in]")).toHaveCount(1);
    for (const problem of await page.evaluate(misfits)) problems.push(`${width}: ${problem}`);
    const small = await page.evaluate(() =>
      [...document.querySelectorAll("[data-sign-ins] button")]
        .map((el) => [el.textContent.slice(0, 20), Math.round(el.getBoundingClientRect().height)])
        .filter(([, height]) => height < 44),
    );
    if (width === 390) expect(small, "tap targets of 44 px").toEqual([]);
  }
  expect(problems).toEqual([]);
});
