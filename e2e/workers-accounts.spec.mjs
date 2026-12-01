import { randomUUID } from "node:crypto";
import { admin, expect, test } from "./fixtures.mjs";

const button = (container, name) => container.getByRole("button", { name, exact: true });
const select = (container, name) => container.getByRole("combobox", { name, exact: true });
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

async function openAccountForm(
  page,
  label,
  { harness = "claude_code", kind = "subscription" } = {},
) {
  await button(main(page), "Add account").click();
  const dialog = page.getByRole("dialog", { name: "Add account", exact: true });
  await field(dialog, "Account label").fill(label);
  await select(dialog, "Harness").selectOption(harness);
  if (harness === "oh_my_pi") await field(dialog, "Provider").fill("anthropic");
  await select(dialog, "Account type").selectOption(kind);
  return dialog;
}

async function addSubscription(page, label, harness) {
  const form = await openAccountForm(page, label, { harness });
  await button(form, "Save account").click();
  await expect(form).toBeHidden();
  const consent = field(page, "I have read this notice and this is my own account.");
  await expect(consent).toBeVisible();
  return consent;
}

function accountRow(page, label) {
  return main(page)
    .getByRole("listitem")
    .filter({ has: page.getByText(label, { exact: true }) });
}

async function signInStubAccount(page, label, checkLifecycle) {
  await (await addSubscription(page, label)).check();
  await button(page, "Acknowledge notice").click();
  const signIn = button(accountRow(page, label), "Sign in");
  const open = async () => {
    const [socket] = await Promise.all([
      page.waitForEvent("websocket", (socket) =>
        new URL(socket.url()).pathname.startsWith("/terminal/v1/sign-in/"),
      ),
      signIn.click(),
    ]);
    return socket;
  };
  const dialog = page.getByRole("dialog", { name: "Sign in to a harness", exact: true });
  const terminal = dialog.getByRole("region", { name: "Sign-in terminal", exact: true });
  const output = terminal.locator(".xterm-rows");
  const socket = await open();
  await expect(terminal).toContainText("This terminal runs only claude auth login");
  await expect(output).toContainText("paste the code here");
  if (checkLifecycle) {
    const viewport = page.viewportSize();
    await Promise.all([
      socket.waitForEvent(
        "framesent",
        ({ payload }) => typeof payload === "string" && /^\{"cols":\d+,"rows":\d+\}$/.test(payload),
      ),
      page.setViewportSize({ width: 440, height: 850 }),
    ]);
    await Promise.all([socket.waitForEvent("close"), button(dialog, "Close").click()]);
    await expect(dialog).toBeHidden();
    if (viewport) await page.setViewportSize(viewport);
    const retry = await open();
    expect(retry.url()).not.toBe(socket.url());
    await expect(output).toContainText("paste the code here");
  }
  const input = terminal.locator(".xterm-helper-textarea");
  await input.focus();
  await page.keyboard.type("4321");
  await page.keyboard.press("Enter");
  await expect(output).toContainText("Signed in as member@example.test");
  await expect(terminal.getByRole("status")).toHaveText("Sign-in command exited with code 0.");
  await button(dialog, "Close").click();
}

async function startSharedStubWorker(platform, api, stub) {
  const { token } = await api("/v1/enrollment-tokens", { method: "POST", status: 201, data: {} });
  const worker = platform.worker("shared-stub-accounts");
  await worker.enroll(token);
  worker.run("--stub-harness", stub.program, "--stub-script", stub.script);
  await expect.poll(async () => (await api("/v1/workers")).items[0]?.status).toBe("online");
  const {
    items: [online],
  } = await api("/v1/workers");
  return online;
}

