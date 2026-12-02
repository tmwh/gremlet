import { expect, test } from "./fixtures.mjs";
import { createIssue, signIn, startRunWorker } from "./runs.mjs";

const longFile = Array.from(
  { length: 60 },
  (_, index) => "export const item" + index + " = " + index + ";",
).join("\n");

const script = [
  {
    when: "Change files",
    steps: [
      { do: "say", text: "diff-start-mark" },
      {
        do: "tool",
        name: "Edit",
        input: {
          file_path: "/repo/src/retry.ts",
          old_string: "const max = 3;\nconst base = 100;",
          new_string: "const max = 5;\nconst base = 100;\nconst cap = 2000;",
        },
      },
      {
        do: "tool",
        name: "Write",
        input: { file_path: "/repo/NOTES.md", content: "# Notes\n\nFirst line.\n" },
      },
      {
        do: "tool",
        name: "MultiEdit",
        input: {
          file_path: "/repo/src/pool.ts",
          edits: [
            { old_string: "size = 4", new_string: "size = 8" },
            { old_string: "idle = 30", new_string: "idle = 60" },
          ],
        },
      },
      {
        do: "tool",
        name: "apply_patch",
        input: [
          { path: "/repo/src/new.rs", kind: { type: "add" }, diff: "pub fn made() {}\n" },
          {
            path: "/repo/src/main.rs",
            kind: { type: "update", move_path: null },
            diff: "@@ -1,3 +1,3 @@ fn main\n fn main() {\n-    old();\n+    new();\n }\n",
          },
        ],
      },
      // The stub carries out only read, write, list and shell, so this write is applied and
      // the others, which it does not know, come back as failed calls.
      {
        do: "tool",
        name: "write",
        input: { path: "tools/copy.mjs", content: longFile, text: longFile },
      },
      {
        do: "tool",
        name: "edit",
        input: {
          input: "[tools/assets.mjs#43D8]\nPUT 67.=74:\n+  let art = 0;\n+  art += 1;\nCUT 90.=91",
        },
      },
      { do: "say", text: "diff-done-mark" },
    ],
  },
];

test("smoke/session diffs shows each harness's file edits, writes and patches as diffs that fit a phone", async ({
  page,
  platform,
  stub,
  scratch,
}) => {
  test.setTimeout(120_000);
  const api = await platform.setup();
  const { team } = await startRunWorker({ platform, api, stub, scratch }, script);
  const issue = await createIssue(api, { title: "Change files", assignee_team_id: team.id });
  await signIn(page, platform);
  await page.goto(platform.origin + "/issues?issue=" + issue.key);
  const log = page.getByRole("log", { name: "Conversation" });
  await expect(log.getByText("diff-done-mark", { exact: true })).toBeVisible({ timeout: 60_000 });
  const work = log.getByRole("button", { name: /^Worked for/ });
  await work.click();
  await expect(work, "the click opens the work group").toHaveAttribute("aria-expanded", "true");

  const file = (path) => log.locator("figure[data-file-change]").filter({ hasText: path });
  const retry = file("/repo/src/retry.ts");
  await expect(work, "the work group is still open").toHaveAttribute("aria-expanded", "true");
  await expect(retry).toHaveAttribute("data-file-change", "edit");
  await expect(retry.locator("[data-diff-line=del] [data-diff-text]")).toHaveText([
    "const max = 3;",
    "const base = 100;",
  ]);
  await expect(retry.locator("[data-diff-line=add] [data-diff-text]")).toHaveText([
    "const max = 5;",
    "const base = 100;",
    "const cap = 2000;",
  ]);
  await expect(retry).toContainText("+3");
  await expect(retry).toContainText("−2");

  await expect(file("/repo/NOTES.md")).toHaveAttribute("data-file-change", "create");
  await expect(file("/repo/src/pool.ts").locator("[data-diff-hunk]")).toHaveCount(2);
  await expect(file("/repo/src/new.rs")).toHaveAttribute("data-file-change", "create");
  const main = file("/repo/src/main.rs");
  await expect(main).toContainText("fn main");
  await expect(main.locator("[data-diff-line=del] [data-diff-text]")).toHaveText(["    old();"]);
  await expect(main.locator("[data-diff-line=add] [data-diff-text]")).toHaveText(["    new();"]);
  const assets = file("tools/assets.mjs");
  await expect(assets).toContainText("Replaces lines 67-74");
  await expect(assets).toContainText("Removes lines 90-91");
  await expect(assets.locator("[data-diff-line=add] [data-diff-text]")).toHaveText([
    "  let art = 0;",
    "  art += 1;",
  ]);

  const long = file("tools/copy.mjs");
  await expect(long).toHaveAttribute("data-applied", "true");
  await expect(retry).toHaveAttribute("data-applied", "false");
  await expect(retry).toContainText("not applied");
  await expect(long.locator("[data-diff-line]")).toHaveCount(12);
  await long.getByRole("button", { name: "Show all 60 lines" }).click();
  await expect(long.locator("[data-diff-line]")).toHaveCount(60);
  await long.getByRole("button", { name: "Show fewer lines" }).click();
  await expect(long.locator("[data-diff-line]")).toHaveCount(12);

  for (const theme of ["soot", "machine"]) {
    await page.evaluate((id) => localStorage.setItem("gremlet.theme-id", id), theme);
    for (const width of [320, 390]) {
      await page.setViewportSize({ width, height: 800 });
      await page.reload();
      await work.click();
      await expect(work, "the click opens the work group").toHaveAttribute("aria-expanded", "true");
      await expect(work, "the work group is still open").toHaveAttribute("aria-expanded", "true");
      await expect(file("/repo/src/retry.ts")).toBeVisible();
      const overflow = await page.evaluate(() => {
        const wide = document.documentElement.scrollWidth - window.innerWidth;
        const outside = [...document.querySelectorAll("figure[data-file-change]")].filter(
          (figure) => figure.getBoundingClientRect().right > window.innerWidth + 1,
        ).length;
        return { wide, outside };
      });
      expect(overflow, theme + " " + width + " px").toEqual({
        wide: expect.any(Number),
        outside: 0,
      });
      expect(overflow.wide).toBeLessThanOrEqual(0);
      if (process.env.GREMLET_DIFF_SHOTS) {
        await page.screenshot({
          path: process.env.GREMLET_DIFF_SHOTS + "/session-diffs-" + theme + "-" + width + ".png",
          fullPage: true,
        });
      }
    }
  }
});
