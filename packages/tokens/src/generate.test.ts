import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { cssFile, generateCss, generateData } from "./generate";
import { defaultTheme, isThemeId, themes, themeTokens } from "./index";

test("all 24 production palettes match the contrast-validated design and generated CSS", async () => {
  const data = await generateData();
  expect(themes).toHaveLength(12);
  expect(themes.map(({ id }) => id)).toEqual(Object.keys(data));
  const keys = Object.keys(themeTokens("light")).sort();

  for (const { id, name, note } of themes) {
    const expected = data[id];
    expect({ name, note }).toEqual({ name: expected?.name, note: expected?.note });
    for (const mode of ["light", "dark"] as const) {
      expect(themeTokens(mode, id)).toEqual(expected?.tokens[mode]);
      expect(Object.keys(themeTokens(mode, id)).sort()).toEqual(keys);
    }
  }

  expect(readFileSync(cssFile, "utf8")).toBe(generateCss(data));
});

test("the mode-only API still uses Soot and unknown theme IDs are rejected", () => {
  expect(defaultTheme).toBe("soot");
  expect(themeTokens("light").background).toBe("#f3f3ef");
  expect(themeTokens("dark").background).toBe("#0f100e");
  expect(isThemeId("soot")).toBe(true);
  expect(isThemeId("unknown")).toBe(false);
  expect(isThemeId("__proto__")).toBe(false);
  expect(isThemeId(null)).toBe(false);
});
