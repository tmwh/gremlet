// Gremlet prototype: state, router, shell. Plain DOM and template strings; no framework.
var state = {
  route: { name: "issue", args: ["GRM-142"] },
  q: {},
  mode: null,
  theme: "soot",
  pane: "overview",
  paneOpen: true,
  sheet: false,
  open: { run3: true, fizz: true },
  answered: {},
  confirming: null,
  sent: [],
  delivery: "steer",
  note: false,
  run: "live",
  scenario: "normal",
  inboxTab: "needs",
  inboxSel: "n1",
  menu: null,
  dialog: null,
  toast: null,
  paused: {},
  shut: {},
  loading: false,
  demoOpen: false,
  logins: {},
  keys: {},
  took: {},
  ompProvider: {}, ompRead: {},
  askErr: null,
};
var Screens = {};
var Actions = {};
var Dialogs = {};

function esc(s) {
  return String(s == null ? "" : s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}
function gremlinAv(name, size, opts) {
  opts = opts || {};
  return Gremlin.svg(name, { size: size || 24, mood: opts.mood, label: opts.label, cls: opts.cls, hue: DATA.hues[name] });
}
function personAv(id, size) {
  var p = person(id);
  return '<span class="person" style="--s:' + (size || 24) + 'px" aria-hidden="true">' + esc(p.initials) + "</span>";
}
function teamAv(id, size, mood) {
  var t = team(id);
  return gremlinAv(t.lead, size, { mood: mood });
}
var STATUS = {
  working: ["st-working", "Working"], needs: ["st-needs", "Needs you"], waiting: ["st-waiting", "Waiting"],
  limit: ["st-waiting", "Waiting on a limit"], review: ["st-review", "In review"], done: ["st-done", "Done"],
  failed: ["st-failed", "Failed"], todo: ["st-todo", "Todo"], backlog: ["st-backlog", "Backlog"],
  paused: ["st-paused", "Paused"], queued: ["st-queued", "Queued"], idle: ["st-idle", "Idle"],
  canceled: ["st-canceled", "Canceled"], offline: ["st-offline", "Offline"],
};
function statusIcon(kind) {
  var s = STATUS[kind] || STATUS.todo;
  return '<span class="status ' + s[0] + '">' + icon(s[0]) + "</span>";
}
function status(kind, label) {
  var s = STATUS[kind] || STATUS.todo;
  return '<span class="status ' + s[0] + '">' + icon(s[0]) + '<span class="lbl">' + esc(label || s[1]) + "</span></span>";
}
function href(path, extra) {
  var q = {};
  ["theme", "mode", "chrome"].forEach(function (k) { if (state.q[k] != null) q[k] = state.q[k]; });
  Object.keys(extra || {}).forEach(function (k) { q[k] = extra[k]; });
  var qs = Object.keys(q).map(function (k) { return k + "=" + encodeURIComponent(q[k]); }).join("&");
  return "#/" + path + (qs ? (path.indexOf("?") < 0 ? "?" : "&") + qs : "");
}
function go(path, extra) { location.hash = href(path, extra); }
function act(name, arg) { return ' data-act="' + name + '"' + (arg != null ? ' data-arg="' + esc(arg) + '"' : ""); }
function kbd(k) { return '<span class="kbd">' + k + "</span>"; }

function parseHash() {
  var raw = location.hash.replace(/^#\/?/, "");
  var parts = raw.split("?");
  var segs = parts[0].split("/").filter(Boolean);
  var q = {};
  (parts[1] || "").split("&").filter(Boolean).forEach(function (kv) {
    var i = kv.indexOf("=");
    q[decodeURIComponent(i < 0 ? kv : kv.slice(0, i))] = i < 0 ? "" : decodeURIComponent(kv.slice(i + 1));
  });
  state.q = q;
  state.route = { name: segs[0] || DEFAULT_ROUTE[0], args: segs.length ? segs.slice(1) : DEFAULT_ROUTE.slice(1) };
  if (!Screens[state.route.name]) state.route = { name: DEFAULT_ROUTE[0], args: DEFAULT_ROUTE.slice(1) };
  if (q.theme && THEMES.some(function (t) { return t.id === q.theme; })) state.theme = q.theme;
  if (q.mode === "light" || q.mode === "dark") state.mode = q.mode;
  if (q.pane) state.pane = q.pane;
  if (q.tab) state.inboxTab = q.tab;
  if (q.run) state.run = q.run;
  if (q.scenario) state.scenario = q.scenario;
  if (q.dialog) state.dialog = { name: q.dialog, arg: q.arg };
  if (q.agent) state.agentFilter = q.agent;
  if (q.term) state.term = q.term;
}
var DEFAULT_ROUTE = ["issue", "GRM-142"];

function applyTheme() {
  var dark = state.mode ? state.mode === "dark" : window.matchMedia("(prefers-color-scheme: dark)").matches;
  document.documentElement.classList.toggle("dark", dark);
  document.documentElement.classList.toggle("light", !dark);
  document.documentElement.setAttribute("data-theme", state.theme);
}

function freshInstance() { return state.route.name === "welcome" && (state.wstep || Number(state.q.wstep) || 1) < 6; }
function needsCount() {
  return DATA.inbox.filter(function (n) { return !waitsOn(n) && !n.fyi && !state.answered[n.id] && (!n.runs || n.runs.indexOf(state.run) >= 0) && ntfListed(n) && !ntfSettled(n); }).length;
}

function Sidebar() {
  var r = state.route;
  var cur = function (name, arg) { return r.name === name && (arg == null || r.args[0] === arg) ? ' aria-current="page"' : ""; };
  var teamRow = function (id, depth) {
    var t = team(id);
    var st = state.paused[id] ? "paused" : t.state;
    var line = state.paused[id] ? "Paused by you" : t.line;
    return '<a class="team-nav' + (depth ? " nested" : "") + '" href="' + href("team/" + id) + '"' + cur("team", id) + ">" +
      teamAv(id, 28, st === "paused" ? "asleep" : null) +
      '<span class="col"><span class="t1 trunc">' + esc(t.name) + (t.onDemand ? '<span class="od" title="Hired on demand by ' + esc(team(t.onDemand.byTeam).name) + '">' + icon("bolt", "sm") + '<span class="sr">hired on demand</span></span>' : "") + '</span><span class="t2">' + statusIcon(st) + '<span class="trunc">' + esc(line) + "</span></span></span>" +
      "<time>" + esc(t.ago) + "</time></a>";
  };
  var n = needsCount();
  var fresh = freshInstance(), ws = state.wstep || Number(state.q.wstep) || 1;
  if (fresh) n = 0;
  // A project is a group; its teams live inside it. A team never appears outside its project.
  var keys = Object.keys(DATA.projects);
  if (fresh) keys = ws < 4 ? [] : keys.slice(0, 1);
  var projects = keys.map(function (k) {
    var p = DATA.projects[k], ids = projectTree(k), shut = !!state.shut[k];
    if (fresh) ids = ws < 5 ? [] : ids.slice(0, 2);
    return '<div class="proj"><div class="proj-h"><button class="proj-caret" aria-expanded="' + !shut + '" aria-label="' + (shut ? "Show" : "Hide") + " the teams of " + esc(p.name) + '"' + act("proj-toggle", k) + ">" + icon(shut ? "right" : "down", "sm") + "</button>" +
      '<a class="proj-a" href="' + href("project/" + k) + '"' + cur("project", k) + ">" + icon(p.repo ? "branch" : "folder") + '<span class="trunc">' + esc(p.name) + "</span>" + PrivateMark("project", k, true) + "</a>" +
      '<span class="count">' + (fresh ? 0 : p.open) + '</span><button class="btn btn-ghost btn-sm btn-icon" title="Hire a team into ' + esc(p.name) + '"' + act("dialog", "hire") + ' data-arg2="' + k + '">' + icon("plus", "sm") + '<span class="sr">Hire a team into ' + esc(p.name) + "</span></button></div>" +
      (shut ? "" : '<div class="proj-teams">' + (ids.length ? ids.map(function (x) { return teamRow(x[0], x[1]); }).join("") : '<div class="sb-none">No teams yet</div>') + "</div>") + "</div>";
  }).join("") || '<div class="sb-none">No projects yet</div>';
  return '<nav class="sidebar" aria-label="Main">' +
    '<div class="sb-top"><button class="org"' + act("menu", "org") + ">" + Gremlin.svg("Gremlet", { size: 22, hue: "lime" }) + '<span class="trunc">' + esc(DATA.org.name) + "</span>" + icon("down", "sm") + "</button>" +
    '<button class="btn btn-ghost btn-icon" title="Search and commands"' + act("palette") + ">" + icon("search") + '<span class="sr">Search and commands</span></button>' +
    '<button class="btn btn-ghost btn-icon" title="New issue"' + act("dialog", "new-issue") + ">" + icon("edit") + '<span class="sr">New issue</span></button></div>' +
    '<div class="sb-scroll">' +
    '<a class="nav" href="' + href("inbox") + '"' + cur("inbox") + ">" + icon("inbox") + "Inbox" + (n ? '<span class="count hot">' + n + "</span>" : "") + "</a>" +
    '<a class="nav" href="' + href("issues") + '"' + cur("issues") + ">" + icon("issues") + "Issues</a>" +
    '<a class="nav" href="' + href("org") + '"' + cur("org") + ">" + icon("teams") + "Organization</a>" +
    '<a class="nav" href="' + href("drive") + '"' + cur("drive") + ">" + icon("drive") + "Drive</a>" +
    '<div class="sb-sec"><div class="sb-h"><a class="sb-ha" href="' + href("projects") + '"' + cur("projects") + '>Projects</a><button class="btn btn-ghost btn-sm btn-icon" title="Add a project"' + act("dialog", "project") + ">" + icon("plus", "sm") + '<span class="sr">Add a project</span></button></div>' + projects + "</div>" +
    "</div>" +
    '<div class="sb-foot">' +
    '<a class="nav" href="' + href("workers") + '"' + cur("workers") + ">" + icon("server") + 'Workers<span class="count" style="display:inline-flex;align-items:center;gap:5px"><span class="dot" style="color:var(--status-' + (fresh && ws < 2 ? "idle" : "done") + ')"></span>' + (fresh ? (ws < 2 ? 0 : 1) : 3) + "</span></a>" +
    '<a class="nav" href="' + href("usage") + '"' + cur("usage") + ">" + icon("gauge") + "Usage and budgets</a>" +
    '<a class="nav" href="' + href("settings") + '"' + cur("settings") + ">" + icon("gear") + "Settings</a>" +
    '<div class="me">' + personAv("mira", 24) + '<span class="trunc grow" style="font-weight:500">' + esc(person("mira").name) + "</span></div>" +
    "</div></nav>";
}

function TabStrip() {
  var r = state.route;
  var tabs = [
    { path: "issue/GRM-142", key: "GRM-142", label: "Worker pairing by short-lived code", st: state.run === "stopped" ? "paused" : state.run === "needs" ? "needs" : "working", on: r.name === "issue" && r.args[0] === "GRM-142" },
    { path: "inbox", label: "Inbox", ic: "inbox", on: r.name === "inbox" },
    { path: "team/mgmt", label: "Management", av: "mgmt", on: r.name === "team" && r.args[0] === "mgmt" },
  ];
  if (freshInstance()) tabs = [];
  if (!tabs.some(function (t) { return t.on; })) {
    var s = Screens[r.name];
    tabs.push({ path: [r.name].concat(r.args).join("/"), label: s && s.title ? (typeof s.title === "function" ? s.title(r.args) : s.title) : r.name, on: true });
  }
  return '<div class="tabstrip" role="tablist" aria-label="Open tabs">' + tabs.map(function (t) {
    return '<a class="wtab" role="tab" aria-selected="' + (t.on ? "true" : "false") + '" href="' + href(t.path) + '">' +
      (t.st ? statusIcon(t.st) : t.av ? teamAv(t.av, 16) : t.ic ? icon(t.ic, "sm") : "") +
      (t.key ? '<span class="key">' + t.key + "</span>" : "") + '<span class="trunc">' + esc(t.label) + "</span></a>";
  }).join("") + '<button class="btn btn-ghost btn-sm btn-icon" title="Open in a new tab">' + icon("plus", "sm") + '<span class="sr">New tab</span></button></div>';
}

function BottomBar() {
  var r = state.route.name;
  var item = function (path, ic, label, on, pip) {
    return '<a class="bb" href="' + href(path) + '"' + (on ? ' aria-current="page"' : "") + ">" + icon(ic) + label + (pip ? '<span class="pip">' + pip + "</span>" : "") + "</a>";
  };
  return '<nav class="bottombar" aria-label="Main">' +
    item("inbox", "inbox", "Inbox", r === "inbox", freshInstance() ? 0 : needsCount()) +
    item("issues", "issues", "Issues", r === "issues" || r === "issue") +
    item("org", "teams", "Organization", r === "projects" || r === "project" || r === "teams" || r === "team" || r === "org") +
    item("workers", "server", "Workers", r === "workers" || r === "worker") +
    item("more", "menu", "More", r === "more" || r === "usage" || r === "settings" || r === "drive") + "</nav>";
}

function DemoBar() {
  if (state.q.chrome === "0") return "";
  var seg = function (key, opts, curVal) {
    return '<span class="seg">' + opts.map(function (o) {
      return "<button" + act("set-" + key, o[0]) + ' aria-pressed="' + (curVal === o[0] ? "true" : "false") + '">' + o[1] + "</button>";
    }).join("") + "</span>";
  };
  var dark = document.documentElement.classList.contains("dark");
  return '<div class="demo" data-open="' + (state.demoOpen ? "true" : "false") + '"><b>Gremlet</b><span class="muted">prototype</span>' +
    '<button class="btn btn-ghost btn-sm demo-more only-phone" aria-expanded="' + (state.demoOpen ? "true" : "false") + '"' + act("demo-more") + ">Demo options" + icon("down", "sm") + "</button>" +
    (typeof demoControls === "function" ? demoControls() : "") +
    '<span class="grow"></span><span class="muted">Theme</span><select id="demo-theme" aria-label="Theme">' + THEMES.map(function (t) { return '<option value="' + t.id + '"' + (t.id === state.theme ? " selected" : "") + ">" + esc(t.name) + "</option>"; }).join("") + "</select>" +
    seg("mode", [["light", "Light"], ["dark", "Dark"]], dark ? "dark" : "light") +
    '<button class="btn btn-ghost btn-sm"' + act("reset") + ">Reset</button></div>";
}

function render() {
  applyTheme();
  var s = Screens[state.route.name];
  var body = s.render(state.route.args);
  var html = s.bare ? DemoBar() + '<div class="app bare"><main class="view" id="view">' + body + "</main></div>" : DemoBar() + '<div class="app">' + Sidebar() + '<div class="main">' + TabStrip() + '<main class="view" id="view">' + body + "</main></div>" + BottomBar() + "</div>";
  if (state.dialog && Dialogs[state.dialog.name]) html += '<div class="scrim"' + act("close-dialog") + ">" + Dialogs[state.dialog.name](state.dialog.arg) + "</div>";
  if (state.menu) html += state.menu.html;
  if (state.toast) html += '<div class="toast" role="status" aria-live="polite">' + esc(state.toast.text) + (state.toast.undo ? "<button" + act("undo") + ">Undo</button>" : "") + "</div>";
  var root = document.getElementById("root");
  var scroll = {};
  root.querySelectorAll("[data-scroll]").forEach(function (el) { scroll[el.getAttribute("data-scroll")] = el.scrollTop; });
  var focusId = document.activeElement && document.activeElement.id;
  var selStart = document.activeElement && document.activeElement.selectionStart;
  root.innerHTML = html;
  root.querySelectorAll("[data-scroll]").forEach(function (el) {
    var k = el.getAttribute("data-scroll");
    if (el.hasAttribute("data-stick") && (scroll[k] == null || state.stick)) el.scrollTop = el.scrollHeight;
    else if (scroll[k] != null) el.scrollTop = scroll[k];
  });
  state.stick = false;
  root.querySelectorAll(".pane-tabs .tabs").forEach(function (t) {
    var sel = t.querySelector('[aria-selected="true"]');
    if (sel) { var a = sel.getBoundingClientRect(), b = t.getBoundingClientRect(); if (a.right > b.right) t.scrollLeft += a.right - b.right + 8; else if (a.left < b.left) t.scrollLeft -= b.left - a.left + 8; }
    var more = function () { t.style.setProperty("--fl", t.scrollLeft > 4 ? "24px" : "0px"); t.style.setProperty("--fr", t.scrollWidth - t.clientWidth - t.scrollLeft > 4 ? "28px" : "0px"); };
    more(); t.addEventListener("scroll", more, { passive: true });
  });
  if (focusId) { var f = document.getElementById(focusId); if (f) { f.focus(); try { f.setSelectionRange(selStart, selStart); } catch (e) {} } }
  if (state.dialog) { var d = root.querySelector(".dialog [autofocus]") || root.querySelector(".dialog input, .dialog textarea, .dialog button"); if (d && !root.querySelector(".dialog :focus")) d.focus(); }
  document.title = (typeof s.title === "function" ? s.title(state.route.args) : s.title) + " · Gremlet";
}

function toast(text, undo) {
  clearTimeout(toast.t);
  state.toast = { text: text, undo: undo };
  toast.t = setTimeout(function () { state.toast = null; render(); }, undo ? 5000 : 2600);
}
function openMenu(trigger, items) {
  var r = trigger.getBoundingClientRect();
  var up = r.bottom > window.innerHeight * 0.6;
  var style = "left:" + Math.max(8, Math.min(r.left, window.innerWidth - 300)) + "px;" + (up ? "bottom:" + (window.innerHeight - r.top + 6) + "px" : "top:" + (r.bottom + 6) + "px");
  state.menu = { html: '<div class="menu" role="menu" style="' + style + '">' + items.map(function (it) {
    if (it === "-") return "<hr>";
    return '<button class="mi" role="menuitem"' + act(it.act, it.arg) + ">" + (it.icon ? icon(it.icon) : "<span></span>") + "<span><b>" + esc(it.label) + "</b>" + (it.sub ? "<small>" + esc(it.sub) + "</small>" : "") + "</span>" + (it.kbd ? '<span class="row" style="gap:3px">' + it.kbd + "</span>" : "<span></span>") + "</button>";
  }).join("") + "</div>" };
  render();
  var first = document.querySelector(".menu .mi"); if (first) first.focus();
}

Actions["set-theme"] = function (v) { state.theme = v; state.q.theme = v; };
Actions["set-mode"] = function (v) { state.mode = v === "system" ? null : v; if (state.mode) state.q.mode = v; else delete state.q.mode; };
Actions.reset = function () { location.hash = ""; location.reload(); };
Actions.dialog = function (name, el) { state.dialog = { name: name, arg: el && el.getAttribute("data-arg2") }; };
Actions["close-dialog"] = function (arg, el, ev) { if (ev && ev.target !== el && arg !== "force") return false; state.dialog = null; };
Actions.undo = function () { if (state.toast && state.toast.undo) state.toast.undo(); state.toast = null; };
Actions.go = function (path) { go(path); return false; };
Actions.toast = function (text) { toast(text); };
Actions.palette = function () { state.dialog = { name: "palette" }; };
Actions["proj-toggle"] = function (k) { state.shut[k] = !state.shut[k]; };
Actions["demo-more"] = function () { state.demoOpen = !state.demoOpen; };

document.addEventListener("click", function (ev) {
  var el = ev.target.closest("[data-act]");
  if (state.menu && !ev.target.closest(".menu")) { state.menu = null; if (!el) { render(); return; } }
  if (!el) return;
  var name = el.getAttribute("data-act");
  if (!Actions[name]) return;
  if (ev.target.closest(".menu")) state.menu = null;
  var res = Actions[name](el.getAttribute("data-arg"), el, ev);
  if (res !== false) render();
});
document.addEventListener("keydown", function (ev) {
  if (ev.key === "Escape") {
    if (state.menu) { state.menu = null; render(); return; }
    if (state.dialog) { state.dialog = null; render(); return; }
    if (state.sheet) { state.sheet = false; render(); return; }
  }
  if ((ev.metaKey || ev.ctrlKey) && ev.key.toLowerCase() === "k") { ev.preventDefault(); state.dialog = { name: "palette" }; render(); return; }
  if (state.menu && (ev.key === "ArrowDown" || ev.key === "ArrowUp")) {
    var items = Array.prototype.slice.call(document.querySelectorAll(".menu .mi"));
    var i = items.indexOf(document.activeElement);
    var next = items[(i + (ev.key === "ArrowDown" ? 1 : items.length - 1)) % items.length];
    if (next) next.focus();
    ev.preventDefault();
    return;
  }
  if (typeof onKey === "function") onKey(ev);
});
window.addEventListener("hashchange", function () { parseHash(); state.sheet = false; state.menu = null; render(); });
window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", function () { render(); });
function boot() { parseHash(); render(); }
