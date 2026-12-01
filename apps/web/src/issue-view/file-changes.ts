export type DiffLine = {
  kind: "add" | "del" | "context";
  text: string;
  /** The line's number in its file: the new file's for added and unchanged lines, the old one's for removed. Known only when the harness reported a unified diff. */
  number?: number;
};

export type DiffHunk = {
  /** What the hunk says about where it applies, such as "Replaces lines 67-74". */
  header?: string;
  lines: DiffLine[];
};

export type FileChange = {
  path: string;
  kind: "edit" | "create" | "delete" | "rename";
  /** The path a rename moved the file from. */
  from?: string;
  hunks: DiffHunk[];
};

const record = (value: unknown): Record<string, unknown> =>
  value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : {};
const str = (value: unknown) => (typeof value === "string" ? value : undefined);

export function textLines(text: string): string[] {
  if (text === "") return [];
  const lines = text.split("\n");
  if (lines.at(-1) === "") lines.pop();
  return lines;
}

const change = (path: string, kind: FileChange["kind"], hunks: DiffHunk[], from?: string) => ({
  path,
  kind,
  hunks,
  ...(from ? { from } : {}),
});

const replacement = (before: string, after: string): DiffHunk => ({
  lines: [
    ...textLines(before).map((text) => ({ kind: "del" as const, text })),
    ...textLines(after).map((text) => ({ kind: "add" as const, text })),
  ],
});

const written = (path: string, content: string) =>
  change(path, "create", [
    { lines: textLines(content).map((text) => ({ kind: "add" as const, text })) },
  ]);

export function countLines(file: FileChange) {
  let added = 0;
  let removed = 0;
  for (const hunk of file.hunks)
    for (const line of hunk.lines) {
      if (line.kind === "add") added += 1;
      if (line.kind === "del") removed += 1;
    }
  return { added, removed };
}

// A unified diff body, as Codex reports an update: "@@ -a,b +c,d @@" hunks of " ", "+" and "-" lines.
export function unifiedHunks(diff: string): DiffHunk[] {
  const hunks: DiffHunk[] = [];
  let hunk: DiffHunk | undefined;
  let oldNumber: number | undefined;
  let newNumber: number | undefined;
  for (const line of textLines(diff)) {
    if (line.startsWith("@@")) {
      hunk = { header: line.match(/^@@[^@]*@@\s*(.*)$/)?.[1] || undefined, lines: [] };
      hunks.push(hunk);
      const start = line.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)/);
      oldNumber = start ? Number(start[1]) : undefined;
      newNumber = start ? Number(start[2]) : undefined;
      continue;
    }
    if (!hunk) {
      if (
        /^(---|\+\+\+|diff |index |\*\*\* |new file mode|deleted file mode|old mode|new mode|similarity index|dissimilarity index|rename from|rename to|copy from|copy to|Binary files)/.test(
          line,
        )
      )
        continue;
      hunk = { lines: [] };
      hunks.push(hunk);
    }
    if (line.startsWith("\\")) continue;
    const mark = line[0];
    if (mark === "+") {
      hunk.lines.push({ kind: "add", text: line.slice(1), number: newNumber });
      if (newNumber !== undefined) newNumber += 1;
    } else if (mark === "-") {
      hunk.lines.push({ kind: "del", text: line.slice(1), number: oldNumber });
      if (oldNumber !== undefined) oldNumber += 1;
    } else {
      hunk.lines.push({
        kind: "context",
        text: mark === " " ? line.slice(1) : line,
        number: newNumber,
      });
      if (newNumber !== undefined) newNumber += 1;
      if (oldNumber !== undefined) oldNumber += 1;
    }
  }
  return hunks.filter((h) => h.lines.length > 0);
}

// The whole text of a file Codex added or deleted, with or without "+" or "-" in front.
function wholeFile(diff: string, mark: "+" | "-", kind: "add" | "del"): DiffHunk {
  const lines = textLines(diff);
  const marked = lines.length > 0 && lines.every((line) => line === "" || line.startsWith(mark));
  return {
    lines: lines.map((line) => ({ kind, text: marked ? line.slice(1) : line })),
  };
}

export function codexChanges(input: unknown): FileChange[] {
  const changes = Array.isArray(input) ? input : Object.values(record(input));
  const out: FileChange[] = [];
  for (const item of changes) {
    const entry = record(item);
    const path = str(entry.path);
    if (!path) continue;
    const kindField = entry.kind;
    const kind = str(kindField) ?? str(record(kindField).type) ?? "update";
    const moved = str(record(kindField).move_path) ?? str(entry.move_path);
    const diff = str(entry.diff) ?? str(entry.unified_diff) ?? "";
    if (kind === "add") out.push(change(path, "create", [wholeFile(diff, "+", "add")]));
    else if (kind === "delete") out.push(change(path, "delete", [wholeFile(diff, "-", "del")]));
    else if (moved) out.push(change(moved, "rename", unifiedHunks(diff), path));
    else out.push(change(path, "edit", unifiedHunks(diff)));
  }
  return out;
}

