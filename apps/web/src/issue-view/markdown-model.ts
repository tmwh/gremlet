import { diffLists } from "./text-diff";

export type Inline =
  | { type: "text"; value: string }
  | { type: "code"; value: string }
  | { type: "strong"; children: Inline[] }
  | { type: "em"; children: Inline[] }
  | { type: "link"; href: string; raw: string; children: Inline[] }
  | { type: "image"; name: string };

export type Block =
  | { type: "heading"; level: number; text: string }
  | { type: "paragraph"; text: string }
  | { type: "code"; text: string }
  | { type: "quote"; blocks: Block[] }
  | { type: "list"; ordered: boolean; items: { text: string; children: Block[] }[] }
  | { type: "rule" }
  | { type: "table"; head: string[]; rows: string[][] };

/** A block with the lines it came from, which is what two versions are compared by. */
export type Parsed = { block: Block; source: string };

const fence = /^\s{0,3}(`{3,}|~{3,})/;
const heading = /^\s{0,3}(#{1,6})\s+(.*?)(?:\s+#+)?\s*$/;
const rule = /^\s{0,3}([-*_])(?:\s*\1){2,}\s*$/;
const quote = /^\s{0,3}>/;
const item = /^(\s*)([-*+]|\d{1,9}[.)])\s+(.*)$/;
const tableRule = /^\s*\|?\s*:?-+:?\s*(?:\|\s*:?-+:?\s*)*\|?\s*$/;

const closesFence = (line: string, opening: string) => {
  const marker = fence.exec(line)?.[1];
  return (
    marker !== undefined &&
    marker[0] === opening[0] &&
    marker.length >= opening.length &&
    line.trim() === marker
  );
};

const startsBlock = (line: string) =>
  fence.test(line) || heading.test(line) || rule.test(line) || quote.test(line) || item.test(line);

const cells = (line: string) =>
  line
    .trim()
    .replace(/^\|/, "")
    .replace(/\|$/, "")
    .split("|")
    .map((cell) => cell.trim());

function parseList(
  entries: { indent: number; ordered: boolean; text: string }[],
  position: { at: number },
): Block {
  const first = entries[position.at] as (typeof entries)[number];
  const items: { text: string; children: Block[] }[] = [];
  while (
    position.at < entries.length &&
    (entries[position.at] as (typeof entries)[number]).indent >= first.indent
  ) {
    const entry = entries[position.at++] as (typeof entries)[number];
    const children: Block[] = [];
    while (
      position.at < entries.length &&
      (entries[position.at] as (typeof entries)[number]).indent > entry.indent
    )
      children.push(parseList(entries, position));
    items.push({ text: entry.text, children });
  }
  return { type: "list", ordered: first.ordered, items };
}

/** Reads the Markdown a team writes: every block it does not know stays a paragraph of its own source. */
export function parseBlocks(text: string): Parsed[] {
  const lines = text.replace(/\r\n?/g, "\n").split("\n");
  const out: Parsed[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i] as string;
    if (line.trim() === "") {
      i++;
      continue;
    }
    const start = i;
    const take = (block: Block) => out.push({ block, source: lines.slice(start, i).join("\n") });
    const opening = fence.exec(line);
    if (opening) {
      const marker = opening[1] as string;
      const body: string[] = [];
      i++;
      while (i < lines.length && !closesFence(lines[i] as string, marker))
        body.push(lines[i++] as string);
      i++;
      i = Math.min(i, lines.length);
      take({ type: "code", text: body.join("\n") });
      continue;
    }
    const titled = heading.exec(line);
    if (titled) {
      i++;
      take({ type: "heading", level: (titled[1] as string).length, text: titled[2] as string });
      continue;
    }
    if (rule.test(line)) {
      i++;
      take({ type: "rule" });
      continue;
    }
    if (quote.test(line)) {
      const body: string[] = [];
      while (i < lines.length && quote.test(lines[i] as string))
        body.push((lines[i++] as string).replace(/^\s{0,3}> ?/, ""));
      take({ type: "quote", blocks: parseBlocks(body.join("\n")).map((parsed) => parsed.block) });
      continue;
    }
    if (
      line.includes("|") &&
      i + 1 < lines.length &&
      tableRule.test(lines[i + 1] as string) &&
      (lines[i + 1] as string).includes("-")
    ) {
      const head = cells(line);
      i += 2;
      const rows: string[][] = [];
      while (
        i < lines.length &&
        (lines[i] as string).trim() !== "" &&
        (lines[i] as string).includes("|")
      )
        rows.push(cells(lines[i++] as string));
      take({ type: "table", head, rows });
      continue;
    }
    if (item.test(line)) {
      const entries: { indent: number; ordered: boolean; text: string }[] = [];
      while (i < lines.length) {
        const current = lines[i] as string;
        const match = item.exec(current);
        const sameKind =
          !match ||
          entries.length === 0 ||
          (match[1] as string).replace(/\t/g, "    ").length >
            (entries[0] as (typeof entries)[number]).indent ||
          /\d/.test(match[2] as string) === (entries[0] as (typeof entries)[number]).ordered;
        if (match && !sameKind) break;
        if (match) {
          entries.push({
            indent: (match[1] as string).replace(/\t/g, "    ").length,
            ordered: /\d/.test(match[2] as string),
            text: match[3] as string,
          });
          i++;
        } else if (current.trim() !== "" && /^\s+/.test(current) && entries.length > 0) {
          (entries[entries.length - 1] as (typeof entries)[number]).text += " " + current.trim();
          i++;
        } else if (current.trim() === "" && item.test(lines[i + 1] ?? "")) {
          const next = item.exec(lines[i + 1] as string) as RegExpExecArray;
          if (
            (next[1] as string).length <= (entries[0] as (typeof entries)[number]).indent &&
            /\d/.test(next[2] as string) !== (entries[0] as (typeof entries)[number]).ordered
          )
            break;
          i++;
        } else break;
      }
      take(parseList(entries, { at: 0 }));
      continue;
    }
    const body: string[] = [];
    while (
      i < lines.length &&
      (lines[i] as string).trim() !== "" &&
      (body.length === 0 || !startsBlock(lines[i] as string))
    )
      body.push((lines[i++] as string).trim());
    take({ type: "paragraph", text: body.join(" ") });
  }
  return out;
}

const baseName = (url: string) => url.split(/[?#]/)[0]?.split("/").filter(Boolean).at(-1) ?? url;

/** Reads emphasis, code, links and images in a line of text; whatever it does not know stays text. */
export function parseInline(text: string): Inline[] {
  const out: Inline[] = [];
  let buffer = "";
  const flush = () => {
    if (buffer) out.push({ type: "text", value: buffer });
    buffer = "";
  };
  let i = 0;
  while (i < text.length) {
    const char = text[i] as string;
    if (
      char === "\\" &&
      i + 1 < text.length &&
      /[\\`*_{}[\]()#+\-.!|>~<]/.test(text[i + 1] as string)
    ) {
      buffer += text[i + 1];
      i += 2;
      continue;
    }
    if (char === "`") {
      let run = 1;
      while (text[i + run] === "`") run++;
      const marker = "`".repeat(run);
      const close = text.indexOf(marker, i + run);
      if (close > 0) {
        flush();
        out.push({ type: "code", value: text.slice(i + run, close).trim() });
        i = close + run;
        continue;
      }
    }
    if ((char === "[" || (char === "!" && text[i + 1] === "[")) && i < text.length) {
      const image = char === "!";
      const open = i + (image ? 1 : 0);
      const close = text.indexOf("]", open);
      if (close > 0 && text[close + 1] === "(") {
        const end = text.indexOf(")", close + 2);
        if (end > 0) {
          const target =
            text
              .slice(close + 2, end)
              .trim()
              .split(/\s+/)[0] ?? "";
          const label = text.slice(open + 1, close);
          flush();
          out.push(
            image
              ? { type: "image", name: label.trim() || baseName(target) }
              : {
                  type: "link",
                  href: target,
                  raw: text.slice(i, end + 1),
                  children: parseInline(label),
                },
          );
          i = end + 1;
          continue;
        }
      }
    }
    const double = text.slice(i, i + 2);
    if (double === "**" || double === "__") {
      const close = text.indexOf(double, i + 2);
      if (close > i + 2) {
        flush();
        out.push({ type: "strong", children: parseInline(text.slice(i + 2, close)) });
        i = close + 2;
        continue;
      }
    }
    if ((char === "*" || (char === "_" && !/\w/.test(text[i - 1] ?? " "))) && text[i + 1] !== " ") {
      const close = text.indexOf(char, i + 1);
      if (close > i + 1 && (char === "*" || !/\w/.test(text[close + 1] ?? " "))) {
        flush();
        out.push({ type: "em", children: parseInline(text.slice(i + 1, close)) });
        i = close + 1;
        continue;
      }
    }
    buffer += char;
    i++;
  }
  flush();
  return out;
}

