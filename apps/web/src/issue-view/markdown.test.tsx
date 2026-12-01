// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { cleanup, render } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { Markdown, MarkdownChanges } from "./markdown";
import { countMarks, diffBlocks, hasRawMarkup, parseBlocks } from "./markdown-model";
import { sourceChange } from "./text-diff";

afterEach(cleanup);

const i18n = setupI18n({ locale: "en", messages: { en: {} } });

const blocksOf = (text: string) => parseBlocks(text).map((parsed) => parsed.block);

const show = (text: string) =>
  render(
    <I18nProvider i18n={i18n}>
      <Markdown blocks={blocksOf(text)} />
    </I18nProvider>,
  ).container;

const allowed = new Set([
  "DIV",
  "H1",
  "H2",
  "H3",
  "H4",
  "H5",
  "H6",
  "P",
  "PRE",
  "CODE",
  "BLOCKQUOTE",
  "UL",
  "OL",
  "LI",
  "HR",
  "TABLE",
  "THEAD",
  "TBODY",
  "TR",
  "TH",
  "TD",
  "A",
  "STRONG",
  "EM",
  "SPAN",
  "DEL",
  "INS",
]);

const hostile = [
  "<script>alert(1)</script>",
  "# Title <img src=x onerror=alert(1)>",
  '<div onclick="alert(1)">hello</div>',
  "[click](javascript:alert(1))",
  "[click](JaVaScRiPt:alert(1))",
  "[click]( data:text/html;base64,PHNjcmlwdD4= )",
  "[click](vbscript:x) and [file](file:///etc/passwd)",
  "![x](javascript:alert(1))",
  "![<script>](https://example.com/a.png)",
  '<iframe src="https://example.com"></iframe>',
  "**bold <b>nested *em** broken_ [unclosed](http://x",
  "- <svg onload=alert(1)>\n  - [x](javascript:1)\n    - `<script>`",
  "> <style>*{display:none}</style>\n> > [a](data:x)",
  "| a | b |\n| - | - |\n| <script> | [x](javascript:1) |",
  "```html\n<script>alert(1)</script>\n```",
  '[a](https://example.com" onmouseover="alert(1))',
  '<a href="javascript:alert(1)">x</a>',
];

test.each(hostile)("produces only the page's own elements for %j", (text) => {
  const container = show(text);
  for (const node of container.querySelectorAll("*")) {
    expect(allowed.has(node.tagName), node.tagName).toBe(true);
    for (const attribute of node.getAttributeNames()) {
      expect(attribute.startsWith("on"), attribute).toBe(false);
      expect(attribute).not.toBe("style");
      expect(attribute).not.toBe("src");
    }
    if (node.tagName === "A") expect(node.getAttribute("href")).toMatch(/^https?:\/\//);
  }
});

test("shows raw markup and unsafe links as their own text", () => {
  const container = show("<script>alert(1)</script>\n\n[click](javascript:alert(1))");
  expect(container.textContent).toContain("<script>alert(1)</script>");
  expect(container.textContent).toContain("[click](javascript:alert(1))");
  expect(container.querySelector("a")).toBeNull();
});

test("follows an http link in a new tab without a referrer", () => {
  const link = show("[plan](https://example.com/plan)").querySelector("a");
  expect(link?.getAttribute("href")).toBe("https://example.com/plan");
  expect(link?.getAttribute("rel")).toBe("noopener noreferrer");
  expect(link?.getAttribute("target")).toBe("_blank");
});

test("draws an image as its name in a frame", () => {
  const container = show("![the flow](https://example.com/pairing-flow.png) and ![](a/b/c.png)");
  expect(container.querySelector("img")).toBeNull();
  const frames = [...container.querySelectorAll("[data-md-image]")].map(
    (frame) => frame.textContent,
  );
  expect(frames).toEqual(["Image: the flow, not shown", "Image: c.png, not shown"]);
});

test("renders what a team's documents contain", () => {
  const container = show(
    [
      "# Pairing",
      "",
      "A paragraph with **bold**, *emphasis*, `code` and [a link](https://example.com).",
      "",
      "- one",
      "  - nested",
      "- two",
      "",
      "1. first",
      "2. second",
      "",
      "> a quote",
      "",
      "---",
      "",
      "```ts",
      "const a = 1;",
      "```",
      "",
      "| name | role |",
      "| ---- | ---- |",
      "| Rivet | agent |",
    ].join("\n"),
  );
  expect(container.querySelector("h1")?.textContent).toBe("Pairing");
  expect(container.querySelector("strong")?.textContent).toBe("bold");
  expect(container.querySelector("em")?.textContent).toBe("emphasis");
  expect(container.querySelectorAll("ul ul li")).toHaveLength(1);
  expect(container.querySelectorAll("ol > li")).toHaveLength(2);
  expect(container.querySelector("blockquote")?.textContent).toBe("a quote");
  expect(container.querySelector("hr")).not.toBeNull();
  expect(container.querySelector("pre code")?.textContent).toBe("const a = 1;");
  expect([...container.querySelectorAll("td")].map((cell) => cell.textContent)).toEqual([
    "Rivet",
    "agent",
  ]);
});

test("keeps what it does not know readable as its source", () => {
  const container = show("Term\n: definition\n\n[ref]: https://example.com\n\n* * unfinished **");
  expect(container.textContent).toContain(": definition");
  expect(container.textContent).toContain("[ref]: https://example.com");
});

test("knows raw markup outside code", () => {
  expect(hasRawMarkup("text <div>x</div>")).toBe(true);
  expect(hasRawMarkup("text `<div>` and\n```\n<script>\n```\nplain")).toBe(false);
  expect(hasRawMarkup("a < b and c > d")).toBe(false);
});

test("marks the blocks that changed, were added and went", () => {
  const before =
    "# Plan\n\nWe will ship on Friday after review.\n\nOld paragraph that is gone entirely.\n\nKept.";
  const after =
    "# Plan\n\nWe will ship on Monday after review.\n\nKept.\n\nA new closing paragraph.";
  const blocks = diffBlocks(parseBlocks(before), parseBlocks(after));
  expect(blocks.map((entry) => entry.mark)).toEqual([
    "same",
    "changed",
    "removed",
    "same",
    "added",
  ]);
  expect(countMarks(blocks)).toEqual({ changed: 1, added: 1, removed: 1 });
  const container = render(
    <I18nProvider i18n={i18n}>
      <MarkdownChanges blocks={blocks} />
    </I18nProvider>,
  ).container;
  expect(container.querySelector("del[data-md-removed]")?.textContent).toBe("Friday");
  expect(container.querySelector("ins[data-md-added]")?.textContent).toBe("Monday");
  expect(container.querySelector("[data-md-block=removed]")?.textContent).toContain(
    "Old paragraph",
  );
});

test("builds the source diff from the two texts", () => {
  const change = sourceChange("a.md", "one\ntwo\nthree\n", "one\n2\nthree\n");
  expect(change.kind).toBe("edit");
  const lines = change.hunks.flatMap((hunk) =>
    hunk.lines.map((line) => line.kind + ":" + line.text),
  );
  expect(lines).toEqual(["context:one", "del:two", "add:2", "context:three"]);
  expect(sourceChange("a.md", null, "x\n").kind).toBe("create");
});
