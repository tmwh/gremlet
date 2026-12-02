import { randomUUID } from "node:crypto";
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

function harnessRow(page, name) {
  return main(page).getByRole("list", { name: "Harnesses" }).getByRole("listitem", { name });
}

async function signInThroughTerminal(page, dialog) {
  const terminal = dialog.getByRole("region", { name: "Sign-in terminal", exact: true });
  const output = terminal.locator(".xterm-rows");
  await expect(terminal).toContainText("This terminal runs only claude auth login");
  await expect(output).toContainText("paste the code here");
  await terminal.locator(".xterm-helper-textarea").focus();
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

test("smoke/US-07.1 signs a shared worker in to a harness through the notice and the stub terminal, and stops using it", async ({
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
  const logins = async () => (await api(`/v1/workers/logins?worker_id=${workerId}`)).items;
  await expect
    .poll(async () => (await logins()).find((login) => login.harness === "claude_code"))
    .toMatchObject({ acknowledged: false, provider: "anthropic" });

  await signIn(page, platform.origin);
  await page.goto(`${platform.origin}${path}`);
  await expect(main(page).getByRole("heading", { name: hostname, exact: true })).toBeVisible();
  const claude = harnessRow(page, "Claude Code");
  await expect(claude).toContainText("Not signed in · nothing can run");

  await button(claude, "Sign in").click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText(
    "the teams of every member whose runs it takes will use this login",
  );
  const terms = field(dialog, "I have read the provider's terms.");
  await expect(button(dialog, "Continue to sign-in")).toBeDisabled();
  await terms.check();
  const [socket] = await Promise.all([
    page.waitForEvent("websocket", (socket) =>
      new URL(socket.url()).pathname.startsWith("/terminal/v1/sign-in/"),
    ),
    button(dialog, "Continue to sign-in").click(),
  ]);
  expect(socket.url()).toContain("/terminal/v1/sign-in/");
  await signInThroughTerminal(page, page.getByRole("dialog", { name: "Sign in to Claude Code" }));
  await expect(claude).toContainText("Signed in · anthropic", { timeout: 15_000 });
  await expect(claude.locator("[data-login-detail]")).toHaveText("No limit seen yet.");
  await expect(claude.locator("[data-own-risk]")).toHaveCount(0);
  const claudeLogin = async () => (await logins()).find((login) => login.harness === "claude_code");
  expect(await claudeLogin()).toMatchObject({
    state: "signed_in",
    acknowledged: true,
    blocked: null,
  });

  const memberPage = await browser.newPage({ locale: "en-US", serviceWorkers: "block" });
  try {
    await signIn(memberPage, platform.origin, member);
    await memberPage.goto(`${platform.origin}${path}`);
    const seen = harnessRow(memberPage, "Claude Code");
    await expect(seen).toContainText("Signed in · anthropic");
    await expect(seen.getByRole("button")).toHaveCount(0);
    await expect(main(memberPage)).toContainText("Owners and admins manage this worker's logins.");
    await expect(button(main(memberPage), "Remove worker")).toHaveCount(0);
  } finally {
    await memberPage.close();
  }

  await button(claude, "Stop using").click();
  const stop = page.getByRole("dialog", { name: "Stop using this login" });
  await expect(stop).toContainText("It stays signed in on that computer outside Gremlet.");
  await button(stop, "Stop using").click();
  await expect(stop).toBeHidden();
  await expect(main(page).getByRole("status")).toContainText("usable outside Gremlet");
  await expect(claude).toContainText("Signed in on this computer · not used by Gremlet yet");
  expect(await claudeLogin()).toMatchObject({ state: "signed_in", acknowledged: false });

  await button(claude, "Use this login").click();
  const use = page.getByRole("dialog", { name: "Provider terms" });
  await field(use, "I have read the provider's terms.").check();
  await button(use, "Use this login").click();
  await expect(use).toBeHidden();
  await expect(claude).toContainText("Signed in · anthropic");
  expect(await claudeLogin()).toMatchObject({ state: "signed_in", acknowledged: true });
});

test("smoke/US-07.4 sets the organization's keys in settings and forbids unofficial clients", async ({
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
  const { id: workerId } = await startSharedStubWorker(platform, api, stub);
  const canary = `fake-e2e-api-key-${randomUUID()}`;

  await signIn(page, platform.origin);
  await page.goto(`${platform.origin}/settings/api-keys`);
  const keys = main(page).getByRole("list", { name: "API keys by harness" });
  const codex = keys.getByRole("listitem", { name: "Codex CLI" });
  await expect(codex).toContainText("No key");
  await button(codex, "Add key").click();
  const form = page.getByRole("dialog", { name: "Add a Codex CLI key" });
  await expect(form).toContainText("openai");
  const keyField = field(form, "API key");
  await expect(keyField).toHaveAttribute("type", "password");
  await keyField.fill(canary);
  const [saved] = await Promise.all([
    responseFor(page, platform.origin, "POST", "/v1/organization/keys"),
    button(form, "Save key").click(),
  ]);
  expect(saved.status()).toBe(200);
  await expect(form).toBeHidden();
  await expect(codex).toContainText("openai key · set by you on");
  await expect(codex.locator("[data-key-workers]")).toHaveText(
    /^\S+ runs Codex CLI on this key\.$/,
  );
  await expectNoKeyOnPage(page, canary);
  const [listing] = await Promise.all([
    page.waitForResponse(
      (response) =>
        response.url() === `${platform.origin}/v1/organization/keys` &&
        response.request().method() === "GET",
    ),
    page.reload(),
  ]);
  expect(await listing.text()).not.toContain(canary);
  await expect(codex).toContainText("openai key");

  await page.goto(`${platform.origin}/workers/${workerId}`);
  await expect(harnessRow(page, "Codex CLI")).toContainText(
    "Not signed in · runs use the organization's openai API key",
  );
  const pi = harnessRow(page, "oh-my-pi");
  await expect(button(pi, "Sign in")).toBeVisible();

  await page.goto(`${platform.origin}/settings/security`);
  const policy = page.getByRole("switch", { name: "Allow unofficial client logins" });
  await expect(policy).toHaveAttribute("aria-checked", "true");
  await policy.click();
  await expect(policy).toHaveAttribute("aria-checked", "false");
  await page.goto(`${platform.origin}/workers/${workerId}`);
  await expect(pi).toBeVisible();
  await expect(button(pi, "Sign in")).toHaveCount(0);

  const memberPage = await browser.newPage({ locale: "en-US", serviceWorkers: "block" });
  try {
    await signIn(memberPage, platform.origin, member);
    await memberPage.goto(`${platform.origin}/settings/api-keys`);
    const refused = main(memberPage).getByRole("region", { name: "API keys" });
    await expect(refused).toContainText("Only owners and admins see the organization's keys.");
    await expect(refused.getByRole("list", { name: "API keys by harness" })).toHaveCount(0);
    await expect(refused.getByRole("button")).toHaveCount(0);
    await expect(main(memberPage)).not.toContainText("openai key");
  } finally {
    await memberPage.close();
  }

  await page.goto(`${platform.origin}/settings/api-keys`);
  await button(codex, "Remove key").click();
  const remove = page.getByRole("dialog", { name: "Remove key" });
  await expect(remove.locator("[data-key-workers]")).toContainText(
    "runs Codex CLI on this key. Runs that need it wait until a key is set or the worker is signed in.",
  );
  await button(remove, "Remove key").click();
  await expect(remove).toBeHidden();
  await expect(codex).toContainText("No key");
});
