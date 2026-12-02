import { expect, test } from "vitest";
import { contextDelivery } from "./context-delivery";

test("CTX-17 the same harness answer says which parts load natively and which through the toolset", () => {
  const claude = contextDelivery("claude_code");
  expect(claude.natively.join(" ")).toContain("system text");
  expect(claude.throughToolset.join(" ")).toContain("rule_read");
  expect(claude.throughToolset.join(" ")).toContain("one step after");
});

test("CTX-17 two harnesses that hide their native files differently say so in different words", () => {
  const claude = contextDelivery("claude_code");
  const codex = contextDelivery("codex");
  const ohMyPi = contextDelivery("oh_my_pi");
  expect(claude.files).toContain("per subagent");
  expect(codex.files).toContain("per session");
  expect(ohMyPi.files).toBe(codex.files);
  expect(claude.files).not.toBe(codex.files);
});
