import type { DiffHunk, FileChange } from "./file-changes";
import { textLines } from "./file-changes";

export type Op<T> = { op: "same" | "del" | "add"; value: T };

const cellLimit = 4_000_000;

/** The longest common subsequence of two lists, as the steps that turn one into the other. */
export function diffLists<T>(
  from: T[],
  to: T[],
  equal: (a: T, b: T) => boolean = Object.is,
): Op<T>[] {
  let start = 0;
  while (start < from.length && start < to.length && equal(from[start] as T, to[start] as T))
    start++;
  let endFrom = from.length;
  let endTo = to.length;
  while (endFrom > start && endTo > start && equal(from[endFrom - 1] as T, to[endTo - 1] as T)) {
    endFrom--;
    endTo--;
  }
  const head = from.slice(0, start).map((value): Op<T> => ({ op: "same", value }));
  const tail = from.slice(endFrom).map((value): Op<T> => ({ op: "same", value }));
  const a = from.slice(start, endFrom);
  const b = to.slice(start, endTo);
  const middle: Op<T>[] = [];
  if (a.length * b.length > cellLimit) {
    for (const value of a) middle.push({ op: "del", value });
    for (const value of b) middle.push({ op: "add", value });
    return [...head, ...middle, ...tail];
  }
  const width = b.length + 1;
  const table = new Uint32Array((a.length + 1) * width);
  for (let i = a.length - 1; i >= 0; i--)
    for (let j = b.length - 1; j >= 0; j--)
      table[i * width + j] = equal(a[i] as T, b[j] as T)
        ? (table[(i + 1) * width + j + 1] as number) + 1
        : Math.max(table[(i + 1) * width + j] as number, table[i * width + j + 1] as number);
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    if (equal(a[i] as T, b[j] as T)) {
      middle.push({ op: "same", value: a[i] as T });
      i++;
      j++;
    } else if ((table[(i + 1) * width + j] as number) >= (table[i * width + j + 1] as number)) {
      middle.push({ op: "del", value: a[i++] as T });
    } else {
      middle.push({ op: "add", value: b[j++] as T });
    }
  }
  while (i < a.length) middle.push({ op: "del", value: a[i++] as T });
  while (j < b.length) middle.push({ op: "add", value: b[j++] as T });
  return [...head, ...middle, ...tail];
}

const context = 3;

/** The file's diff, built from the two texts, with three lines of context around each change. */
export function sourceChange(path: string, before: string | null, after: string): FileChange {
  const ops = diffLists(textLines(before ?? ""), textLines(after));
  const numbered: { op: Op<string>; oldNo: number; newNo: number }[] = [];
  let oldNo = 1;
  let newNo = 1;
  for (const op of ops) {
    numbered.push({ op, oldNo, newNo });
    if (op.op !== "add") oldNo++;
    if (op.op !== "del") newNo++;
  }
  const keep = numbered.map(({ op }) => op.op !== "same");
  const near = keep.map((_, index) => {
    for (let k = Math.max(0, index - context); k <= Math.min(keep.length - 1, index + context); k++)
      if (keep[k]) return true;
    return false;
  });
  const hunks: DiffHunk[] = [];
  let current: DiffHunk | undefined;
  numbered.forEach(({ op, oldNo, newNo }, index) => {
    if (!near[index]) {
      current = undefined;
      return;
    }
    if (!current) {
      current = { header: `@@ -${oldNo} +${newNo} @@`, lines: [] };
      hunks.push(current);
    }
    current.lines.push(
      op.op === "add"
        ? { kind: "add", text: op.value, number: newNo }
        : op.op === "del"
          ? { kind: "del", text: op.value, number: oldNo }
          : { kind: "context", text: op.value, number: newNo },
    );
  });
  return { path, kind: before === null ? "create" : "edit", hunks };
}
