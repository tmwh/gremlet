import { expect, test } from "./fixtures.mjs";
import { createIssue, signIn } from "./runs.mjs";

const svg = [
  '<svg xmlns="http://www.w3.org/2000/svg" onload="window.__svgScript = 1">',
  "<script>window.__svgScript = 1</script>",
  "</svg>",
].join("");

test("smoke/attachment safety keeps an SVG with a script from running and sends the safety headers", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const project = await api("/v1/projects", {
    method: "POST",
    status: 201,
    data: { name: "Shop", key: "SHOP" },
  });
  const issue = await createIssue(api, { title: "Logo", project_id: project.id });
  await signIn(page, platform);
  const opened = [];
  page.context().on("page", (other) => opened.push(other));
  await page.goto(platform.origin + "/issues?issue=" + issue.key);
  await page.getByLabel("Attach files").setInputFiles({
    name: "logo.svg",
    mimeType: "image/svg+xml",
    buffer: Buffer.from(svg),
  });
  await page.getByRole("textbox", { name: "Message" }).fill("Here is the logo.");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  const log = page.getByRole("log", { name: "Conversation" });
  const chip = log.getByRole("button", { name: /logo\.svg/ });
  await expect(chip).toBeVisible();
  await expect(log.getByRole("img", { name: "logo.svg" })).toHaveCount(0);

  const { items } = await api("/v1/issues/" + issue.id + "/attachments");
  expect(items).toMatchObject([{ filename: "logo.svg", media_type: "application/octet-stream" }]);

  const url = page.url();
  const [download] = await Promise.all([page.waitForEvent("download"), chip.click()]);
  expect(download.suggestedFilename()).toBe("logo.svg");
  await page.waitForTimeout(500);
  expect(opened, "no page was opened from the file").toHaveLength(0);
  expect(page.url()).toBe(url);
  expect(await page.evaluate(() => window.__svgScript)).toBeUndefined();

  for (const path of ["/", "/v1/setup"]) {
    const reply = await page.request.get(platform.origin + path);
    expect(reply.headers()["x-content-type-options"], path).toBe("nosniff");
    const policy = reply.headers()["content-security-policy"];
    expect(policy, path).toContain("script-src 'self'");
    expect(policy, path).toContain("object-src 'none'");
    expect(policy, path).toContain("frame-ancestors 'none'");
  }
});
