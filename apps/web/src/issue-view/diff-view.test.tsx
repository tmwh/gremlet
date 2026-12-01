// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { FileDiff } from "./diff-view";
import type { FileChange } from "./file-changes";

afterEach(cleanup);

const i18n = setupI18n({ locale: "en", messages: { en: {} } });
const show = (change: FileChange, applied = true) =>
  render(
    <I18nProvider i18n={i18n}>
      <FileDiff change={change} applied={applied} />
    </I18nProvider>,
  );

const long: FileChange = {
  path: "src/long.ts",
  kind: "edit",
  hunks: [
    {
      lines: Array.from({ length: 60 }, (_, index) => ({
        kind: index % 2 === 0 ? ("add" as const) : ("del" as const),
        text: "line " + index,
      })),
    },
  ],
};

test("a diff names its file, counts its lines, and collapses a long change until asked", () => {
  show(long);
  expect(screen.getByText("src/long.ts")).toBeTruthy();
  expect(screen.getByText("+30")).toBeTruthy();
  expect(screen.getByText("−30")).toBeTruthy();
  expect(document.querySelectorAll("[data-diff-line]")).toHaveLength(12);
  fireEvent.click(screen.getByRole("button", { name: "Show all 60 lines" }));
  expect(document.querySelectorAll("[data-diff-line]")).toHaveLength(60);
  fireEvent.click(screen.getByRole("button", { name: "Show fewer lines" }));
  expect(document.querySelectorAll("[data-diff-line]")).toHaveLength(12);
});

test("a short diff has no toggle, a rename names where the file came from, and a failed change says it was not applied", () => {
  show(
    {
      path: "b.rs",
      kind: "rename",
      from: "a.rs",
      hunks: [{ header: "Replaces lines 1-2", lines: [{ kind: "add", text: "y" }] }],
    },
    false,
  );
  expect(screen.queryByRole("button")).toBeNull();
  expect(screen.getByText("a.rs")).toBeTruthy();
  expect(screen.getByText("Replaces lines 1-2")).toBeTruthy();
  expect(screen.getByText("not applied")).toBeTruthy();
});

test("line numbers show when the harness reported them, a deleted file has no body, and a change without content says so", () => {
  show({
    path: "src/main.rs",
    kind: "edit",
    hunks: [
      {
        lines: [
          { kind: "context", text: "fn main() {", number: 4 },
          { kind: "del", text: "    old();", number: 5 },
          { kind: "add", text: "    new();", number: 5 },
        ],
      },
    ],
  });
  expect(screen.getAllByText("5")).toHaveLength(2);
  cleanup();
  show({ path: "gone.txt", kind: "delete", hunks: [{ lines: [{ kind: "del", text: "bye" }] }] });
  expect(screen.getByText("Deleted")).toBeTruthy();
  expect(document.querySelectorAll("[data-diff-line]")).toHaveLength(0);
  cleanup();
  show({ path: "mystery.rs", kind: "edit", hunks: [] });
  expect(
    screen.getByText("The harness reported that this file changed, not what changed."),
  ).toBeTruthy();
});