// The patch text "*** Begin Patch ... *** End Patch" that apply_patch takes.
export function patchChanges(text: string): FileChange[] {
  const out: FileChange[] = [];
  let file: FileChange | undefined;
  let hunk: DiffHunk | undefined;
  const open = (path: string, kind: FileChange["kind"]) => {
    file = change(path, kind, []);
    hunk = undefined;
    out.push(file);
  };
  for (const line of text.split("\n")) {
    const header = line.match(/^\*\*\* (Add File|Update File|Delete File|Move to): (.+)$/);
    if (header) {
      const [, what, path = ""] = header;
      if (what === "Add File") open(path, "create");
      else if (what === "Update File") open(path, "edit");
      else if (what === "Delete File") open(path, "delete");
      else if (file) {
        file.from = file.path;
        file.path = path;
        file.kind = "rename";
      }
      continue;
    }
    if (!file || line.startsWith("*** ")) continue;
    if (line.startsWith("@@")) {
      hunk = { header: line.replace(/^@@\s*/, "") || undefined, lines: [] };
      file.hunks.push(hunk);
      continue;
    }
    if (!hunk) {
      if (line === "") continue;
      hunk = { lines: [] };
      file.hunks.push(hunk);
    }
    const mark = line[0];
    if (mark === "+") hunk.lines.push({ kind: "add", text: line.slice(1) });
    else if (mark === "-") hunk.lines.push({ kind: "del", text: line.slice(1) });
    else if (mark === " ") hunk.lines.push({ kind: "context", text: line.slice(1) });
  }
  return out.map((entry) => ({ ...entry, hunks: entry.hunks.filter((h) => h.lines.length > 0) }));
}

const span = (spec: string) => {
  const range = spec.match(/^(\d+)\.=(\d+)/);
  if (range) return "lines " + range[1] + "-" + range[2];
  const one = spec.match(/^(\d+)/);
  return one ? "line " + one[1] : "";
};

// oh-my-pi's edit input: "[path#hash]" then line-addressed operations. It does not carry the text
// it replaces, so a hunk says which lines the added lines take the place of.
function ompChanges(input: string): FileChange[] {
  const out: FileChange[] = [];
  let file: FileChange | undefined;
  let hunk: DiffHunk | undefined;
  const lines = input.split("\n");
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index] ?? "";
    if (line.startsWith("*** Begin Patch")) {
      const end = lines.indexOf("*** End Patch", index);
      const block = lines.slice(index, end === -1 ? undefined : end + 1).join("\n");
      out.push(...patchChanges(block));
      index = end === -1 ? lines.length : end;
      file = undefined;
      continue;
    }
    const target = line.match(/^\[(.+?)(?:#[0-9A-Za-z]+)?\]$/);
    if (target) {
      file = change(target[1] ?? "", "edit", []);
      hunk = undefined;
      out.push(file);
      continue;
    }
    if (!file) continue;
    if (line.startsWith("+")) {
      hunk?.lines.push({ kind: "add", text: line.slice(1) });
      continue;
    }
    const operation = line.match(/^(PUT|CUT|REM|MV)\b\s*(.*)$/);
    if (!operation) continue;
    const [, name, rest = ""] = operation;
    const spec = rest
      .replace(/\s*@\S+.*$/, "")
      .replace(/:$/, "")
      .trim();
    hunk = undefined;
    if (name === "REM") file.kind = "delete";
    else if (name === "MV") {
      file.from = file.path;
      file.path = rest.trim();
      file.kind = "rename";
    } else if (name === "CUT") {
      file.hunks.push({ header: "Removes " + (span(spec) || spec), lines: [] });
    } else {
      const where = spec.startsWith(">$")
        ? "Adds at the end"
        : spec.startsWith(">")
          ? "Adds after " + span(spec.slice(1))
          : spec.startsWith("<")
            ? "Adds before " + span(spec.slice(1))
            : "Replaces " + (span(spec) || spec);
      hunk = { header: where, lines: [] };
      file.hunks.push(hunk);
    }
  }
  return out.filter((entry) => entry.hunks.length > 0 || entry.kind !== "edit");
}

type Edit = { old: string; next: string };

function claudeEdits(entry: Record<string, unknown>): Edit[] {
  const edits = Array.isArray(entry.edits) ? entry.edits : [entry];
  return edits.flatMap((item) => {
    const edit = record(item);
    const old = str(edit.old_string) ?? str(edit.old_text) ?? str(edit.oldText);
    const next = str(edit.new_string) ?? str(edit.new_text) ?? str(edit.newText);
    return old === undefined && next === undefined ? [] : [{ old: old ?? "", next: next ?? "" }];
  });
}

/**
 * The files a file-writing tool call changes, from its name and input as the harnesses report
 * them: Claude Code's Edit, MultiEdit and Write, Codex's apply_patch, and oh-my-pi's edit and
 * write. Undefined when the call is not one of them or its input is not in a known shape.
 */
export function fileChangesOf(name: string, input: unknown): FileChange[] | undefined {
  const entry = record(input);
  const path = str(entry.file_path) ?? str(entry.path);
  const tool = name.toLowerCase();
  let files: FileChange[] = [];
  if (tool === "apply_patch") {
    const patch = typeof input === "string" ? input : (str(entry.input) ?? str(entry.patch));
    files = patch !== undefined ? patchChanges(patch) : codexChanges(input);
  } else if (tool === "write" && path && str(entry.content) !== undefined) {
    files = [written(path, str(entry.content) ?? "")];
  } else if (tool === "edit" || tool === "multiedit") {
    const text = str(entry.input);
    if (text !== undefined && !path) files = ompChanges(text);
    else if (path) {
      const hunks = claudeEdits(entry).map((edit) => replacement(edit.old, edit.next));
      files = hunks.length > 0 ? [change(path, "edit", hunks)] : [];
    }
  }
  return files.length > 0 ? files : undefined;
}
