// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { DocumentView } from "./document-view";
import type { Deliverable, DeliverableDetail } from "./queries";

afterEach(cleanup);

const i18n = setupI18n({ locale: "en", messages: { en: {} } });

const deliverable: Deliverable = {
  id: "dlv_1",
  issue_id: "iss_1",
  kind: "document",
  title: "Pairing",
  state: "submitted",
  path: "docs/pairing.md",
  content: "ready",
  created_at: "2026-12-01T10:00:00Z",
  updated_at: "2026-12-01T10:00:00Z",
};

const show = (
  document: DeliverableDetail["document"],
  extra: Partial<Deliverable> = {},
  items: Deliverable[] = [],
  review = vi.fn(async () => undefined),
) => {
  render(
    <I18nProvider i18n={i18n}>
      <DocumentView
        detail={{ deliverable: { ...deliverable, ...extra }, document, reviews: [] }}
        items={items}
        review={review}
        onBack={() => {}}
        onOpen={() => {}}
        memberName={() => "Mira"}
        agentName={() => "Rivet"}
      />
    </I18nProvider>,
  );
  return review;
};

const doc = (preview: string | null, before: string | null, extra = {}) => ({
  path: "docs/pairing.md",
  commit: "9c41e7a1234",
  state: "ready" as const,
  preview,
  before,
  ...extra,
});

test("renders the text as submitted and offers the review beside it", async () => {
  const review = show(doc("# Pairing\n\nHello **world**.", null));
  expect(document.querySelector("h1")?.textContent).toBe("Pairing");
  expect(document.querySelector("strong")?.textContent).toBe("world");
  expect(document.body.textContent).toContain("9c41e7a");
  fireEvent.click(screen.getByRole("button", { name: "Approve" }));
  expect(review).toHaveBeenCalledWith("dlv_1", "approve", "");
});

test("a new document has nothing to compare, and an unchanged one says so", () => {
  show(doc("Same.", null));
  fireEvent.click(screen.getByRole("tab", { name: "What changed" }));
  expect(document.querySelector("[data-document-nochange=new]")?.textContent).toContain(
    "New document",
  );
  cleanup();
  show(doc("Same.", "Same."));
  fireEvent.click(screen.getByRole("tab", { name: "What changed" }));
  expect(document.querySelector("[data-document-nochange=same]")).not.toBeNull();
});

test("what changed counts the blocks and marks the words", () => {
  show(doc("Ship on Monday.\n\nNew.", "Ship on Friday."));
  fireEvent.click(screen.getByRole("tab", { name: "What changed" }));
  expect(document.querySelector("[data-document-counts]")?.textContent).toContain(
    "1 changed, 1 added, 0 removed",
  );
  expect(document.querySelector("del")?.textContent).toBe("Friday.");
  expect(document.querySelector("ins")?.textContent).toBe("Monday.");
});

test("the source view draws the file's diff from the two texts", () => {
  show(doc("one\n2\n", "one\ntwo\n"));
  fireEvent.click(screen.getByRole("tab", { name: "Source" }));
  expect(document.querySelector("[data-diff-line=del]")?.textContent).toContain("two");
  expect(document.querySelector("[data-diff-line=add]")?.textContent).toContain("2");
});

test("raw markup is flagged and shown as text", () => {
  show(doc("<script>alert(1)</script>\n\n[x](javascript:alert(1))", null));
  expect(document.querySelector("script")).toBeNull();
  expect(document.querySelector("a")).toBeNull();
  expect(document.querySelector("[data-document-raw]")?.textContent).toContain(
    "Some markup in this file",
  );
});

test("a text that is not Markdown reads as plain text and its changes mark lines", () => {
  show(doc("a\nB\n", "a\nb\n", { path: "notes.txt" }), { path: "notes.txt" });
  expect(document.querySelector("[data-plain=document]")?.textContent).toBe("a\nB\n");
  fireEvent.click(screen.getByRole("tab", { name: "What changed" }));
  expect(document.querySelectorAll("[data-plain-line=add]")).toHaveLength(1);
  expect(document.querySelectorAll("[data-plain-line=del]")).toHaveLength(1);
});

test("a document whose text has not arrived, or is too large, says so and cannot be reviewed yet", () => {
  show(doc(null, null, { state: "pending" }), { content: "pending" });
  expect(document.body.textContent).toContain("The text arrives when this run ends.");
  expect(document.body.textContent).toContain(
    "You can review it when the run ends and the text is here.",
  );
  expect(screen.queryByRole("button", { name: "Approve" })).toBeNull();
  cleanup();
  show(doc(null, null, { state: "too_large" }));
  expect(document.body.textContent).toContain("Larger than 256 KB");
});

test("points to a later deliverable of the same file", () => {
  show(doc("x", null), {}, [{ ...deliverable, id: "dlv_2", created_at: "2026-12-01T12:00:00Z" }]);
  expect(document.querySelector("[data-document-later]")).not.toBeNull();
});
