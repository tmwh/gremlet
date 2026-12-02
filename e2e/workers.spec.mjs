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
  await dialog.getByRole("radio", { name: /A shared Linux server/ }).check();
  await expect(dialog.locator("[data-shared-note]")).toContainText("That needs Linux with Docker.");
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
  // Nothing signs but the running worker, so with none running the doctor
  // reports the platform's verdict from that worker and skips it here.
  const report = await worker.cli("doctor");
  expect(report).toMatch(
    /^skip\s+authentication\s+not checked: no worker is running; only the running worker signs with its key/m,
  );
  expect(report).not.toMatch(/^(fail|warn)\s+/m);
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
  await expect(row.getByText(/^Shared worker · /)).toBeVisible();
  await row.getByRole("link").click();
  await expect(page).toHaveURL(`${platform.origin}/workers/${registered.id}`);
  await expect(
    main(page).getByRole("heading", { name: registered.hostname, exact: true }),
  ).toBeVisible();
});

test("smoke/TMW-102 smoke/TMW-163 pairs this computer from the browser's Add worker dialog and from the link the CLI prints, as named personal workers", async ({
  page,
  platform,
}) => {
  test.setTimeout(120_000);
  const api = await platform.setup();
  await signIn(page, platform.origin);
  await page.goto(`${platform.origin}/workers`);
  await button(main(page), "Add worker").click();
  const dialog = page.getByRole("dialog", { name: "Add worker", exact: true });
  await expect(dialog.getByRole("radio", { name: /This computer/ })).toBeChecked();
  await expect(dialog.getByText(/^gremlet worker pair --server /)).toHaveText(
    `gremlet worker pair --server '${platform.origin}'`,
  );

  const first = platform.worker("browser-pair").pair();
  await expect.poll(() => first.stdout.includes("Pairing code:")).toBe(true);
  const code = first.stdout.match(/Pairing code: (\S+)/)[1];
  const fingerprint = first.stdout.match(/key fingerprint shown there is (\S+)\./)[1];
  await field(dialog, "Pairing code").fill(code);
  await button(dialog, "Look up the computer").click();
  await expect(dialog.getByText("Is this your computer?", { exact: true })).toBeVisible();
  await expect(dialog.locator("[data-key-fingerprint]")).toHaveText(fingerprint);
  // WRK-3: the approval names the operating system the computer reported, not just its host name.
  await expect(dialog.getByText(/\((macos|linux|windows) · (aarch64|x86_64)\)/)).toBeVisible();
  expect((await api("/v1/workers")).items).toHaveLength(0);
  const hostname = await dialog.locator("[data-hostname]").textContent();
  await expect(field(dialog, "Worker name")).toHaveValue(hostname);
  await expect(button(dialog, "Confirm pairing")).toBeDisabled();
  await field(dialog, "Worker name").fill("Browser pair box");
  await dialog.getByRole("checkbox", { name: "I am setting this computer up right now." }).check();
  await button(dialog, "Confirm pairing").click();
  await expect(dialog.getByText("Paired as your personal worker", { exact: true })).toBeVisible();
  await expect(dialog.locator("[data-worker-name]")).toHaveText("Browser pair box");
  await expect(dialog.locator("[data-hostname]")).toHaveText(hostname);
  await expect(dialog.locator("[data-key-fingerprint]")).toHaveText(fingerprint);
  await expect.poll(() => first.status).toBe(0);
  await button(dialog, "Done").click();

  const second = platform.worker("link-pair").pair();
  await expect.poll(() => second.stdout.includes("Confirm it at")).toBe(true);
  const link = second.stdout.match(/Confirm it at (\S+) within/)[1];
  expect(link.startsWith(`${platform.origin}/workers/pair?code=`)).toBe(true);
  await page.goto(link);
  await expect(main(page).getByRole("heading", { name: "Pair a computer" })).toBeVisible();
  await expect(main(page).locator("[data-preview]")).toContainText(
    `The code ${second.stdout.match(/Pairing code: (\S+)/)[1]} belongs to`,
  );
  await expect(main(page).locator("[data-preview]")).toContainText(
    /(macos|linux|windows) · (aarch64|x86_64)/,
  );
  await expect(main(page).locator("[data-key-fingerprint]")).toHaveText(
    second.stdout.match(/key fingerprint shown there is (\S+)\./)[1],
  );
  await expect(button(main(page), "Confirm pairing")).toBeDisabled();
  await main(page)
    .getByRole("checkbox", { name: "I am setting this computer up right now." })
    .check();
  await button(main(page), "Confirm pairing").click();
  await expect(main(page).getByText("Paired as your personal worker")).toBeVisible();
  await expect.poll(() => second.status).toBe(0);

  const { items } = await api("/v1/workers");
  expect(items).toHaveLength(2);
  for (const worker of items) expect(worker.owner_member_id).toBeTruthy();
  const named = items.find((worker) => worker.name === "Browser pair box");
  expect(named.hostname).toBe(hostname);
  const unnamed = items.find((worker) => worker.id !== named.id);
  expect(unnamed.name).toBe(unnamed.hostname);
  await page.goto(`${platform.origin}/workers`);
  const table = main(page).getByRole("table", { name: "Workers", exact: true });
  await expect(table.getByText("Your personal worker", { exact: true })).toHaveCount(2);
  await expect(table.getByRole("row", { name: /Browser pair box/ })).toContainText(
    `${hostname} · `,
  );
});
