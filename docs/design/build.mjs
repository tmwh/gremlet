#!/usr/bin/env node
// Builds docs/design/prototype/index.html, the self-contained clickable prototype, from the sources in prototype/src
// and the themes in themes.mjs. Stops when a built-in theme misses the contrast it must reach.
// No dependencies: node docs/design/build.mjs
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { THEMES, checkThemes, themesCss } from "./themes.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const src = (name) => readFileSync(join(here, "prototype/src", name), "utf8");
const optional = (name) => (existsSync(join(here, "prototype/src", name)) ? src(name) : "");

const { failures, lowest } = checkThemes();
if (failures.length) {
  console.error(failures.join("\n"));
  process.exit(1);
}

const css = [src("tokens.css"), themesCss(), src("base.css"), src("screens.css")].join("\n");
const themes = "var THEMES = " + JSON.stringify(THEMES.map(({ id, name, note, tag }) => ({ id, name, note, tag }))) + ";";
const scripts = ["gremlin.js", "icons.js", "data.js", "app.js", "screen-issue.js", "screen-inbox.js", "data-more.js", "screens-work.js", "screens-teams.js", "screens-projects.js", "screens-workers.js", "screens-context.js", "screens-admin.js", "screens-structure.js", "screens-changes.js", "screens-policy.js", "screens-staffing.js", "screens-deliver.js", "screens-guards.js", "screens-notify.js", "screens-drive.js", "screens-people.js", "screens-secrets.js", "screens-desktop.js", "screens-move.js", "screens-tokens.js", "screens-logins.js", "screens-intake.js", "dialogs.js", "demo.js"].map(optional).join("\n");

writeFileSync(
  join(here, "prototype/index.html"),
  '<!doctype html>\n<html lang="en">\n<head>\n<meta charset="utf-8">\n<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">\n<meta name="color-scheme" content="light dark">\n<title>Gremlet prototype</title>\n<style>\n' +
    css + '\n</style>\n</head>\n<body>\n<!--\n' + readFileSync(join(here, "prototype/PLAN.txt"), "utf8").trim() + '\n-->\n<div id="root"></div>\n<script>\n' +
    (themes + "\n" + scripts).replace(/<\/script/g, "<\\/script") + "\nboot();\n</script>\n</body>\n</html>\n",
);
const low = lowest.reduce((a, b) => (b[1] < a[1] ? b : a));
console.log("built prototype/index.html with " + THEMES.length + " themes; lowest text contrast " + low[1].toFixed(2) + " (" + low[0] + ")");
