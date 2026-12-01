import { type ThemeId, themes, themeTokens } from "@gremlet/tokens";
import { expect, test } from "vitest";

type Rgb = [number, number, number];
const rgb = (hex: string): Rgb => {
  const match = hex.match(/^#([0-9a-f]{6})$/i);
  if (!match) throw new Error("not a six-digit hex colour: " + hex);
  const value = Number.parseInt(match[1] ?? "0", 16);
  return [(value >> 16) & 255, (value >> 8) & 255, value & 255];
};
const over = (top: Rgb, alpha: number, bottom: Rgb): Rgb =>
  top.map((channel, index) => channel * alpha + (bottom[index] ?? 0) * (1 - alpha)) as Rgb;
const luminance = ([r, g, b]: Rgb) => {
  const [lr = 0, lg = 0, lb = 0] = [r, g, b].map((channel) => {
    const unit = channel / 255;
    return unit <= 0.03928 ? unit / 12.92 : ((unit + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * lr + 0.7152 * lg + 0.0722 * lb;
};
const contrast = (a: Rgb, b: Rgb) => {
  const [high = 0, low = 0] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (high + 0.05) / (low + 0.05);
};

test("the diff's text and signs are readable on the added and removed tints in every theme", () => {
  const problems: string[] = [];
  expect(themes.length).toBeGreaterThanOrEqual(12);
  for (const { id } of themes) {
    for (const mode of ["light", "dark"] as const) {
      const values = themeTokens(mode, id as ThemeId) as Record<string, string | undefined>;
      const token = (name: string) => {
        const value = values[name];
        if (value === undefined) throw new Error("no " + name + " token in " + id);
        return value;
      };
      const page = rgb(token("background"));
      const text = rgb(token("foreground"));
      for (const kind of ["diff-add", "diff-del"]) {
        const sign = rgb(token(kind));
        const tint = over(sign, 0.15, page);
        if (contrast(text, tint) < 4.5) problems.push(id + " " + mode + " " + kind + " text");
        if (contrast(sign, tint) < 3) problems.push(id + " " + mode + " " + kind + " sign");
        if (contrast(sign, page) < 3) problems.push(id + " " + mode + " " + kind + " count");
      }
      const caption = over(rgb(token("muted")), 0.4, page);
      if (contrast(rgb(token("muted-foreground")), caption) < 4.5)
        problems.push(id + " " + mode + " caption");
    }
  }
  expect(problems).toEqual([]);
});