async function expectPrivateAccounts(
  page,
  origin,
  path,
  viewer,
  visibleLabels,
  hiddenLabels,
  canary,
) {
  const [response] = await Promise.all([
    responseFor(page, origin, "GET", "/v1/accounts"),
    page.goto(`${origin}${path}`),
  ]);
  expect(response.status()).toBe(200);
  expect(await response.request().headerValue("Gremlet-Organization")).toBe(viewer.id);
  const raw = await response.text();
  expect(raw.includes(canary), "The API key must not be returned by the account listing").toBe(
    false,
  );
  const { items } = JSON.parse(raw);
  expect(items.map(({ label }) => label).sort()).toEqual([...visibleLabels].sort());
  for (const account of items) {
    expect(account.member_id).toBe(viewer.member_id);
    expect(account).not.toHaveProperty("api_key");
  }
  for (const label of visibleLabels) {
    await expect(main(page).getByText(label, { exact: true })).toBeVisible();
  }
  for (const label of hiddenLabels) {
    await expect(main(page).getByText(label, { exact: true })).toHaveCount(0);
  }
  return items;
}

async function expectNoKeyOnPage(page, canary) {
  const disclosed = await page.evaluate(
    (value) =>
      [
        location.href,
        document.documentElement.outerHTML,
        ...Array.from(document.forms).flatMap((form) =>
          Array.from(form.elements, (element) => element.value ?? ""),
        ),
      ].some((surface) => surface.includes(value)),
    canary,
  );
  expect(disclosed, "The API key must not appear in the URL, DOM, or live form fields").toBe(false);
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

test("smoke/US-07.1 types in the stub sign-in terminal and shows only the viewer's accounts on a shared worker", async ({
  browser,
  page,
  platform,
  stub,
}) => {
  const api = await platform.setup();
  const {
    organizations: [owner],
  } = await api("/v1/session");
  const member = await platform.addMember(owner.id);
  const { id: workerId, hostname } = await startSharedStubWorker(platform, api, stub);
  const path = `/workers/${workerId}`;
  const ownerLabel = "Owner subscription fixture";
  const memberLabel = "Member subscription fixture";
  const keyLabel = "Owner API key fixture";
  const canary = `fake-e2e-api-key-${randomUUID()}`;

  const ownerSession = await signIn(page, platform.origin);
  expect(ownerSession).toMatchObject({ id: owner.id, member_id: owner.member_id, role: "owner" });
  const memberPage = await browser.newPage({ locale: "en-US", serviceWorkers: "block" });
  try {
    const memberSession = await signIn(memberPage, platform.origin, member);
    expect(memberSession).toMatchObject({
      id: owner.id,
      member_id: member.memberId,
      role: "member",
    });
    expect(ownerSession.member_id).not.toBe(memberSession.member_id);

    for (const [viewerPage, label] of [
      [page, ownerLabel],
      [memberPage, memberLabel],
    ]) {
      await viewerPage.goto(`${platform.origin}${path}`);
      await expect(
        main(viewerPage).getByRole("heading", { name: hostname, exact: true }),
      ).toBeVisible();
      await signInStubAccount(viewerPage, label, viewerPage === page);
      await expect
        .poll(async () => {
          const response = await viewerPage.request.get(`${platform.origin}/v1/accounts`, {
            headers: { "Gremlet-Organization": owner.id },
          });
          const { items } = await response.json();
          return items?.find((account) => account.label === label)?.presence;
        })
        .toEqual([expect.objectContaining({ worker_id: workerId, state: "signed_in" })]);
    }

    for (const [viewerPage, viewer, ownLabel, otherLabel] of [
      [page, ownerSession, ownerLabel, memberLabel],
      [memberPage, memberSession, memberLabel, ownerLabel],
    ]) {
      const [account] = await expectPrivateAccounts(
        viewerPage,
        platform.origin,
        path,
        viewer,
        [ownLabel],
        [otherLabel],
        canary,
      );
      expect(account.presence).toEqual([
        expect.objectContaining({ worker_id: workerId, state: "signed_in" }),
      ]);
      await expect(
        accountRow(viewerPage, ownLabel).getByText("Signed in here", { exact: true }),
      ).toBeVisible();
    }

    await page.goto(`${platform.origin}/settings`);
    const form = await openAccountForm(page, keyLabel, { kind: "api_key" });
    const keyField = field(form, "API key");
    await expect(keyField).toHaveAttribute("type", "password");
    await keyField.fill(canary);
    const [saved] = await Promise.all([
      responseFor(page, platform.origin, "POST", "/v1/accounts"),
      button(form, "Save account").click(),
    ]);
    expect(saved.status()).toBe(201);
    expect(saved.request().postDataJSON().api_key === canary).toBe(true);
    await expect(form).toBeHidden();
    await expect(main(page).getByText(keyLabel, { exact: true })).toBeVisible();
    await expectNoKeyOnPage(page, canary);
    await expectPrivateAccounts(
      page,
      platform.origin,
      "/settings",
      ownerSession,
      [ownerLabel, keyLabel],
      [memberLabel],
      canary,
    );
    await expectNoKeyOnPage(page, canary);
    const newKeyForm = await openAccountForm(page, "Another fixture key", { kind: "api_key" });
    await expect(field(newKeyForm, "API key")).toHaveValue("");
    await button(newKeyForm, "Cancel").click();
    await expectNoKeyOnPage(page, canary);
    await expectPrivateAccounts(
      memberPage,
      platform.origin,
      "/settings",
      memberSession,
      [memberLabel],
      [ownerLabel, keyLabel],
      canary,
    );
    await expectNoKeyOnPage(memberPage, canary);
    await expect(
      main(memberPage).getByText("Only owners and admins can change this setting."),
    ).toBeVisible();
    await expect(
      main(memberPage).getByRole("switch", { name: "Allow unofficial client logins" }),
    ).toHaveCount(0);
  } finally {
    await memberPage.close();
  }
});

test("smoke/US-07.4 requires typed risk acknowledgement and blocks unofficial subscription sign-in when forbidden", async ({
  page,
  platform,
  stub,
}) => {
  const api = await platform.setup();
  const { id: workerId } = await startSharedStubWorker(platform, api, stub);
  await signIn(page, platform.origin);
  const settingsPath = `${platform.origin}/settings`;
  const workerPath = `${platform.origin}/workers/${workerId}`;
  const label = "Unofficial subscription fixture";
  await page.goto(settingsPath);
  const policy = main(page).getByRole("switch", {
    name: "Allow unofficial client logins",
    exact: true,
  });
  await expect(policy).toHaveAttribute("aria-checked", "true");

  const consent = await addSubscription(page, label, "oh_my_pi");
  const notice = page.getByRole("dialog", { name: "Provider risk warning", exact: true });
  await expect(notice).toContainText("Anthropic may restrict or ban the account");
  const acknowledge = button(notice, "Acknowledge notice");
  await expect(acknowledge).toBeDisabled();
  await consent.check();
  const confirmation = notice.getByLabel(/^Provider confirmation/);
  await confirmation.fill("openai");
  await expect(acknowledge).toBeDisabled();
  await confirmation.fill("anthropic");
  await expect(acknowledge).toBeEnabled();
  const [acknowledged] = await Promise.all([
    responseFor(page, platform.origin, "POST", "/v1/accounts/acknowledge"),
    acknowledge.click(),
  ]);
  expect(acknowledged.status()).toBe(200);
  expect(acknowledged.request().postDataJSON()).toMatchObject({ confirmation: "anthropic" });
  await expect(notice).toBeHidden();

  await page.goto(workerPath);
  await expect(button(accountRow(page, label), "Sign in")).toBeVisible();
  await page.goto(settingsPath);
  await policy.click();
  await expect(policy).toHaveAttribute("aria-checked", "false");
  await expect(accountRow(page, label)).toContainText("Blocked by organization policy");
  expect((await api("/v1/organization")).unofficial_client_logins).toBe("forbidden");
  await page.goto(workerPath);
  const row = accountRow(page, label);
  await expect(row).toContainText("Blocked by organization policy");
  await expect(button(row, "Sign in")).toHaveCount(0);

  await button(main(page), "Add account").click();
  const form = page.getByRole("dialog", { name: "Add account", exact: true });
  await select(form, "Harness").selectOption("oh_my_pi");
  const accountType = select(form, "Account type");
  await expect(accountType).toHaveValue("api_key");
  await expect(accountType.locator('option[value="subscription"]')).toHaveJSProperty(
    "disabled",
    true,
  );
  await expect(form).toContainText(
    "This organization forbids subscription logins through unofficial clients.",
  );
});
