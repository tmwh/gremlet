import { misfits } from "./fit-check.mjs";
import { expect, test } from "./fixtures.mjs";
import { signIn } from "./runs.mjs";

async function startDevice(origin, scope) {
  const response = await fetch(`${origin}/oauth/device_authorization`, {
    method: "POST",
    headers: { "content-type": "application/x-www-form-urlencoded" },
    body: new URLSearchParams({ client_id: "gremlet-cli", scope }),
  });
  expect(response.status).toBe(200);
  return response.json();
}

async function poll(origin, deviceCode) {
  const response = await fetch(`${origin}/oauth/token`, {
    method: "POST",
    headers: { "content-type": "application/x-www-form-urlencoded" },
    body: new URLSearchParams({
      grant_type: "urn:ietf:params:oauth:grant-type:device_code",
      client_id: "gremlet-cli",
      device_code: deviceCode,
    }),
  });
  return { status: response.status, body: await response.json() };
}

test("smoke/device sign-in: a member approves only the ticked scopes, never from the link alone", async ({
  page,
  platform,
}) => {
  await platform.setup();
  const started = await startDevice(platform.origin, "read issues workers usage.read");
  await signIn(page, platform);
  await page.goto(`${platform.origin}/device?code=${started.user_code}`);
  const card = page.locator('[data-device-state="review"]');
  await expect(card).toBeVisible();
  await expect(card.locator("[data-device-origin]")).toContainText(
    "Approve only a sign-in you started",
  );
  await expect(card.locator("[data-device-code]")).toHaveText(started.user_code.toUpperCase());
  await expect(card.locator('[data-scope="read"]')).toBeChecked();
  await expect(card.locator('[data-scope="issues"]')).toBeChecked();
  await expect(card.locator('[data-scope="workers"]')).not.toBeChecked();
  await expect(card.locator('[data-scope="usage.read"]')).toBeEnabled();
  await expect(card.locator('[data-scope="usage.read"]')).not.toBeChecked();
  await expect(card.locator("[data-elevated-ticked]")).toHaveCount(0);
  expect((await poll(platform.origin, started.device_code)).body.error).toBe(
    "authorization_pending",
  );

  await card.locator('[data-scope="issues"]').uncheck();
  await card.locator('[data-scope="read"]').uncheck();
  await expect(card.locator("[data-tick-one]")).toBeVisible();
  await expect(card.getByRole("button", { name: "Approve", exact: true })).toBeDisabled();
  await card.locator('[data-scope="read"]').check();
  await card.getByRole("button", { name: "Approve", exact: true }).click();
  await expect(page.locator('[data-device-state="approved"]')).toContainText(
    "Go back to your terminal",
  );
  await expect
    .poll(async () => (await poll(platform.origin, started.device_code)).status)
    .toBe(200);
});

test("smoke/device sign-in: a member denies a typed code, and wrong codes are refused, then limited", async ({
  page,
  platform,
}) => {
  await platform.setup();
  const started = await startDevice(platform.origin, "read");
  await signIn(page, platform);
  await page.goto(`${platform.origin}/device`);
  await page.getByLabel("Code from your terminal").fill(started.user_code);
  await page.getByRole("button", { name: "Continue", exact: true }).click();
  await expect(page.locator('[data-device-state="review"]')).toBeVisible();
  await page.getByRole("button", { name: "Deny", exact: true }).click();
  await expect(page.locator('[data-device-state="denied"]')).toContainText("Nothing was signed in");
  await expect
    .poll(async () => (await poll(platform.origin, started.device_code)).body.error)
    .toBe("access_denied");

  for (let wrong = 0; wrong < 5; wrong++) {
    await page.goto(`${platform.origin}/device`);
    await page.getByLabel("Code from your terminal").fill(`ZZZZ-ZZZ${wrong}`);
    await page.getByRole("button", { name: "Continue", exact: true }).click();
    await expect(page.locator('[data-device-state="missing"]')).toContainText(
      "No sign-in is waiting",
    );
  }
  await page.goto(`${platform.origin}/device`);
  await page.getByLabel("Code from your terminal").fill("ZZZZ-ZZZZ");
  await page.getByRole("button", { name: "Continue", exact: true }).click();
  await expect(page.locator('[data-device-state="limited"]')).toContainText("Too many wrong codes");
});

