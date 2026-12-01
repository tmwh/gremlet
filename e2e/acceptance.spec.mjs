import assert from "node:assert/strict";
import { writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { admin, expect, test } from "./fixtures.mjs";
import { registry } from "./registry.mjs";

async function fillSetup(page, code) {
  await page.getByLabel("Setup code").fill(code);
  await page.getByLabel("Full name").fill(admin.name);
  await page.getByLabel("Email").fill(admin.email);
  await page.getByLabel("Password", { exact: true }).fill(admin.password);
  await page.getByLabel("Organization name").fill(admin.organization.name);
  await page.getByLabel("Organization slug").fill(admin.organization.slug);
  await page.getByLabel("Issue key prefix").fill(admin.organization.issue_prefix);
}

const implemented = new Set();
function acceptance(id, title, run) {
  assert(!implemented.has(id), `Duplicate test for ${id}`);
  implemented.add(id);
  test(`${id} ${title}`, run);
}

test("smoke/config rejects missing and malformed settings at startup", async ({
  configServer,
  scratch,
}) => {
  async function rejects(vars, diagnostic, ...args) {
    const result = await configServer(vars, ...args);
    expect(result.code).toBe(2);
    expect(result.stderr).toMatch(diagnostic);
  }
  await rejects({}, /missing field .*database_url/i);
  const diagnostic = /database_url must be a postgres:\/\/ or postgresql:\/\/ URL/;
  await rejects({ GREMLET_DATABASE_URL: "sqlite://invalid" }, diagnostic);
  const file = resolve(scratch, "invalid.toml");
  await writeFile(file, 'database_url = "sqlite://invalid"\n');
  await rejects({}, diagnostic, "--config", file);
});

acceptance(
  "US-01.5",
  "serves the compiled web app from the server origin",
  async ({ page, platform }) => {
    const response = await page.goto(platform.origin);
    expect(response?.status()).toBe(200);
    await expect(page.getByRole("heading", { name: "Set up Gremlet" })).toBeVisible();
    expect(new URL(page.url()).origin).toBe(platform.origin);
  },
);

acceptance(
  "US-02.2",
  "rejects a wrong or used setup code and redirects to sign-in",
  async ({ page, browser, platform }) => {
    const setup = `${platform.origin}/setup`;
    await page.goto(setup);
    await fillSetup(page, "WRONG-SETUP-CODE");
    await page.getByRole("button", { name: "Create workspace" }).click();
    await expect(page.getByRole("alert")).toContainText("check the current setup code");
    expect(await platform.call("/v1/setup")).toEqual({ required: true });

    await page.getByLabel("Setup code").fill(platform.setupCode);
    await page.getByRole("button", { name: "Create workspace" }).click();
    await expect(page).toHaveURL(`${platform.origin}/issues`);
    expect(await platform.call("/v1/setup")).toEqual({ required: false });
    await platform.call("/v1/setup", {
      method: "POST",
      status: 409,
      data: { ...admin, client: "cli", setup_code: platform.setupCode },
    });

    const outsider = await browser.newPage();
    try {
      await outsider.goto(setup);
      await expect(outsider).toHaveURL(`${platform.origin}/sign-in`);
      await expect(outsider.getByRole("heading", { name: "Sign in" })).toBeVisible();
    } finally {
      await outsider.close();
    }
  },
);

acceptance(
  "US-06.1",
  "enrolls from a token file into its pool and passes doctor",
  async ({ platform }) => {
    const api = await platform.setup();
    const { token } = await api("/v1/enrollment-tokens", {
      method: "POST",
      status: 201,
      data: { pool: "acceptance-pool" },
    });
    const worker = platform.worker("enrolled");
    await worker.enroll(token);
    expect(await worker.cli("doctor")).toMatch(/^ok\s+authentication\s+/m);
    const { items } = await api("/v1/workers");
    expect(items).toHaveLength(1);
    expect(items[0]).toMatchObject({ pool: "acceptance-pool", owner_member_id: null });
    expect(await worker.cli("status")).toContain(items[0].id);
  },
);

acceptance(
  "US-14.4",
  "returns the first comment marked as a duplicate for a repeated client key",
  async ({ platform }) => {
    const api = await platform.setup();
    const issue = await api("/v1/issues", {
      method: "POST",
      status: 201,
      data: { title: "Comment twice" },
    });
    const send = () =>
      api(`/v1/issues/${issue.id}/comments`, {
        method: "POST",
        status: 201,
        data: { body: "Please cover the retry limit.", client_key: "client-key-0001" },
      });
    const first = await send();
    const second = await send();
    expect(first.duplicate).toBe(false);
    expect(second.duplicate).toBe(true);
    expect(second.comment.id).toBe(first.comment.id);
    const { items } = await api(`/v1/issues/${issue.id}/comments`);
    expect(items.map(({ body }) => body)).toEqual(["Please cover the retry limit."]);
  },
);

test("smoke/attachment stores a multi-megabyte file on a comment and serves it back", async ({
  platform,
}) => {
  const api = await platform.setup();
  const issue = await api("/v1/issues", { method: "POST", status: 201, data: { title: "Attach" } });
  const { comment } = await api(`/v1/issues/${issue.id}/comments`, {
    method: "POST",
    status: 201,
    data: { body: "See the file." },
  });
  const content = Buffer.alloc(3 * 1024 * 1024, 7);
  const attachment = await api(`/v1/issues/${issue.id}/attachments`, {
    method: "POST",
    status: 201,
    data: {
      comment_id: comment.id,
      filename: "big.bin",
      media_type: "application/octet-stream",
      content_base64: content.toString("base64"),
    },
  });
  expect(attachment).toMatchObject({ comment_id: comment.id, size: content.length });
  const read = await api(`/v1/attachments/${attachment.id}`);
  expect(Buffer.from(read.content_base64, "base64").equals(content)).toBe(true);
});

test("smoke/sign-in signs in and shows a seeded issue", async ({ page, platform }) => {
  const api = await platform.setup();
  const issue = await api("/v1/issues", {
    method: "POST",
    status: 201,
    data: { title: "Acceptance fixture issue" },
  });
  await page.goto(`${platform.origin}/sign-in`);
  await page.getByLabel("Email").fill(admin.email);
  await page.getByLabel("Password").fill("wrong-password");
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("alert")).toHaveText("The email or password is incorrect.");
  await page.getByLabel("Password").fill(admin.password);
  await page.getByRole("button", { name: "Sign in" }).click();
  const table = page.getByRole("table", { name: "Organization issues" });
  await expect(table.getByRole("cell", { name: issue.key })).toBeVisible();
  await expect(table.getByRole("cell", { name: "Acceptance fixture issue" })).toBeVisible();
});

