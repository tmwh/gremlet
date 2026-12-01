import data from "./themes.json" with { type: "json" };

export type ResolvedTheme = "light" | "dark";
export type ThemeId = keyof typeof data;
export const defaultTheme = "soot" satisfies ThemeId;

export function isThemeId(value: string | null): value is ThemeId {
  return value !== null && Object.hasOwn(data, value);
}

export const themes = (Object.keys(data) as ThemeId[]).map((id) => ({
  id,
  name: data[id].name,
  note: data[id].note,
}));

export function themeTokens(mode: ResolvedTheme, theme: ThemeId = defaultTheme) {
  return data[theme].tokens[mode];
}