const rawMarkup = /<\/?[A-Za-z!][^>\n]*>/;

/** Whether the text holds markup the browser shows as text instead of rendering it. */
export function hasRawMarkup(text: string) {
  let opened: string | undefined;
  for (const line of text.split(/\r\n?|\n/)) {
    if (opened) {
      if (closesFence(line, opened)) opened = undefined;
      continue;
    }
    opened = fence.exec(line)?.[1];
    if (!opened && rawMarkup.test(line.replace(/`[^`]*`/g, ""))) return true;
  }
  return false;
}

export const isMarkdown = (path: string) => /\.(md|markdown|mdx)$/i.test(path);

export type Mark = "same" | "added" | "removed" | "changed";
export type DiffBlock = { mark: Mark; block: Block; before?: Block; words?: Op[] };
export type Op = { op: "same" | "del" | "add"; value: string };

export const blockText = (block: Block): string | undefined =>
  block.type === "heading" || block.type === "paragraph" ? block.text : undefined;

const words = (text: string) => text.split(/(\s+)/).filter(Boolean);

export const wordDiff = (before: string, after: string): Op[] =>
  diffLists(words(before), words(after));

const similar = (a: string, b: string) => {
  const left = new Set(words(a).filter((word) => word.trim()));
  const right = words(b).filter((word) => word.trim());
  if (right.length === 0 || left.size === 0) return false;
  return right.filter((word) => left.has(word)).length / Math.max(left.size, right.length) >= 0.3;
};

/** The blocks of the new text in order, with those that are gone drawn where they were. */
export function diffBlocks(before: Parsed[], after: Parsed[]) {
  const ops = diffLists(before, after, (a, b) => a.source === b.source);
  const out: DiffBlock[] = [];
  let i = 0;
  while (i < ops.length) {
    if ((ops[i] as (typeof ops)[number]).op === "same") {
      out.push({ mark: "same", block: (ops[i++] as (typeof ops)[number]).value.block });
      continue;
    }
    const gone: Parsed[] = [];
    const came: Parsed[] = [];
    while (i < ops.length && (ops[i] as (typeof ops)[number]).op !== "same") {
      const step = ops[i++] as (typeof ops)[number];
      (step.op === "del" ? gone : came).push(step.value);
    }
    const paired = new Set<number>();
    let emitted = 0;
    const flushGone = (upTo: number) => {
      for (; emitted < upTo; emitted++)
        if (!paired.has(emitted))
          out.push({ mark: "removed", block: (gone[emitted] as Parsed).block });
    };
    came.forEach((added, index) => {
      const old = gone[index];
      const oldText = old && blockText(old.block);
      const newText = blockText(added.block);
      const matches =
        old &&
        old.block.type === added.block.type &&
        (oldText === undefined || newText === undefined || similar(oldText as string, newText));
      if (!old || !matches) {
        out.push({ mark: "added", block: added.block });
        return;
      }
      paired.add(index);
      flushGone(index);
      emitted = index + 1;
      out.push({
        mark: "changed",
        block: added.block,
        before: old.block,
        ...(oldText !== undefined && newText !== undefined
          ? { words: wordDiff(oldText as string, newText) }
          : {}),
      });
    });
    flushGone(gone.length);
  }
  return out;
}

export const countMarks = (blocks: DiffBlock[]) => ({
  changed: blocks.filter((block) => block.mark === "changed").length,
  added: blocks.filter((block) => block.mark === "added").length,
  removed: blocks.filter((block) => block.mark === "removed").length,
});
