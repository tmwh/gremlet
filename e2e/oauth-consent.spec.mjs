import { misfits } from "./fit-check.mjs";
import { expect, test } from "./fixtures.mjs";
import { signIn } from "./runs.mjs";

const REDIRECT = "https://quill.example.com/callback";
const CHALLENGE = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

async function register(origin, redirect = REDIRECT) {
  const response = await fetch(`${origin}/oauth/register`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ client_name: "Gremlet Desktop", redirect_uris: [redirect] }),
  });
  expect(response.status).toBe(201);
  return (await response.json()).client_id;
}

function authorizeAddress(origin, clientId, redirect, scope) {
  const query = new URLSearchParams({
    response_type: "code",
    client_id: clientId,
    redirect_uri: redirect,
    scope,
    state: "xyz",
    resource: `${origin}/mcp`,
    code_challenge: CHALLENGE,
    code_challenge_method: "S256",
  });
  return `${origin}/oauth/authorize?${query}`;
}

async function start(origin, scope) {
  const clientId = await register(origin);
  const response = await fetch(authorizeAddress(origin, clientId, REDIRECT, scope), {
    redirect: "manual",
  });
  const location = response.headers.get("location");
  expect(location, "the consent address").toContain("/oauth/consent?request=oar_");
  return new URL(location).searchParams.get("request");
}

async function holdApp(page) {
  const seen = [];
  await page.route(`${REDIRECT}*`, (route) => {
    seen.push(route.request().url());
    return route.fulfill({ status: 200, contentType: "text/html", body: "the app" });
  });
  return seen;
}

test("smoke/oauth consent: a member allows only the ticked scopes and is sent back to the app", async ({
  page,
  platform,
}) => {
  await platform.setup();
  const request = await start(platform.origin, "read issues workers");
  await signIn(page, platform);
  const seen = await holdApp(page);
  await page.goto(`${platform.origin}/oauth/consent?request=${request}`);
  const card = page.locator('[data-consent-state="review"]');
  await expect(card).toBeVisible();
  await expect(card.locator("[data-return-host]")).toHaveText("quill.example.com");
  await expect(card.locator('[data-client-kind="registered"]')).toContainText("Not verified.");
  await expect(card.locator('[data-scope="read"]')).toBeChecked();
  await expect(card.locator('[data-scope="workers"]')).not.toBeChecked();
  await card.locator('[data-scope="issues"]').uncheck();
  await card.getByRole("button", { name: "Allow", exact: true }).click();
  await expect.poll(() => seen.length).toBe(1);
  const returned = new URL(seen[0]);
  expect(returned.searchParams.get("code")).toBeTruthy();
  expect(returned.searchParams.get("state")).toBe("xyz");
});

test("smoke/oauth consent: denying sends the member to the app with a refusal", async ({
  page,
  platform,
}) => {
  await platform.setup();
  const request = await start(platform.origin, "read");
  await signIn(page, platform);
  const seen = await holdApp(page);
  await page.goto(`${platform.origin}/oauth/consent?request=${request}`);
  await page.getByRole("button", { name: "Deny", exact: true }).click();
  await expect.poll(() => seen.length).toBe(1);
  expect(new URL(seen[0]).searchParams.get("error")).toBe("access_denied");
});

test("smoke/oauth consent: a request already answered is no longer valid", async ({
  page,
  platform,
}) => {
  await platform.setup();
  const request = await start(platform.origin, "read");
  await signIn(page, platform);
  const seen = await holdApp(page);
  await page.goto(`${platform.origin}/oauth/consent?request=${request}`);
  await page.getByRole("button", { name: "Deny", exact: true }).click();
  await expect.poll(() => seen.length).toBe(1);
  await page.goto(`${platform.origin}/oauth/consent?request=${request}`);
  await expect(page.locator('[data-consent-state="invalid"]')).toContainText(
    "This request is no longer valid",
  );
});

test("smoke/oauth consent: an app that cannot be trusted gets a page with no way to it", async ({
  page,
  platform,
}) => {
  await platform.setup();
  const clientId = await register(platform.origin);
  const mismatch = await fetch(
    authorizeAddress(platform.origin, clientId, "https://signin.quill-apps.example.net/cb", "read"),
    { redirect: "manual" },
  );
  const address = mismatch.headers.get("location");
  expect(address).toContain("error=redirect_mismatch");
  await page.goto(address);
  const refused = page.locator('[data-consent-error="redirect_mismatch"]');
  await expect(refused).toContainText("Nothing was allowed");
  await expect(page.locator("[data-refused-host]")).toHaveText(
    "It asked to send you to signin.quill-apps.example.net.",
  );
  await expect(page.locator("main a, main button:not([aria-haspopup])")).toHaveCount(0);

  await page.goto(
    `${platform.origin}/oauth/consent?error=unknown_client&error_description=Evil&client=Quill`,
  );
  await expect(page.locator('[data-consent-error="unknown_client"]')).toContainText(
    "Gremlet does not know this app",
  );
  await expect(page.locator("main")).not.toContainText("Evil");
  await expect(page.locator("main")).not.toContainText("Quill");
});

test("smoke/oauth consent: the page fits a phone in every state", async ({ page, platform }) => {
  await platform.setup();
  const request = await start(platform.origin, "read issues workers teams.manage staffing");
  await signIn(page, platform);
  const problems = [];
  for (const width of [320, 360, 390, 430]) {
    await page.setViewportSize({ width, height: 800 });
    await page.goto(`${platform.origin}/oauth/consent?request=${request}`);
    const card = page.locator('[data-consent-state="review"]');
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
    await page.goto(
      `${platform.origin}/oauth/consent?error=redirect_mismatch&redirect_host=signin.quill-apps.example.net`,
    );
    await expect(page.locator("[data-consent-error]")).toBeVisible();
    for (const problem of await page.evaluate(misfits)) problems.push(`${width} error: ${problem}`);
  }
  expect(problems).toEqual([]);
});
