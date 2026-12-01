import { randomUUID } from "node:crypto";
import { admin, expect, test } from "./fixtures.mjs";

const name = "E2E_SCOPED_VALUE";
const canary = () => `fake-e2e-canary-${randomUUID()}`;
const button = (container, name) => container.getByRole("button", { name, exact: true });
const panel = (page, name) => page.getByRole("region", { name, exact: true });
const valueField = (dialog) => dialog.getByLabel("Secret value", { exact: true });

async function signIn(page, origin) {
  await page.goto(`${origin}/sign-in`);
  await page.getByLabel("Email").fill(admin.email);
  await page.getByLabel("Password").fill(admin.password);
  await button(page, "Sign in").click();
  await expect(page).toHaveURL(`${origin}/issues`);
}

async function expectNoValue(page, values) {
  const disclosed = await page.evaluate((canaries) => {
    const surfaces = [
      location.href,
      document.documentElement.outerHTML,
      ...Array.from(document.querySelectorAll("input, textarea"), (field) => field.value),
    ];
    return canaries.some((canary) => surfaces.some((surface) => surface.includes(canary)));
  }, values);
  expect(disclosed, "No secret value appears in the URL, DOM, or live form fields").toBe(false);
}

function secretBrowser(page, origin, organizationId, values) {
  // The reply is taken in a route handler, which fetches it and fulfils the page from the same
  // bytes, so the test never reads a body the browser has already discarded.
  async function responseFor(method, path, query = {}) {
    let capture;
    let taken = false;
    const captured = new Promise((resolve) => {
      capture = resolve;
    });
    const wanted = (request) => {
      const url = new URL(request.url());
      return (
        request.method() === method &&
        url.origin === origin &&
        url.pathname === path &&
        url.searchParams.toString() === new URLSearchParams(query).toString()
      );
    };
    const handler = async (route) => {
      const request = route.request();
      if (taken || !wanted(request)) return route.fallback();
      taken = true;
      const response = await route.fetch();
      const text = await response.text();
      capture({
        status: response.status(),
        organization: await request.headerValue("Gremlet-Organization"),
        postData: request.postData(),
        text,
      });
      return route.fulfill({ response, body: text });
    };
    await page.route("**/v1/secrets**", handler);
    return captured;
  }

  function readReply(reply) {
    expect(reply.status).toBe(200);
    expect(reply.organization).toBe(organizationId);
    for (const value of values) expect(reply.text).not.toContain(value);
    return JSON.parse(reply.text);
  }

  function expectMetadata(secret, scope, ids) {
    expect(secret).toMatchObject({
      id: expect.any(String),
      name,
      scope,
      project_id: null,
      member_id: null,
      issue_id: null,
      ...ids,
    });
    expect(secret).not.toHaveProperty("value");
  }

  return {
    async list(scope, ids, present = true) {
      const { items } = readReply(await responseFor("GET", "/v1/secrets", ids));
      if (present) {
        expect(items).toHaveLength(1);
        expectMetadata(items[0], scope, ids);
      } else {
        expect(items).toEqual([]);
      }
    },
    async submit(dialog, scope, ids, value) {
      const deleting = value === undefined;
      const [reply] = await Promise.all([
        responseFor("POST", deleting ? "/v1/secrets/delete" : "/v1/secrets"),
        button(dialog, deleting ? "Delete secret" : "Save secret").click(),
      ]);
      expect(JSON.parse(reply.postData)).toEqual({
        ...ids,
        name,
        ...(deleting ? {} : { value }),
      });
      const secret = readReply(reply);
      expectMetadata(secret, scope, ids);
      await expect(dialog).toBeHidden();
      await expectNoValue(page, values);
      return secret.id;
    },
  };
}

async function openAdd(page, section, value) {
  await button(section, "Add secret").click();
  const dialog = page.getByRole("dialog", { name: "Add secret", exact: true });
  await dialog.getByLabel("Environment variable name", { exact: true }).fill(name);
  await expect(valueField(dialog)).toHaveAttribute("type", "password");
  await valueField(dialog).fill(value);
  return dialog;
}

async function openReplace(page, section, values) {
  await button(section, `Replace ${name}`).click();
  const dialog = page.getByRole("dialog", { name: "Replace secret", exact: true });
  await expect(valueField(dialog)).toHaveValue("");
  await expectNoValue(page, values);
  return dialog;
}

