export const tokens = {
  background: ["#f6f5ef", "#181c19"],
  foreground: ["#232a24", "#e6ebe3"],
  card: ["#fcfbf7", "#202622"],
  "card-foreground": ["#232a24", "#e6ebe3"],
  popover: ["#fcfbf7", "#252c27"],
  "popover-foreground": ["#232a24", "#e6ebe3"],
  primary: ["#285c4d", "#9fceb0"],
  "primary-foreground": ["#fffefa", "#152a1e"],
  secondary: ["#e9ede2", "#29382e"],
  "secondary-foreground": ["#34483a", "#cde1d2"],
  muted: ["#eeeee6", "#272e29"],
  "muted-foreground": ["#596358", "#a7b5a9"],
  accent: ["#e1eadd", "#293a2e"],
  "accent-foreground": ["#285442", "#c4e3cb"],
  destructive: ["#a53339", "#f19697"],
  border: ["#d9ded2", "#38453a"],
  input: ["#838e83", "#788b7b"],
  ring: ["#407660", "#9fceb0"],
  sidebar: ["#ecefe7", "#202721"],
  "sidebar-foreground": ["#303d33", "#d8e4d9"],
  "sidebar-primary": ["#285c4d", "#9fceb0"],
  "sidebar-primary-foreground": ["#fffefa", "#152a1e"],
  "sidebar-accent": ["#dce7d9", "#2a3c31"],
  "sidebar-accent-foreground": ["#234d3b", "#c4e3cb"],
  "sidebar-border": ["#d5ddcf", "#354237"],
  "sidebar-ring": ["#407660", "#9fceb0"],
  "chart-1": ["#397561", "#a3ceb2"],
  "chart-2": ["#8e603b", "#e1ad7d"],
  "chart-3": ["#505d94", "#aeb9ec"],
  "chart-4": ["#79644c", "#cdb591"],
  "chart-5": ["#8b546a", "#daa4b8"],
  "status-open": ["#456354", "#aeceba"],
  "status-active": ["#345f8a", "#a7cef4"],
  "status-waiting": ["#79561b", "#efd094"],
  "status-done": ["#2e693e", "#a5d4ae"],
  "agent-avatar": ["#dce7d9", "#304735"],
  radius: ["0.625rem", "0.625rem"],
  "type-sans": ["system-ui, sans-serif", "system-ui, sans-serif"],
  "type-display": ["Georgia, serif", "Georgia, serif"],
  "type-mono": ["ui-monospace, monospace", "ui-monospace, monospace"],
} as const;

export type ResolvedTheme = "light" | "dark";

export function themeTokens(theme: ResolvedTheme) {
  const index = theme === "light" ? 0 : 1;
  return Object.fromEntries(
    Object.entries(tokens).map(([name, values]) => [name, values[index]]),
  ) as { [K in keyof typeof tokens]: (typeof tokens)[K][number] };
}
