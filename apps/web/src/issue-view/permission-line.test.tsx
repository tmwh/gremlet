// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { cleanup, render } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { ApiSessionContext } from "../api-session";
import { PermissionLine } from "./conversation";

const names = {
  agent: () => ({ name: "Rivet", role: "Lead", seed: "rivet", lead: true }),
  member: (id?: string | null) => (id === "mem_me" ? "You" : "Ada"),
};

function line(decidedBy: string) {
  const { container } = render(
    <I18nProvider i18n={setupI18n({ locale: "en", messages: { en: {} } })}>
      <ApiSessionContext.Provider
        value={{
          origin: window.location.origin,
          organizationId: "org_test",
          memberId: "mem_me",
          credential: { kind: "cookie" },
          role: "owner",
        }}
      >
        <PermissionLine
          names={names}
          entry={{
            type: "permission",
            id: "perm_1",
            agent: null,
            agentLabel: "",
            tool: "web_search",
            target: "",
            allowed: true,
            decidedBy,
            rule: "",
            at: new Date().toISOString(),
          }}
        />
      </ApiSessionContext.Provider>
    </I18nProvider>,
  );
  return container.textContent ?? "";
}

afterEach(cleanup);

test("an approval the reader gave reads as their own, another member's by name", () => {
  expect(line("mem_me")).toContain("web_search allowed with your approval");
  cleanup();
  expect(line("mem_other")).toContain("web_search allowed with Ada's approval");
});
