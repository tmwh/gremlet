import { expect, test } from "vitest";
import { countLines, fileChangesOf, patchChanges, textLines } from "./file-changes";

const lines = (file: { hunks: { lines: { kind: string; text: string }[] }[] } | undefined) =>
  (file?.hunks ?? []).flatMap((hunk) => hunk.lines.map((line) => line.kind.charAt(0) + line.text));
const one = <T>(value: T | undefined): T => {
  if (value === undefined) throw new Error("expected a value");
  return value;
};

test("Claude Code's Edit shows the old lines as removed and the new ones as added", () => {
  const [file] =
    fileChangesOf("Edit", {
      file_path: "/repo/src/retry.ts",
      old_string: "const max = 3;\nconst base = 100;",
      new_string: "const max = 5;\nconst base = 100;\nconst cap = 2000;",
      replace_all: false,
    }) ?? [];
  expect(file).toMatchObject({ path: "/repo/src/retry.ts", kind: "edit" });
  expect(lines(file)).toEqual([
    "dconst max = 3;",
    "dconst base = 100;",
    "aconst max = 5;",
    "aconst base = 100;",
    "aconst cap = 2000;",
  ]);
  expect(countLines(one(file))).toEqual({ added: 3, removed: 2 });
});

test("Claude Code's Write is a created file and MultiEdit one hunk for each edit", () => {
  const [written] =
    fileChangesOf("Write", { file_path: "notes.md", content: "# Notes\n\nOne.\n" }) ?? [];
  expect(written).toMatchObject({ path: "notes.md", kind: "create" });
  expect(lines(written)).toEqual(["a# Notes", "a", "aOne."]);

  const [multi] =
    fileChangesOf("MultiEdit", {
      file_path: "a.ts",
      edits: [
        { old_string: "one", new_string: "1" },
        { old_string: "two", new_string: "2" },
      ],
    }) ?? [];
  expect(multi?.hunks).toHaveLength(2);
  expect(countLines(one(multi))).toEqual({ added: 2, removed: 2 });
});

test("Codex's apply_patch changes become created, deleted, edited and renamed files", () => {
  const files =
    fileChangesOf("apply_patch", [
      { path: "new.txt", kind: { type: "add" }, diff: "hello\nworld\n" },
      { path: "old.txt", kind: { type: "delete" }, diff: "gone\n" },
      {
        path: "src/main.rs",
        kind: { type: "update", move_path: null },
        diff: "@@ -1,3 +1,3 @@ fn main\n fn main() {\n-    old();\n+    new();\n }\n",
      },
      {
        path: "a.rs",
        kind: { type: "update", move_path: "b.rs" },
        diff: "@@ -1 +1 @@\n-x\n+y\n",
      },
    ]) ?? [];
  expect(files.map((file) => [file.kind, file.path, file.from])).toEqual([
    ["create", "new.txt", undefined],
    ["delete", "old.txt", undefined],
    ["edit", "src/main.rs", undefined],
    ["rename", "b.rs", "a.rs"],
  ]);
  expect(lines(files[0])).toEqual(["ahello", "aworld"]);
  expect(lines(files[1])).toEqual(["dgone"]);
  expect(files[2]?.hunks[0]?.header).toBe("fn main");
  expect(lines(files[2])).toEqual(["cfn main() {", "d    old();", "a    new();", "c}"]);
  expect(files[2]?.hunks[0]?.lines.map((line) => line.number)).toEqual([1, 2, 2, 3]);
});

test("a patch in text form is read the same way", () => {
  const files = patchChanges(
    [
      "*** Begin Patch",
      "*** Add File: hello.txt",
      "+hi",
      "*** Update File: src/lib.rs",
      "@@ pub fn run",
      " let a = 1;",
      "-let b = 2;",
      "+let b = 3;",
      "*** Delete File: stale.txt",
      "*** End Patch",
    ].join("\n"),
  );
  expect(files.map((file) => [file.kind, file.path])).toEqual([
    ["create", "hello.txt"],
    ["edit", "src/lib.rs"],
    ["delete", "stale.txt"],
  ]);
  expect(lines(files[1])).toEqual(["clet a = 1;", "dlet b = 2;", "alet b = 3;"]);
  expect(
    fileChangesOf("apply_patch", { input: "*** Begin Patch\n*** Add File: x\n+y\n*** End Patch" }),
  ).toHaveLength(1);
});

test("oh-my-pi's write, and its edit operations, which carry the new lines but not the old ones", () => {
  expect(fileChangesOf("write", { path: "x.ts", content: "a\nb" })?.[0]).toMatchObject({
    path: "x.ts",
    kind: "create",
  });
  const files =
    fileChangesOf("edit", {
      input: [
        "[tools/copy.mjs#43D8]",
        "PUT 67.=74:",
        "+  let art = 0;",
        "+  art += 1;",
        "PUT >12:",
        "+// after twelve",
        "CUT 30.=31",
        "[tools/old.mjs#AAAA]",
        "REM",
        "[tools/a.mjs#BBBB]",
        "MV tools/b.mjs",
      ].join("\n"),
    }) ?? [];
  expect(files.map((file) => [file.kind, file.path, file.from])).toEqual([
    ["edit", "tools/copy.mjs", undefined],
    ["delete", "tools/old.mjs", undefined],
    ["rename", "tools/b.mjs", "tools/a.mjs"],
  ]);
  expect(files[0]?.hunks.map((hunk) => hunk.header)).toEqual([
    "Replaces lines 67-74",
    "Adds after line 12",
    "Removes lines 30-31",
  ]);
  expect(lines(files[0])).toEqual(["a  let art = 0;", "a  art += 1;", "a// after twelve"]);
});

test("oh-my-pi's patch inside an edit is read as a patch", () => {
  const files = fileChangesOf("edit", {
    input: "*** Begin Patch\n*** Update File: a.ts\n@@\n-one\n+two\n*** End Patch",
  });
  expect(files?.[0]).toMatchObject({ path: "a.ts", kind: "edit" });
});

test("calls that do not change a file, or that carry no known shape, are left alone", () => {
  expect(fileChangesOf("shell", { command: "ls" })).toBeUndefined();
  expect(fileChangesOf("Edit", { file_path: "a.ts" })).toBeUndefined();
  expect(fileChangesOf("edit", { input: "not an edit" })).toBeUndefined();
  expect(fileChangesOf("apply_patch", [])).toBeUndefined();
  expect(textLines("a\nb\n")).toEqual(["a", "b"]);
});