test("smoke/device sign-in: the page fits a phone in every state", async ({ page, platform }) => {
  await platform.setup();
  const started = await startDevice(platform.origin, "read issues workers teams.manage staffing");
  await signIn(page, platform);
  const problems = [];
  for (const width of [320, 360, 390, 430]) {
    await page.setViewportSize({ width, height: 800 });
    await page.goto(`${platform.origin}/device`);
    await expect(page.getByLabel("Code from your terminal")).toBeVisible();
    for (const problem of await page.evaluate(misfits)) problems.push(`${width} code: ${problem}`);
    await page.goto(`${platform.origin}/device?code=${started.user_code}`);
    const card = page.locator('[data-device-state="review"]');
    await expect(card).toBeVisible();
    await card.locator('[data-scope="workers"]').check();
    await expect(card.locator("[data-elevated-ticked]")).toBeVisible();
    for (const problem of await page.evaluate(misfits))
      problems.push(`${width} review: ${problem}`);
    const small = await page.evaluate(() =>
      [
        ...document.querySelectorAll(
          "main button, main label, main input:not([type=checkbox]):not([type=radio])",
        ),
      ]
        .map((el) => [el.textContent.slice(0, 20), Math.round(el.getBoundingClientRect().height)])
        .filter(([, height]) => height < 44),
    );
    if (width === 390) expect(small, "tap targets of 44 px").toEqual([]);
    await page.goto(`${platform.origin}/device?code=ZZZZ-ZZZZ`);
    await expect(page.locator('[data-device-state="missing"]')).toBeVisible();
    for (const problem of await page.evaluate(misfits))
      problems.push(`${width} missing: ${problem}`);
  }
  expect(problems).toEqual([]);
});

test("smoke/device sign-in: choosing the second organization reads the code again there and the token belongs to it", async ({
  page,
  platform,
}) => {
  await platform.setup();
  const started = await startDevice(platform.origin, "read issues budgets.manage");
  const secondId = await platform.addOrganization("Side Yard", "member");
  await signIn(page, platform);
  const { organizations } = await page.evaluate(async () =>
    (await fetch("/v1/session", { credentials: "include" })).json(),
  );
  expect(organizations.map((org) => org.id)).toContain(secondId);
  const first = organizations.find((org) => org.id !== secondId);

  await page.goto(`${platform.origin}/device?code=${started.user_code}`);
  const card = page.locator('[data-device-state="review"]');
  await expect(card).toBeVisible();
  const shown = card.getByRole("radio");
  await expect(shown).toHaveCount(2);
  await expect(card.getByRole("radio", { name: new RegExp(first.name) })).toBeChecked();
  await expect(card.locator('[data-scope="budgets.manage"]')).toBeEnabled();
  await expect(card.locator('[data-scope="budgets.manage"]')).not.toBeChecked();
  await card.locator('[data-scope="budgets.manage"]').check();
  await expect(card.locator('[data-scope="budgets.manage"]')).toBeChecked();

  await card.getByRole("radio", { name: /Side Yard/ }).check();
  await expect(card.getByRole("radio", { name: /Side Yard/ })).toBeChecked();
  await expect(card.locator('[data-scope="read"]')).toBeChecked();
  await expect(card.locator('[data-scope="issues"]')).toBeChecked();
  await expect(card.locator('[data-scope="budgets.manage"]')).not.toBeChecked();
  await expect(card.locator('[data-scope="budgets.manage"]')).toBeDisabled();
  await expect(card).toContainText("The CLI will act as you in Side Yard");
  await card.getByRole("button", { name: "Approve", exact: true }).click();
  await expect(page.locator('[data-device-state="approved"]')).toContainText("Side Yard");

  let token;
  let granted;
  await expect
    .poll(async () => {
      const answer = await poll(platform.origin, started.device_code);
      token = answer.body.access_token;
      granted = answer.body.scope;
      return answer.status;
    })
    .toBe(200);
  const read = async (organization) =>
    fetch(`${platform.origin}/v1/members`, {
      headers: { Authorization: `Bearer ${token}`, "Gremlet-Organization": organization },
    });
  expect((await read(secondId)).status).toBe(200);
  expect((await read(first.id)).status).not.toBe(200);
  expect(granted.split(" ").sort()).toEqual(["issues", "read"]);
});
