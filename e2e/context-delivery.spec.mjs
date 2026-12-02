import { expect, test } from "./fixtures.mjs";
import { signIn } from "./runs.mjs";

// CTX-17: the context screen says, per harness, which parts of a team's context the harness loads
// itself and which arrive through the Gremlet toolset, and what that changes. Two harnesses that
// hide their repository files differently must say different words.
test("smoke/the context screen says per harness what loads natively and what comes through the toolset", async ({
  page,
  platform,
}) => {
  const api = await platform.setup();
  const project = await api("/v1/projects", {
    method: "POST",
    status: 201,
    data: { name: "Core", key: "CORE" },
  });
  const team = (name, harness) =>
    api("/v1/teams", {
      method: "POST",
      status: 201,
      data: { project_id: project.id, name, harness, lead: { name: `${name} lead` } },
    });
  const claude = await team("Claude side", "claude_code");
  const codex = await team("Codex side", "codex");

  await signIn(page, platform);
  const open = async (id) => {
    await page.goto(`${platform.origin}/teams/${id}?tab=context`);
    await page.getByRole("button", { name: "Effective context", exact: true }).click();
    return page.locator("[data-context-delivery]");
  };

  const claudeBlock = await open(claude.id);
  await expect(claudeBlock).toHaveAttribute("data-context-delivery", "claude_code");
  await expect(claudeBlock).toContainText("Claude Code loads itself");
  await expect(claudeBlock).toContainText("and what Gremlet delivers");
  await expect(claudeBlock.locator("[data-context-native]")).toContainText("system text");
  await expect(claudeBlock.locator("[data-context-toolset]")).toContainText("rule_read");
  await expect(claudeBlock.locator("[data-context-toolset]")).toContainText("memory_get");
  await expect(claudeBlock.locator("[data-context-toolset]")).toContainText(
    "one step after the agent touched the file",
  );
  await expect(claudeBlock.locator("[data-context-files]")).toContainText("per subagent");

  const codexBlock = await open(codex.id);
  await expect(codexBlock).toHaveAttribute("data-context-delivery", "codex");
  await expect(codexBlock.locator("[data-context-files]")).toContainText("per session");
  await expect(codexBlock.locator("[data-context-files]")).not.toContainText("per subagent");
  await expect(codexBlock.locator("[data-context-toolset]")).toContainText("rule_read");
});
