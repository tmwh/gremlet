// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { CompactionLine } from "./compaction-line";

afterEach(cleanup);

const i18n = setupI18n({ locale: "en", messages: { en: {} } });
const show = (props: Partial<Parameters<typeof CompactionLine>[0]>) =>
  render(
    <I18nProvider i18n={i18n}>
      <CompactionLine
        trigger="auto"
        tokensBefore={120000}
        tokensAfter={18000}
        summary=""
        at="2026-12-01T10:00:00Z"
        {...props}
      />
    </I18nProvider>,
  );

test("an automatic compaction names its sizes and keeps its summary behind a disclosure", () => {
  show({ summary: "The plan so far." });
  expect(screen.getByText("The conversation was compacted automatically")).toBeTruthy();
  expect(screen.getByText("120,000 → 18,000 tokens")).toBeTruthy();
  expect(screen.getByText("The plan so far.").closest("details")).toBeTruthy();
});

test("a compaction the harness described only by its trigger shows no sizes and no disclosure", () => {
  show({ trigger: "manual", tokensBefore: null, tokensAfter: null });
  expect(screen.getByText("The conversation was compacted on request")).toBeTruthy();
  expect(screen.queryByText(/tokens/)).toBeNull();
  expect(document.querySelector("details")).toBeNull();
});
