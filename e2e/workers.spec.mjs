import { admin, expect, test } from "./fixtures.mjs";

const button = (container, name) => container.getByRole("button", { name, exact: true });
const field = (container, name) => container.getByLabel(name, { exact: true });
const main = (page) => page.getByRole("main");

function responseFor(page, origin, method, path) {
  return page.waitForResponse(
    (response) => response.url() === `${origin}${path}` && response.request().method() === method,
  );
}

async function signIn(page, origin, person = admin) {
  await page.goto(`${origin}/sign-in`);
  await field(page, "Email").fill(person.email);
  await field(page, "Password").fill(person.password);
  const [response] = await Promise.all([
    responseFor(page, origin, "POST", "/v1/sessions"),
    button(page, "Sign in").click(),
  ]);
  expect(response.status()).toBe(201);
  const session = await response.json();
  expect(session).toMatchObject({ session: { kind: "web" }, user: { email: person.email } });
  expect(session.organizations).toHaveLength(1);
  await expect(page).toHaveURL(`${origin}/issues`);
  return session.organizations[0];
}

test("smoke/US-06.1 enrolls a CLI worker from the browser's token and selected pool", async ({
  page,
  platform,
  stub,
}) => {
  const api = await platform.setup();
  await page.addInitScript(() => {
    let copied = "";
    Object.defineProperty(navigator, "clipboard", {
      value: {
        writeText: async (value) => {
          copied = value;
        },
        readText: async () => copied,
      },
    });
  });
  await signIn(page, platform.origin);
  await page
    .getByRole("navigation", { name: "Workspace navigation" })
    .getByRole("link", { name: "Workers", exact: true })
    .click();
  await button(main(page), "Add worker").click();
  const dialog = page.getByRole("dialog", { name: "Add worker", exact: true });
  const pool = "browser-enrollment-pool";
  await field(dialog, "Worker pool (optional)").fill(pool);
  await button(dialog, "Create enrollment token").click();
  await expect(dialog.getByText(/gremlet worker enroll .*--token-file/)).toBeVisible();
  await button(dialog, "Copy token").click();
  await expect(dialog.getByText("Token copied.", { exact: true })).toBeVisible();
  const token = await page.evaluate(() => navigator.clipboard.readText());
  expect(token.startsWith("gwe_"), "Copy token must return the enrollment token").toBe(true);

  const worker = platform.worker("browser-enrollment");
  await worker.enroll(token);
  expect(await worker.cli("doctor")).toMatch(/^ok\s+authentication\s+/m);
  const { items } = await api("/v1/workers");
  expect(items).toHaveLength(1);
  const [registered] = items;
  expect(registered).toMatchObject({ pool, owner_member_id: null });
  worker.run("--stub-harness", stub.program, "--stub-script", stub.script);
  await expect(dialog.getByRole("heading", { name: "Worker added", exact: true })).toBeVisible();
  await expect(dialog.getByText(registered.hostname, { exact: true })).toBeVisible();
  await expect(button(dialog, "Copy token")).toHaveCount(0);
  await button(dialog, "Done").click();
  await expect.poll(async () => (await api("/v1/workers")).items[0]?.status).toBe("online");
  await page.reload();
  const table = main(page).getByRole("table", { name: "Workers", exact: true });
  const row = table
    .getByRole("row")
    .filter({ has: page.getByRole("cell", { name: pool, exact: true }) });
  await expect(row.getByText("Online", { exact: true })).toBeVisible();
  await expect(row.getByText("Organization worker", { exact: true })).toBeVisible();
  await row.getByRole("link").click();
  await expect(page).toHaveURL(`${platform.origin}/workers/${registered.id}`);
  await expect(
    main(page).getByRole("heading", { name: registered.hostname, exact: true }),
  ).toBeVisible();
});
