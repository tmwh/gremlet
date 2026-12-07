import { expect, test } from "./fixtures.mjs";
import { signIn } from "./runs.mjs";

const password = "a long enough password";

/** Invites a person by link from the signed-in page and has them join in their own browser. */
async function join(platform, browser, page, email) {
  await page.goto(platform.origin + "/settings/members");
  await page.getByLabel("Role", { exact: true }).selectOption("member");
  await page.getByLabel("Email (optional)").fill(email);
  await page.getByRole("button", { name: "Make a link" }).click();
  const link = await page.getByLabel("Invitation link").inputValue();
  const outsider = await browser.newContext();
  const person = await outsider.newPage();
  await person.goto(link);
  await person.getByLabel("Email").fill(email);
  await person.getByLabel("Name").fill("Dana");
  await person.getByLabel("Password").fill(password);
  await person.getByRole("button", { name: "Join" }).click();
  await expect(person).toHaveURL(platform.origin + "/issues");
  return { context: outsider, page: person };
}

test("smoke/member-deactivation an owner deactivates a member whose sign-in stops working, then reactivates her", async ({
  page,
  browser,
  platform,
}) => {
  test.setTimeout(180_000);
  const api = await platform.setup();
  await signIn(page, platform);
  const dana = await join(platform, browser, page, "dana@example.test");
  const danaId = (await api("/v1/members")).items.find(
    (member) => member.email === "dana@example.test",
  ).id;

  const project = await api("/v1/projects", {
    method: "POST",
    status: 201,
    data: { name: "Atlas", key: "ATL" },
  });
  const team = await api("/v1/teams", {
    method: "POST",
    status: 201,
    data: {
      project_id: project.id,
      name: "Builders",
      harness: "oh_my_pi",
      lead: { name: "Pip", role_description: "Leads the team." },
    },
  });
  await api(`/v1/teams/${team.id}/update`, {
    method: "POST",
    data: { responsible_member_id: danaId },
  });

  try {
    await page.goto(platform.origin + "/settings/members");
    const people = page.getByRole("list", { name: "People", exact: true });
    const row = people.locator("[data-member]", { hasText: "Dana" });
    await expect(row.getByText("dana@example.test")).toBeVisible();
    await expect(row.getByText("Responsible for Builders")).toBeVisible();
    await row.getByRole("button", { name: "Deactivate…" }).click();

    const asked = page.getByRole("dialog");
    await expect(asked.getByRole("heading", { name: "Deactivate Dana?" })).toBeVisible();
    const duties = asked.getByRole("list");
    await expect(duties.getByRole("link", { name: "Builders" })).toBeVisible();
    await expect(asked.getByText("Nothing: no team", { exact: false })).toHaveCount(0);
    await asked.getByRole("button", { name: "Deactivate Dana" }).click();

    await expect(asked.getByRole("heading", { name: "Dana is deactivated" })).toBeVisible();
    await expect(asked.getByRole("heading", { name: "Left to hand over" })).toBeVisible();
    await expect(asked.getByRole("link", { name: "Builders" })).toBeVisible();
    await asked.getByRole("button", { name: "Done" }).click();

    const block = page.getByRole("region", { name: "Deactivated" });
    await expect(block.getByText("Dana", { exact: true })).toBeVisible();
    await expect(block.getByText(/dana@example\.test/)).toBeVisible();
    await expect(block.getByRole("button", { name: "Left to hand over: 1" })).toBeVisible();
    await expect(people.getByText("Dana", { exact: true })).toHaveCount(0);

    const refused = await dana.page.evaluate(async () => {
      const answer = await fetch("/v1/session");
      return answer.status;
    });
    expect(refused).toBe(401);
    await dana.page.goto(platform.origin + "/inbox");
    await expect(dana.page.getByRole("heading", { name: "Sign in" })).toBeVisible();

    await page.goto(platform.origin + "/settings/members");
    const now = page.getByRole("region", { name: "Deactivated" });
    await now.getByRole("button", { name: "Reactivate" }).click();
    const back = page.getByRole("dialog");
    await expect(back.getByRole("heading", { name: "Reactivate Dana?" })).toBeVisible();
    await expect(back).toContainText("The issues that are held because Dana was deactivated");
    await back.getByRole("button", { name: "Reactivate Dana" }).click();
    await expect(back).toHaveCount(0);
    await expect(page.getByText("Dana can sign in again.")).toBeVisible();
    await expect(people.getByText("Dana", { exact: true })).toBeVisible();
    await expect(page.getByRole("region", { name: "Deactivated" })).toHaveCount(0);

    await dana.page.goto(platform.origin + "/sign-in");
    await dana.page.getByLabel("Email").fill("dana@example.test");
    await dana.page.getByLabel("Password").fill(password);
    await dana.page.getByRole("button", { name: "Sign in" }).click();
    await expect(dana.page).toHaveURL(platform.origin + "/issues");
  } finally {
    await dana.context.close();
  }
});

test("smoke/password-reset an owner makes a reset-password link, the person sets a new password with it, and the link is used up", async ({
  page,
  browser,
  platform,
}) => {
  test.setTimeout(180_000);
  const api = await platform.setup();
  await signIn(page, platform);
  const dana = await join(platform, browser, page, "dana@example.test");
  try {
    await page.goto(platform.origin + "/settings/members");
    const people = page.getByRole("list", { name: "People", exact: true });
    await people
      .locator("[data-member]", { hasText: "Dana" })
      .getByRole("button", { name: "Make a reset-password link" })
      .click();

    const asked = page.getByRole("dialog");
    await expect(
      asked.getByRole("heading", { name: "Make a reset-password link for Dana?" }),
    ).toBeVisible();
    await asked.getByRole("button", { name: "Make a link" }).click();
    await expect(
      asked.getByRole("heading", { name: "Reset-password link for Dana" }),
    ).toBeVisible();
    await expect(asked.getByText(/Shown only now. It works once, until/)).toBeVisible();
    const link = await asked.getByLabel("Reset-password link").inputValue();
    expect(new URL(link).pathname).toBe("/password-reset");
    await asked.getByRole("button", { name: "Done" }).click();

    await dana.page.goto(link);
    await expect(dana.page.getByRole("heading", { name: "Set a new password" })).toBeVisible();
    await expect(dana.page.getByText(/\(dana@example\.test\)|dana@example\.test/)).toHaveCount(0);
    await dana.page.getByLabel("New password").fill("short");
    await dana.page.getByRole("button", { name: "Set password" }).click();
    await expect(dana.page.getByText("Use at least 10 characters.")).toBeVisible();
    await dana.page.getByLabel("New password").fill("a different long password");
    await dana.page.getByRole("button", { name: "Set password" }).click();
    await expect(
      dana.page.getByRole("heading", { name: "Your password is changed" }),
    ).toBeVisible();

    const second = await dana.context.newPage();
    await second.goto(platform.origin + "/password-reset?again=1" + new URL(link).hash);
    await expect(second.getByRole("heading", { name: "This link does not work" })).toBeVisible();
    await second.close();

    await dana.page.getByRole("link", { name: "Sign in" }).click();
    await dana.page.getByLabel("Email").fill("dana@example.test");
    await dana.page.getByLabel("Password").fill("a different long password");
    await dana.page.getByRole("button", { name: "Sign in" }).click();
    await expect(dana.page).toHaveURL(platform.origin + "/issues");
  } finally {
    await dana.context.close();
  }
});
