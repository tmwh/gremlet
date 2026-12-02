import { misfits } from "./fit-check.mjs";
import { expect, test } from "./fixtures.mjs";
import { signIn } from "./runs.mjs";

const widths = [320, 360, 390, 430];

// Runs in the page: the controls of the Tokens page and its dialogs that a thumb or a zoom-on-focus phone trips on.
function touchFaults() {
  const found = [];
  const label = (el) =>
    el.getAttribute("aria-label") ?? el.textContent?.trim().slice(0, 30) ?? el.tagName;
  const shown = (el) => {
    const box = el.getBoundingClientRect();
    return box.width > 1 && box.height > 1 && getComputedStyle(el).visibility !== "hidden";
  };
  for (const el of document.querySelectorAll(
    "[role=dialog] input:not([type=checkbox]), [role=dialog] select",
  )) {
    if (shown(el) && Number.parseFloat(getComputedStyle(el).fontSize) < 16)
      found.push(`the field "${label(el)}" has ${getComputedStyle(el).fontSize} text`);
    if (shown(el) && el.getBoundingClientRect().height < 43.5)
      found.push(
        `the field "${label(el)}" is ${Math.round(el.getBoundingClientRect().height)} px high`,
      );
  }
  for (const el of document.querySelectorAll(
    "[data-token] button, [role=dialog] button:not([data-slot=dialog-close]), [role=dialog] label:has(input)",
  )) {
    if (shown(el) && el.getBoundingClientRect().height < 43.5)
      found.push(`"${label(el)}" is ${Math.round(el.getBoundingClientRect().height)} px high`);
  }
  return found;
}

test("smoke/US-21.2 the Tokens page and its dialogs fit a phone and keep their tap targets", async ({
  page,
  platform,
}) => {
  test.setTimeout(300_000);
  const api = await platform.setup();
  await api("/v1/api-tokens", {
    method: "POST",
    status: 201,
    data: {
      name: "a build server with a long name that has to wrap on a phone and not push the page",
      audiences: ["api", "mcp"],
      scopes: ["read"],
    },
  });
  await signIn(page, platform);
  const problems = [];
  const check = async (where) => {
    await page.evaluate(() =>
      Promise.all(
        document
          .getAnimations()
          .filter((a) => a.effect?.getComputedTiming().endTime !== Number.POSITIVE_INFINITY)
          .map((a) => a.finished.catch(() => undefined)),
      ),
    );
    for (const problem of [
      ...(await page.evaluate(misfits)),
      ...(await page.evaluate(touchFaults)),
    ])
      problems.push(`${where}: ${problem}`);
  };
  for (const width of widths) {
    await page.setViewportSize({ width, height: 800 });
    await page.goto(`${platform.origin}/settings/tokens`);
    await expect(page.locator("[data-token]")).toHaveCount(1);
    await check(`${width} px tokens`);
    await page.getByRole("button", { name: "New token" }).click();
    const dialog = page.getByRole("dialog");
    await expect(dialog.locator("[data-scope]").first()).toBeVisible();
    await check(`${width} px new token dialog`);
    await dialog.getByRole("button", { name: "Create token" }).click();
    await expect(dialog.getByRole("alert").first()).toBeVisible();
    await check(`${width} px new token dialog with refusals`);
    await page.setViewportSize({ width, height: 568 });
    await expect
      .poll(async () => {
        const box = await dialog.boundingBox();
        return box && box.y >= 0 && box.y + box.height <= 568;
      })
      .toBe(true);
  }
  expect(problems).toEqual([]);
});