test("smoke/US-08.5 saves write-only settings secrets in organization, member, and project scopes", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const { origin } = platform;
  const {
    organizations: [{ id: organizationId, member_id: memberId }],
  } = await api("/v1/session");
  const project = await api("/v1/projects", {
    method: "POST",
    status: 201,
    data: { name: "Atlas", key: "ATL" },
  });
  const values = [canary(), canary(), canary()];
  const secrets = secretBrowser(page, origin, organizationId, values);
  const organization = panel(page, "Organization secrets");
  const member = panel(page, "My secrets");
  const projectPanel = panel(page, "Project secrets");
  const projectUrl = `${origin}/projects/${project.id}?tab=settings`;
  const projectScope = { project_id: project.id };
  const memberScope = { member_id: memberId };

  await signIn(page, origin);
  await page.goto(`${origin}/settings`);
  await secrets.submit(await openAdd(page, organization, values[0]), "organization", {}, values[0]);
  await secrets.submit(await openAdd(page, member, values[1]), "member", memberScope, values[1]);
  await expect(organization.getByText(name, { exact: true })).toBeVisible();
  await expect(member.getByText(name, { exact: true })).toBeVisible();

  await Promise.all([
    secrets.list("organization", {}),
    secrets.list("member", memberScope),
    page.reload(),
  ]);
  for (const section of [organization, member]) {
    await expect(section.getByText(name, { exact: true })).toBeVisible();
    await button(await openReplace(page, section, values), "Cancel").click();
  }

  await page.goto(projectUrl);
  await secrets.submit(
    await openAdd(page, projectPanel, values[2]),
    "project",
    projectScope,
    values[2],
  );
  await expect(projectPanel.getByText(name, { exact: true })).toBeVisible();
  await Promise.all([secrets.list("project", projectScope), page.reload()]);
  await expect(projectPanel.getByText(name, { exact: true })).toBeVisible();
  await button(await openReplace(page, projectPanel, values), "Cancel").click();

  await page.route("**/v1/session", async (route) => {
    const response = await route.fetch();
    const session = await response.json();
    await route.fulfill({
      response,
      json: {
        ...session,
        organizations: session.organizations.map((organization) => ({
          ...organization,
          role: "member",
        })),
      },
    });
  });

  await page.goto(`${origin}/settings`);
  await expect(organization.getByText(name, { exact: true })).toBeVisible();
  await expect(button(member, "Add secret")).toBeVisible();
  await expect(button(member, `Replace ${name}`)).toBeVisible();
  await expect(button(organization, "Add secret")).toHaveCount(0);
  await expect(button(organization, `Replace ${name}`)).toHaveCount(0);
  await expect(button(organization, `Delete ${name}`)).toHaveCount(0);
  await expectNoValue(page, values);

  await page.goto(projectUrl);
  await expect(projectPanel.getByText(name, { exact: true })).toBeVisible();
  await expect(button(projectPanel, "Add secret")).toHaveCount(0);
  await expect(button(projectPanel, `Replace ${name}`)).toHaveCount(0);
  await expect(button(projectPanel, `Delete ${name}`)).toHaveCount(0);
  await expectNoValue(page, values);
});

test("smoke/US-17.2 adds, replaces, and deletes a write-only secret on a selected issue", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const { origin } = platform;
  const {
    organizations: [{ id: organizationId }],
  } = await api("/v1/session");
  const issue = await api("/v1/issues", {
    method: "POST",
    status: 201,
    data: { title: "Issue secret smoke fixture" },
  });
  const values = [canary(), canary()];
  const secrets = secretBrowser(page, origin, organizationId, values);
  const ids = { issue_id: issue.id };
  const section = panel(page, "Issue secrets");
  const disclosure = button(page, "Issue secrets").or(
    page.locator("summary").filter({ hasText: /^Issue secrets$/ }),
  );

  await signIn(page, origin);
  await page.getByRole("link", { name: issue.title, exact: true }).click();
  await expect(page).toHaveURL(`${origin}/issues?issue=${issue.key}`);
  await expect(disclosure).toBeVisible();
  await expect(section).toBeHidden();
  await disclosure.click();
  await expect(section.getByRole("heading", { name: "Issue secrets", exact: true })).toBeVisible();
  const id = await secrets.submit(await openAdd(page, section, values[0]), "issue", ids, values[0]);

  const replace = await openReplace(page, section, values);
  await valueField(replace).fill(values[1]);
  expect(await secrets.submit(replace, "issue", ids, values[1])).toBe(id);

  await page.reload();
  await expect(disclosure).toBeVisible();
  await expect(section).toBeHidden();
  await Promise.all([secrets.list("issue", ids), disclosure.click()]);
  await expect(section.getByText(name, { exact: true })).toBeVisible();
  await button(await openReplace(page, section, values), "Cancel").click();

  await button(section, `Delete ${name}`).click();
  const remove = page.getByRole("dialog", { name: "Delete secret", exact: true });
  expect(await secrets.submit(remove, "issue", ids)).toBe(id);
  await expect(section.getByText(name, { exact: true })).toHaveCount(0);
  await page.reload();
  await Promise.all([secrets.list("issue", ids, false), disclosure.click()]);
  await expect(section).toBeVisible();
  await expect(section.getByText(name, { exact: true })).toHaveCount(0);
  await expectNoValue(page, values);
});
