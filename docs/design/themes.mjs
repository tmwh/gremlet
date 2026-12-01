// The built-in themes of Gremlet, as data, and the rule that turns a few chosen colours into the full token set.
// build.mjs turns this into CSS for the prototype and refuses to build a theme whose text does not reach its contrast.
// A theme is token values and nothing else: colours for light and for dark, a corner radius, four font stacks,
// and the case of section labels. It never changes layout, components, words or what a status means.
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));

const rgb = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
const hex = (c) => "#" + c.map((v) => Math.round(Math.max(0, Math.min(255, v))).toString(16).padStart(2, "0")).join("");
export const mix = (a, b, t) => hex(rgb(a).map((v, i) => v + (rgb(b)[i] - v) * t));
const luminance = (h) => {
  const [r, g, b] = rgb(h).map((v) => (v / 255 <= 0.03928 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
export const contrast = (a, b) => (Math.max(luminance(a), luminance(b)) + 0.05) / (Math.min(luminance(a), luminance(b)) + 0.05);
// Moves a colour toward the text colour until it reaches the ratio on every surface it is used on.
const readable = (colour, surfaces, toward, ratio) => {
  let out = colour;
  for (let t = 0.04; t <= 1 && Math.min(...surfaces.map((s) => contrast(out, s))) < ratio; t += 0.04) out = mix(colour, toward, t);
  return out;
};

const SANS = '"Inter Variable", Inter, ui-sans-serif, system-ui, -apple-system, "Segoe UI", sans-serif';
const MONO = '"JetBrains Mono", ui-monospace, "SF Mono", Menlo, Consolas, monospace';
const SERIF = '"Iowan Old Style", "Palatino Linotype", Palatino, Charter, Georgia, serif';
const STATUS = {
  light: { needs: "#9a5200", waiting: "#3f5f8a", review: "#6447b5", done: "#1c7550", failed: "#b83227" },
  dark: { needs: "#f5b84c", waiting: "#8fb0d9", review: "#b7a1f5", done: "#63cfa0", failed: "#ff7b6e" },
};

// What a theme chooses for one mode: page, text, accent. Everything else is derived, and may be chosen instead.
//   bg, fg     the page and the text on it
//   accent     the fill of the primary action; accentFg is its label
//   tint       the accent where it is text or a line: links, the focus ring, "working". Defaults to the accent.
//   card, popover, border, input, working, status{needs,waiting,review,done,failed}, shadow: optional
//   text       the contrast every text colour must reach on the surfaces it sits on (4.5 unless the theme says more)
function derive(seed, dark) {
  const { bg, fg, accent } = seed;
  const text = seed.text ?? 4.5;
  const card = seed.card ?? (dark ? mix(bg, fg, 0.035) : mix(bg, "#ffffff", 0.75));
  const popover = seed.popover ?? (dark ? mix(bg, fg, 0.065) : card);
  const secondary = seed.secondary ?? mix(bg, fg, dark ? 0.1 : 0.05);
  const muted = mix(bg, fg, dark ? 0.065 : 0.025);
  const pages = [bg, card, popover];
  const tint = readable(seed.tint ?? accent, pages, fg, text);
  const accentFg = seed.accentFg ?? [fg, bg, "#ffffff", "#000000"].sort((a, b) => contrast(b, accent) - contrast(a, accent))[0];
  const faint = readable(mix(fg, bg, 0.42), pages, fg, text);
  const status = Object.fromEntries(
    Object.entries({ ...STATUS[dark ? "dark" : "light"], ...seed.status }).map(([k, v]) => [k, readable(v, pages, fg, text)]),
  );
  const working = readable(seed.working ?? tint, pages, fg, text);
  const border = seed.border ?? mix(bg, fg, dark ? 0.13 : 0.09);
  const sidebarAccent = mix(bg, fg, dark ? 0.075 : 0.065);
  return {
    background: bg, foreground: fg, card, "card-foreground": fg, popover, "popover-foreground": fg,
    primary: accent, "primary-foreground": accentFg,
    secondary, "secondary-foreground": fg, muted, "muted-foreground": readable(mix(fg, bg, 0.3), [...pages, secondary], fg, text),
    accent: mix(secondary, accent, 0.1), "accent-foreground": fg,
    destructive: status.failed, border, input: seed.input ?? readable(mix(bg, fg, 0.45), [bg, card], fg, 3), ring: tint,
    sidebar: bg, "sidebar-foreground": fg, "sidebar-primary": accent, "sidebar-primary-foreground": accentFg,
    "sidebar-accent": sidebarAccent, "sidebar-accent-foreground": fg, "sidebar-border": border, "sidebar-ring": tint,
    "chart-1": working, "chart-2": status.waiting, "chart-3": status.review, "chart-4": status.needs, "chart-5": status.done,
    "faint-foreground": faint, link: tint, "primary-border": seed.accentBorder ?? (dark ? accent : mix(accent, fg, 0.22)), inset: mix(bg, card, 0.45),
    "status-working": working, "status-needs-you": status.needs, "status-waiting": status.waiting, "status-review": status.review,
    "status-done": status.done, "status-failed": status.failed, "status-idle": faint,
    "diff-add": status.done, "diff-del": status.failed, "gremlin-ink": "#141610", "gremlin-eye": "#ffffff",
    "shadow-pop": seed.shadow ?? (dark ? "0 0 0 1px rgb(255 255 255 / 0.06), 0 12px 32px rgb(0 0 0 / 0.5)" : "0 1px 2px rgb(0 0 0 / 0.06), 0 8px 24px rgb(0 0 0 / 0.1)"),
  };
}

// Reads "--name: value;" pairs, for the three themes whose values were set by hand.
const pairs = (css) => Object.fromEntries([...css.matchAll(/--([a-z0-9-]+):\s*([^;]+);/g)].map((m) => [m[1], m[2].trim()]));
const byHand = (css) => {
  const t = pairs(css);
  return { ...derive({ bg: t.background, fg: t.foreground, accent: t.primary, accentFg: t["primary-foreground"], card: t.card, tint: t.ring, text: 1 }, false), ...t };
};

const soot = readFileSync(join(here, "prototype/src/tokens.css"), "utf8").split(/^\.dark[^{]*\{/m);

export const THEMES = [
  {
    id: "soot", name: "Soot", note: "Near-black and off-white with one lime accent.", tag: "Default",
    tokens: { light: pairs(soot[0]), dark: { ...pairs(soot[0]), ...pairs(soot[1]) } },
  },
  {
    id: "tide", name: "Tide", note: "Cool slate with a sky-blue accent.",
    light: { bg: "#eef2f5", fg: "#14202b", card: "#ffffff", accent: "#5cc8ff", accentFg: "#04131c", tint: "#0a6795", status: { waiting: "#566878" } },
    dark: { bg: "#0b1014", fg: "#e4ebf0", card: "#11181e", accent: "#5cc8ff", accentFg: "#04131c", status: { waiting: "#9fb0c0" } },
  },
  {
    id: "dusk", name: "Dusk", note: "Violet-grey with a soft violet accent.", radius: "0.625rem",
    light: { bg: "#f1f0f7", fg: "#1b1930", card: "#ffffff", accent: "#6f4fe8", accentFg: "#ffffff", status: { review: "#a8377f" } },
    dark: { bg: "#100f1a", fg: "#e9e7f5", card: "#171626", accent: "#a78bfa", accentFg: "#150f2e", status: { review: "#f0a3d0" } },
  },
  {
    id: "kiln", name: "Kiln", note: "Warm stone with a turquoise glaze.", radius: "0.625rem",
    light: { bg: "#f4f0ea", fg: "#221d18", card: "#fffdfa", accent: "#45d6c4", accentFg: "#03201c", tint: "#0a7468", status: { done: "#3f7a1a" } },
    dark: { bg: "#14110f", fg: "#efe9e2", card: "#1b1815", accent: "#45d6c4", accentFg: "#03201c", status: { done: "#9ad36a" } },
  },
  {
    id: "fog", name: "Fog", note: "Soft greys with no pure black or white.", radius: "0.625rem",
    light: { bg: "#e4e6e8", fg: "#20242a", card: "#eff1f2", accent: "#2f63d8", accentFg: "#ffffff", status: { waiting: "#55616e" } },
    dark: { bg: "#1c1f24", fg: "#dfe3e8", card: "#23272d", accent: "#8db4ff", accentFg: "#0a1b3d", status: { waiting: "#a3b0bf" } },
  },
  {
    id: "fuse", name: "Fuse", note: "Neutral black and white with a hot magenta accent.", radius: "0.375rem",
    light: { bg: "#f4f3f5", fg: "#17161a", card: "#ffffff", accent: "#d81b84", accentFg: "#ffffff" },
    dark: { bg: "#0e0e10", fg: "#ededf0", card: "#151518", accent: "#ff5fb7", accentFg: "#2a0519" },
  },
  {
    id: "graphite", name: "Graphite", note: "Greys only, and true black in the dark. Colour is kept for status.", radius: "0.375rem",
    light: { bg: "#f5f5f5", fg: "#111111", card: "#ffffff", accent: "#111111", accentFg: "#ffffff", tint: "#1f4fa3", working: "#111111", accentBorder: "#111111" },
    dark: { bg: "#000000", fg: "#f0f0f0", card: "#0c0c0c", accent: "#f0f0f0", accentFg: "#000000", tint: "#8ab4ff", working: "#f0f0f0" },
  },
  {
    id: "ledger", name: "Ledger", note: "Paper and ink, serif titles, nearly square corners.",
    radius: "0.1875rem", sans: '"Avenir Next", Avenir, "Gill Sans", "Trebuchet MS", ui-sans-serif, system-ui, sans-serif', display: SERIF, prose: SERIF,
    mono: '"SF Mono", ui-monospace, Menlo, Consolas, monospace', labelCase: "uppercase", labelTracking: "0.08em",
    tokens: {
      light: byHand(`--background: #efe8da; --foreground: #2a2620; --card: #f8f3e8; --card-foreground: #2a2620; --popover: #fbf7ee; --popover-foreground: #2a2620;
        --primary: #2a2620; --primary-foreground: #f8f3e8; --primary-border: #2a2620; --secondary: #e8dfcd; --secondary-foreground: #2a2620; --muted: #efe8d9; --muted-foreground: #5d5548;
        --accent: #e8dfcd; --accent-foreground: #2a2620; --destructive: #a3271b; --border: #d6cab3; --input: #8d8170; --ring: #a4411e;
        --sidebar: #efe8da; --sidebar-foreground: #2a2620; --sidebar-accent: #e3d9c4; --sidebar-border: #d6cab3; --faint-foreground: #6f6657; --link: #a4411e; --inset: #f3ecdf;
        --status-working: #a4411e; --status-needs-you: #8a5a00; --status-waiting: #3f5a78; --status-review: #5f4a8f; --status-done: #2f6b45; --status-failed: #a3271b; --status-idle: #6f6657;
        --diff-add: #2f6b45; --diff-del: #a3271b; --shadow-pop: 0 1px 0 #d6cab3, 0 10px 30px rgb(60 40 10 / 0.18);`),
      dark: byHand(`--background: #191613; --foreground: #ece3d2; --card: #211d19; --card-foreground: #ece3d2; --popover: #29241f; --popover-foreground: #ece3d2;
        --primary: #ece3d2; --primary-foreground: #211d19; --primary-border: #ece3d2; --secondary: #2f2923; --secondary-foreground: #ece3d2; --muted: #29241f; --muted-foreground: #b3a794;
        --accent: #2f2923; --accent-foreground: #ece3d2; --destructive: #f08a78; --border: #3b342c; --input: #7d7263; --ring: #ec8f66;
        --sidebar: #191613; --sidebar-foreground: #ece3d2; --sidebar-accent: #29241f; --sidebar-border: #3b342c; --faint-foreground: #94897a; --link: #ec8f66; --inset: #1d1a16;
        --status-working: #ec8f66; --status-needs-you: #e8b655; --status-waiting: #93b0cf; --status-review: #b9a6e6; --status-done: #7cc497; --status-failed: #f08a78; --status-idle: #94897a;
        --diff-add: #7cc497; --diff-del: #f08a78; --shadow-pop: 0 0 0 1px #3b342c, 0 14px 34px rgb(0 0 0 / 0.55);`),
    },
  },
  {
    id: "machine", name: "Machine room", note: "Phosphor green, monospace, hard edges.",
    radius: "0rem", sans: MONO, display: MONO, prose: '-apple-system, "Helvetica Neue", ui-sans-serif, system-ui, sans-serif', labelCase: "uppercase", labelTracking: "0.06em",
    tokens: {
      light: byHand(`--background: #e9efe4; --foreground: #0d2114; --card: #f6faf2; --card-foreground: #0d2114; --popover: #f6faf2; --popover-foreground: #0d2114;
        --primary: #19e06f; --primary-foreground: #04170b; --primary-border: #0d2114; --secondary: #dbe6d5; --secondary-foreground: #0d2114; --muted: #e6eee0; --muted-foreground: #35503f;
        --accent: #d3e8cf; --accent-foreground: #0d2114; --destructive: #c21f1f; --border: #0d2114; --input: #0d2114; --ring: #00753a;
        --sidebar: #e9efe4; --sidebar-foreground: #0d2114; --sidebar-accent: #d3e8cf; --sidebar-border: #0d2114; --faint-foreground: #4a6453; --link: #00753a; --inset: #edf3e8;
        --status-working: #00753a; --status-needs-you: #9a5a00; --status-waiting: #2b5a82; --status-review: #5a43a8; --status-done: #00753a; --status-failed: #c21f1f; --status-idle: #4a6453;
        --diff-add: #00753a; --diff-del: #c21f1f; --shadow-pop: 4px 4px 0 #0d2114;`),
      dark: byHand(`--background: #070b08; --foreground: #d5f7dc; --card: #0c120d; --card-foreground: #d5f7dc; --popover: #101811; --popover-foreground: #d5f7dc;
        --primary: #3dff8b; --primary-foreground: #03130a; --primary-border: #3dff8b; --secondary: #14221a; --secondary-foreground: #d5f7dc; --muted: #111b14; --muted-foreground: #8fb49b;
        --accent: #14291c; --accent-foreground: #d5f7dc; --destructive: #ff6b6b; --border: #24402e; --input: #3f6b4e; --ring: #3dff8b;
        --sidebar: #070b08; --sidebar-foreground: #d5f7dc; --sidebar-accent: #12241a; --sidebar-border: #24402e; --faint-foreground: #6f9a7d; --link: #3dff8b; --inset: #0a0f0b;
        --status-working: #3dff8b; --status-needs-you: #ffb000; --status-waiting: #7fc4ff; --status-review: #c5a8ff; --status-done: #3dff8b; --status-failed: #ff6b6b; --status-idle: #6f9a7d;
        --diff-add: #3dff8b; --diff-del: #ff6b6b; --shadow-pop: 4px 4px 0 #24402e;`),
    },
  },
  {
    id: "blueprint", name: "Blueprint", note: "Drafting blue, pale lines, monospace titles.", radius: "0.125rem", display: MONO, labelCase: "uppercase", labelTracking: "0.06em",
    light: { bg: "#e9f0fb", fg: "#0f2a5c", card: "#f7faff", accent: "#0f2a5c", accentFg: "#ffffff", tint: "#1d4fb3", border: "#b5c7e6", accentBorder: "#0f2a5c", status: { waiting: "#4a6185" } },
    dark: { bg: "#0e2148", fg: "#e8f0ff", card: "#132a59", popover: "#18336b", accent: "#e8f0ff", accentFg: "#0e2148", tint: "#9cc2ff", border: "#2c4a8a", status: { waiting: "#b3c3de" } },
  },
  {
    id: "arcade", name: "Arcade", note: "Deep purple with a cyan glow.", radius: "0.75rem",
    light: { bg: "#f3effc", fg: "#1d1038", card: "#ffffff", accent: "#19d3ea", accentFg: "#04222a", tint: "#0a6f80", status: { review: "#b0308c" } },
    dark: { bg: "#150b2e", fg: "#f3eaff", card: "#1d1140", popover: "#26184f", accent: "#2ee6ff", accentFg: "#04222a", border: "#352359", status: { review: "#ff8fd6" } },
  },
  {
    id: "chalk", name: "Chalk", note: "Black on white or white on black, every text at 7:1 or more.", tag: "High contrast", radius: "0.25rem",
    light: { bg: "#ffffff", fg: "#000000", card: "#ffffff", accent: "#0037da", accentFg: "#ffffff", text: 7, border: "#767676", input: "#000000", secondary: "#ececec",
      status: { needs: "#7a4100", waiting: "#1f4f8f", review: "#4b2fa3", done: "#0b5c3a", failed: "#a1160d" } },
    dark: { bg: "#000000", fg: "#ffffff", card: "#000000", popover: "#0d0d0d", accent: "#6fe3ff", accentFg: "#000000", text: 7, border: "#8a8a8a", input: "#ffffff", secondary: "#1f1f1f",
      status: { needs: "#ffc857", waiting: "#a9cdff", review: "#cdbbff", done: "#7be3b3", failed: "#ff9488" } },
  },
].map((t) => ({
  radius: "0.5rem", sans: SANS, display: t.sans ?? SANS, prose: t.sans ?? SANS, mono: MONO, labelCase: "none", labelTracking: "0", tag: "",
  ...t,
  tokens: t.tokens ?? { light: derive(t.light, false), dark: derive(t.dark, true) },
}));

const block = (tokens) => Object.entries(tokens).filter(([k]) => !/^(radius|font-|label-)/.test(k)).map(([k, v]) => "--" + k + ": " + v + ";").join(" ");

// Soot stays in tokens.css, the default under :root. Every other theme is a block that sets every token, so that
// a theme never inherits from the one under it and any element can show a theme by carrying data-theme.
export const themesCss = () =>
  THEMES.filter((t) => t.id !== "soot").map((t) =>
    "/* " + t.name + " */\n" +
    '[data-theme="' + t.id + '"] { color-scheme: light; ' + block(t.tokens.light) +
    " --radius: " + t.radius + "; --font-sans: " + t.sans + "; --font-display: " + t.display + "; --font-prose: " + t.prose + "; --font-mono: " + t.mono +
    "; --label-case: " + t.labelCase + "; --label-tracking: " + t.labelTracking + "; }\n" +
    '.dark [data-theme="' + t.id + '"], [data-theme="' + t.id + '"].dark { color-scheme: dark; ' + block(t.tokens.dark) + " }",
  ).join("\n");

// The contrast every built-in theme must reach, in both modes. Returns the failures and the lowest text ratio per theme.
export function checkThemes() {
  const failures = [], lowest = [];
  for (const t of THEMES) {
    const need = t.light?.text ?? 4.5;
    let low = 99;
    for (const mode of ["light", "dark"]) {
      const k = t.tokens[mode];
      const test = (fg, surfaces, ratio, text) => surfaces.forEach((s) => {
        const c = contrast(k[fg], k[s]);
        if (text) low = Math.min(low, c);
        if (c < ratio) failures.push(t.id + " " + mode + ": " + fg + " on " + s + " is " + c.toFixed(2) + ", needs " + ratio);
      });
      test("foreground", ["background", "card", "popover", "secondary", "muted", "accent", "sidebar-accent", "inset"], need, true);
      test("muted-foreground", ["background", "card", "popover", "secondary"], need, true);
      test("faint-foreground", ["background", "card"], need, true);
      test("primary-foreground", ["primary"], need, true);
      ["link", "status-working", "status-needs-you", "status-waiting", "status-review", "status-done", "status-failed"].forEach((c) => test(c, ["background", "card"], need, true));
      test("ring", ["background", "card"], 3);
      test("input", ["background", "card"], 3);
    }
    lowest.push([t.id, low]);
  }
  return { failures, lowest };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { failures, lowest } = checkThemes();
  console.log(lowest.map(([id, c]) => id + " " + c.toFixed(2)).join("\n"));
  if (failures.length) { console.log("\n" + failures.join("\n")); process.exit(1); }
}
