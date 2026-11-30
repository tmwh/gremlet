import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { cssFile, generateCss } from "./generate";

test("the committed theme CSS matches the shared tokens", () => {
  expect(readFileSync(cssFile, "utf8")).toBe(generateCss());
});
