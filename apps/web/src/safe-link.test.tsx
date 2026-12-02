// @vitest-environment jsdom
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { SafeLink, safeHref } from "./safe-link";

afterEach(cleanup);

test("lets http, https and this origin's paths through", () => {
  expect(safeHref("https://github.com/apps/gremlet")).toBe("https://github.com/apps/gremlet");
  expect(safeHref("http://ghe.local/apps/gremlet")).toBe("http://ghe.local/apps/gremlet");
  expect(safeHref("/settings/github?github=installed")).toBe(
    `${window.location.origin}/settings/github?github=installed`,
  );
});

test("refuses every other scheme, however it is written", () => {
  for (const value of [
    "javascript:alert(1)",
    " JavaScript:alert(1)",
    "java\tscript:alert(1)",
    "java\nscript:alert(1)",
    "\u0000javascript:alert(1)",
    "data:text/html,<script>alert(1)</script>",
    "blob:https://example.com/0f0e",
    "vbscript:msgbox(1)",
    "file:///etc/passwd",
    "http://[",
    "",
    null,
    undefined,
  ]) {
    expect(safeHref(value), String(value)).toBeUndefined();
  }
});

test("a refused URL is shown as text with no link", () => {
  const scripted = "javascript:alert(1)";
  render(<SafeLink href={scripted}>Gremlet test</SafeLink>);
  expect(screen.queryByRole("link")).toBeNull();
  expect(screen.getByText("Gremlet test").tagName).toBe("SPAN");
});

test("a link that opens a new window cannot reach its opener", () => {
  render(
    <SafeLink href="https://github.com" target="_blank">
      GitHub
    </SafeLink>,
  );
  expect(screen.getByRole("link").getAttribute("rel")).toBe("noopener noreferrer");
});

// Every href, src, navigation and form action in the web client that is not a literal goes
// through safe-link.tsx: SafeLink, safeHref or navigateAway. The exceptions are listed with
// why; a new screen that feeds a URL from data straight into one fails here.
const sinks =
  /\bhref=\{|\.href\s*=(?!=)|location\.(assign|replace)\(|location\.href\s*=|window\.open\(|\.action\s*=(?!=)|formAction=\{|\bsrc=\{/g;
const allowed: { file: string; line: RegExp; why: string }[] = [
  {
    file: "safe-link.tsx",
    line: /href=\{target\}|location\.assign\(target\)/,
    why: "the checked URL itself",
  },
  {
    file: "issue-view/conversation.tsx",
    line: /(href|src)=\{content\.url\}/,
    why: "an attachment's object URL, made here from its bytes (attachments are handled apart)",
  },
  {
    file: "company/templates/templates-page.tsx",
    line: /link\.href = URL\.createObjectURL\(/,
    why: "a download of JSON this page wrote",
  },
  {
    file: "drive/drive-file.tsx",
    line: /link\.href = URL\.createObjectURL\(/,
    why: "a download of a Drive file's own bytes, as an object URL made here",
  },
  {
    file: "github/github-settings.tsx",
    line: /form\.action = target;/,
    why: "its only caller passes a URL checked with safeHref",
  },
];

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return name === "locales" ? [] : sources(path);
    return /\.(ts|tsx)$/.test(name) && !/\.test\.tsx?$/.test(name) && !name.endsWith(".gen.ts")
      ? [path]
      : [];
  });
}

// The JSX element an attribute at this offset belongs to.
const elementAt = (text: string, offset: number) =>
  /<([A-Za-z][\w.]*)[^<]*$/.exec(text.slice(0, offset))?.[1];

test("every URL from data reaches the browser through safe-link", () => {
  const root = import.meta.dirname;
  const unchecked = sources(root).flatMap((path) => {
    const file = relative(root, path);
    const text = readFileSync(path, "utf8");
    return [...text.matchAll(sinks)].flatMap((found) => {
      const lineStart = text.lastIndexOf("\n", found.index) + 1;
      const lineEnd = text.indexOf("\n", found.index);
      const line = text.slice(lineStart, lineEnd < 0 ? undefined : lineEnd);
      const through =
        (found[0].startsWith("href=") && elementAt(text, found.index) === "SafeLink") ||
        allowed.some((entry) => entry.file === file && entry.line.test(line));
      const number = text.slice(0, found.index).split("\n").length;
      return through ? [] : [`${file}:${number}: ${line.trim()}`];
    });
  });
  expect(unchecked).toEqual([]);
});

test("the guard catches a URL from data fed straight into a link", () => {
  const text = 'const a = <a className="x" href={pull.url}>PR</a>;';
  const found = [...text.matchAll(sinks)];
  expect(found).toHaveLength(1);
  expect(elementAt(text, found[0]?.index ?? 0)).toBe("a");
});
