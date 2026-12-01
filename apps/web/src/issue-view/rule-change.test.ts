import { describe, expect, it } from "vitest";
import { lineDiff } from "./rule-change";

describe("lineDiff", () => {
  it("keeps common lines and marks added and removed ones", () => {
    expect(lineDiff("Tests first.\nNo hype.", "Tests first.\nRun clippy.\nNo hype.")).toEqual([
      { op: " ", text: "Tests first." },
      { op: "+", text: "Run clippy." },
      { op: " ", text: "No hype." },
    ]);
    expect(lineDiff("Old line.", "New line.")).toEqual([
      { op: "-", text: "Old line." },
      { op: "+", text: "New line." },
    ]);
  });

  it("shows a new rule as added lines and an archived one as removed lines", () => {
    expect(lineDiff("", "Write plainly.")).toEqual([{ op: "+", text: "Write plainly." }]);
    expect(lineDiff("Write plainly.", "")).toEqual([{ op: "-", text: "Write plainly." }]);
  });
});