test("smoke/worker pairs, reconnects after restart and accepts control commands", async ({
  platform,
}) => {
  const api = await platform.setup();
  const worker = platform.worker("paired");
  const pairing = worker.pair();
  await expect
    .poll(() => pairing.stdout.includes("Pairing code:"), {
      message: "Worker did not offer a code",
    })
    .toBe(true);
  const code = pairing.stdout.match(/Pairing code: (\S+)/)[1];
  const { id, owner_member_id } = await api("/v1/worker-pairings/confirm", {
    method: "POST",
    status: 201,
    data: { code },
  });
  expect(owner_member_id).toBeTruthy();
  await expect.poll(() => pairing.status).toBe(0);
  let daemon = worker.run();
  const connection = async () => (await worker.cli("status")).match(/connected \(([^)]+)\)/)?.[1];
  const status = async () => (await api("/v1/workers")).items.find((worker) => worker.id === id);
  await expect.poll(async () => (await status())?.status).toBe("online");
  await expect.poll(connection).toBeTruthy();
  const beforeRestart = await connection();
  await platform.restart();
  await expect
    .poll(async () => {
      const after = await connection();
      return Boolean(after && after !== beforeRestart);
    })
    .toBe(true);
  await expect.poll(async () => (await status())?.status).toBe("online");

  expect(await worker.cli("pause")).toMatch(/Availability:\s+paused/);
  await expect.poll(async () => (await status())?.availability).toBe("paused");
  expect(await worker.cli("resume")).toMatch(/Availability:\s+accepting/);
  await expect.poll(async () => (await status())?.availability).toBe("accepting");
  await worker.cli("drain");
  await expect.poll(() => daemon.status).toBe(0);
  await expect.poll(async () => (await status())?.status).toBe("offline");
  daemon = worker.run();
  await expect.poll(connection).toBeTruthy();
  await worker.cli("stop");
  await expect.poll(() => daemon.status).toBe(0);
});

assert.deepEqual(
  [...implemented].sort(),
  registry
    .filter(({ tag, waitsFor }) => tag === "stub" && !waitsFor.length)
    .map(({ id }) => id)
    .sort(),
  "Every unblocked stub acceptance ID must have exactly one test",
);
