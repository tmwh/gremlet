// A team without a template, a template's versions and child entries, the project's tree, changing who a team
// reports to, and archiving a team.
function isMember() { return state.q.as === "member"; }

// ---- templates: versions, sources, child entries ----
// A version never changes once published. A child entry pins one version of another template.
var OWN_TREE = { id: "ours", name: "Our organization", builtin: false, lead: "Sprocket", roles: "Management with our development and writing teams", desc: "Product organization as Gremlet HQ runs it: writing teams work in a project of their own. Saved as a copy by Mira.", root: "mgmt",
  children: [{ tpl: "dev", min: 1, max: 3, v: 1, project: "in the parent’s project" }, { tpl: "writing", min: 0, max: 2, v: 1, project: "in a project of its own, “Launch”" }] };
var TPL_MORE = {
  org: { v: 1, source: "Built in", versions: [[1, "Comes with Gremlet", "Hired as Management and the 4 teams under it"]] },
  mgmt: { v: 1, source: "Built in", versions: [[1, "Comes with Gremlet", "Pinned by Product organization, version 1, and Our organization, version 3"]] },
  dev: { v: 2, source: "Built in", versions: [[2, "Comes with Gremlet since 0.3", "Hired as Core team 2. Pinned by Product organization, version 1"], [1, "Comes with Gremlet", "Hired as Core team and Web team. Pinned by Our organization, version 3"]] },
  writing: { v: 1, source: "Yours", versions: [[1, "Published on 24 November by saving Launch team", "Hired as Docs team, now dismissed. Pinned by Product organization, version 1, and Our organization, version 3"]] },
  ours: { v: 3, source: "Yours", versions: [[3, "Published on Monday", "Not hired yet"], [2, "Published on 26 November", "Not hired"], [1, "Published on 25 November as a copy of Product organization", "Not hired"]] },
};
var TPL_HARNESS = { mgmt: "Claude Code", dev: "oh-my-pi", writing: "Claude Code" };
var TPL_RULES = { mgmt: ["planning", "review-before-merge", "weekly-report"], dev: ["rust-errors", "commit-messages", "tests-first", "review-checklist"], writing: ["house-style", "sources"] };
function allTemplates() { return DATA.templates.concat([OWN_TREE]); }
function tplGet(id) { return allTemplates().filter(function (x) { return x.id === id; })[0] || DATA.templates[0]; }
function tplSlug(name) { return name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, ""); }
function tplTeam(x) { return x.name + (x.children ? "" : " team"); }

function TemplateTree2(x, edit) {
  var root = tplGet(x.root || x.id);
  var h = '<div class="tt"><div class="tt-row">' + gremlinAv(root.lead, 28) + '<span class="col"><b style="font-weight:600">' + root.name + ' team</b><span class="muted trunc" style="font-size:12px">' + root.roles + (x.children ? " · version " + TPL_MORE[root.id].v : "") + '</span></span><span class="chip line">1</span></div>';
  (x.children || []).forEach(function (c, n) {
    var t = tplGet(c.tpl), cur = TPL_MORE[t.id].v, v = c.v || cur;
    if (edit) {
      h += '<div class="tt-row sub ed">' + gremlinAv(t.lead, 28) + '<span class="col" style="gap:6px"><b style="font-weight:600">' + t.name + ' team</b><span class="row tt-ed"><label>Version <select class="select" aria-label="Version of ' + t.name + '">' + [cur, cur - 1].filter(function (k) { return k > 0; }).map(function (k) { return "<option" + (k === v ? " selected" : "") + ">" + k + (k === cur ? " · current" : "") + "</option>"; }).join("") + '</select></label><label>At the start <input class="input num" value="' + c.min + '" aria-label="' + t.name + ' teams at the start"></label><label>Up to <input class="input num" value="' + (n === 1 ? 2 : c.max) + '" aria-label="Most ' + t.name + ' teams"></label><label>Works <select class="select" aria-label="Project of ' + t.name + ' teams"><option' + (c.project && c.project.indexOf("own") >= 0 ? "" : " selected") + '>in the parent’s project</option><option' + (c.project && c.project.indexOf("own") >= 0 ? " selected" : "") + ">in a project of its own</option></select></label></span></span>" + '<button class="btn btn-ghost btn-sm"' + act("toast", t.name + " is removed from the tree when you publish") + ">Remove</button></div>";
    } else {
      h += '<div class="tt-row sub">' + gremlinAv(t.lead, 28) + '<span class="col"><b style="font-weight:600">' + t.name + ' team</b><span class="muted" style="font-size:12px">version ' + v + (v < cur ? ' · <span style="color:var(--status-needs-you)">version ' + cur + " exists</span>" : "") + " · " + (c.project || "in the parent’s project") + '</span></span><span class="chip line">' + c.min + " at the start · up to " + c.max + "</span></div>";
    }
  });
  if (edit) {
    h += '<div class="tt-row sub ed">' + '<span class="person" style="--s:28px">' + icon("plus", "sm") + '</span><span class="col" style="gap:6px"><b style="font-weight:600">Add a team under it</b><span class="row tt-ed"><label>Template <select class="select" aria-label="Template to add"><option>Development · version 2</option><option>Writing · version 1</option><option>Management · version 1</option><option' + (tplBad() ? " selected" : "") + '>Our organization · version 3</option></select></label><label>At the start <input class="input num" value="' + (tplBad() ? 2 : 0) + '" aria-label="Teams at the start"></label><label>Up to <input class="input num" value="1" aria-label="Most teams"></label></span></span><button class="btn btn-outline btn-sm"' + (tplBad() ? " disabled" : act("toast", "Added to the changes. Nothing is published yet.")) + ">Add</button></div>";
  }
  return h + "</div>";
}
function tplBad() { return state.tplBad != null ? state.tplBad : state.q.bad === "1"; }
function TemplateNode(x) {
  var root = tplGet(x.root || x.id), crew = CREW[root.id] || [], acc = root.access || (root.id === "mgmt" ? "read" : "write");
  var manages = !!x.children;
  return '<dl class="facts"><dt>For</dt><dd>' + root.desc + "</dd><dt>Harness</dt><dd>" + TPL_HARNESS[root.id] + ". Every agent of the team runs on it.</dd><dt>Agents</dt><dd>" + crew.map(function (a, n) { return '<span class="row" style="gap:6px">' + gremlinAv(n ? a[0] : root.lead, 18) + "<span>" + (n ? "" : "<b style=\"font-weight:600\">" + root.lead + "</b> · ") + a[0] + ' <span class="muted">· ' + a[1] + " · " + a[2] + "</span></span></span>"; }).join("") + "</dd><dt>Repository</dt><dd>" + ACCESS[acc][0] + ". " + ACCESS[acc][1] + "</dd><dt>May do</dt><dd>" + (manages ? "Hires the teams under it, inside their ranges. " : "Does not hire: it lists no teams under it. ") + "Asks before it merges, publishes, sends, deploys or deletes.</dd><dt>Rules it owns</dt><dd>" + TPL_RULES[root.id].map(function (r) { return '<span class="mono" style="font-size:12px">' + r + "</span>"; }).join(", ") + "</dd><dt>Never in it</dt><dd>Secrets, memory, issues and sessions, a worker, a budget, who pays. Routines are not part of a template in this release.</dd></dl>" +
    (manages ? '<p class="faint" style="font-size:12px">This is ' + root.name + ", the managing team. " + x.children.map(function (c) { return tplGet(c.tpl).name; }).join(" and ") + " are templates of their own: choose one in the list to see what is in it.</p>" : "");
}
function TemplatesPage() {
  var sel = tplGet(state.tplSel || state.q.tpl || "org"), m = TPL_MORE[sel.id], own = !sel.builtin, tree = !!sel.children;
  var edit = own && tree && (state.tplEdit != null ? state.tplEdit === sel.id : state.q.edit === "1");
  var usedAs = sel.id === "org" ? ["Management and the 4 teams under it"] : sel.id === "ours" ? [] : templateUses(sel.name).map(function (id) { return team(id).name + " in " + DATA.projects[team(id).project].name; });
  var list = allTemplates().map(function (x) {
    return '<button class="pick tight" aria-pressed="' + (sel.id === x.id) + '"' + act("tpl-sel", x.id) + ">" + gremlinAv(x.lead, 28) + '<span class="col"><b style="font-weight:600">' + tplTeam(x) + '</b><small class="trunc">' + x.roles + '</small></span><span class="col" style="align-items:flex-end;gap:2px">' + (x.children ? '<span class="chip line">Tree</span>' : '<span class="faint" style="font-size:12px">' + TPL_MORE[x.id].source + "</span>") + '<span class="faint" style="font-size:11.5px">version ' + TPL_MORE[x.id].v + "</span></span></button>";
  }).join("");
  var arch = state.tplBack ? "" : '<div class="sec-h" style="margin:8px 0 0">Archived</div><div class="pick tight" style="opacity:.75">' + gremlinAv("Beaker", 28, { mood: "asleep" }) + '<span class="col"><b style="font-weight:600">Research team</b><small>Archived on 20 November by Mira Kovač. Not offered when hiring.</small></span><button class="btn btn-ghost btn-sm"' + (isMember() ? " disabled" : act("tpl-back")) + ">Bring back</button></div>";
  var bar = edit ? (tplBad() ? '<div class="col" style="gap:4px"><div class="lim over">' + icon("alert", "sm") + "<span><b>A template cannot be under itself.</b> Our organization would hire Our organization, without end.</span><span></span></div>" + '<div class="lim over">' + icon("alert", "sm") + "<span><b>Up to is lower than at the start.</b> 2 teams stand from the start, so up to must be 2 or more.</span><span></span></div></div>" : "") +
    '<div class="callout">' + icon("history") + '<span class="grow"><b>2 changes are not published.</b> Writing teams go up to 2, and Development is pinned at version 1. Publishing makes version ' + (m.v + 1) + " of " + sel.name + ". Teams already hired keep the version they were hired from.</span></div>" +
    '<div class="row" style="gap:8px;flex-wrap:wrap"><button class="btn btn-ghost btn-sm"' + act("tpl-bad") + ">" + (tplBad() ? "Show entries that publish" : "Show an entry that is refused") + '</button><span class="grow"></span><button class="btn btn-ghost btn-sm"' + act("tpl-edit", "") + '>Discard</button><button class="btn btn-primary btn-sm"' + (tplBad() ? " disabled" : act("tpl-publish", sel.name + ", version " + (m.v + 1) + ", is published and is the one hired from now on")) + ">Publish version " + (m.v + 1) + "</button></div>" :
    tree ? (own ? (isMember() ? "" : '<div class="row"><button class="btn btn-outline btn-sm"' + act("tpl-edit", sel.id) + ">" + icon("edit", "sm") + "Change the tree</button></div>") : '<p class="faint" style="font-size:12px">Built in, so it cannot be changed here. ' + (isMember() ? "" : '<button class="link"' + act("toast", "Saved as “Copy of " + sel.name + "”, version 1. Change its tree there.") + ">Save a copy to change it</button>") + "</p>") : "";
  var acts = '<button class="btn btn-ghost btn-sm"' + act("dialog", "export-template") + ' data-arg2="' + sel.id + '">Export</button>' + (isMember() ? "" : '<button class="btn btn-primary btn-sm"' + act("hire-from", sel.id === "ours" ? "org" : sel.id) + '>Hire…</button><button class="btn btn-ghost btn-sm btn-icon" title="More"' + act("tpl-menu", sel.id) + ">" + icon("more") + '<span class="sr">More actions for ' + sel.name + "</span></button>");
  return '<h2 class="h2">Team templates</h2><p class="lead">A template is a team without a project, or a tree of them: a managing team with the kinds of team it has under it and how many of each. Hiring puts a template somewhere in the organization. What is hired is a copy.</p><div class="hire-cols tpl-cols"><div class="col" style="gap:6px">' + list +
    (isMember() ? "" : '<button class="btn btn-ghost btn-sm" style="align-self:flex-start"' + act("dialog", "import") + ">" + icon("file", "sm") + "Import a template file</button>") + arch + "</div>" +
    '<div class="block"><div class="block-h" style="flex-wrap:wrap"><h3 class="grow">' + tplTeam(sel) + ' <span class="faint" style="font-weight:400">· version ' + m.v + "</span></h3>" + acts + '</div><div class="block-b col" style="gap:12px"><p class="muted" style="font-size:12.5px">' + sel.desc + "</p>" +
    '<div class="sec-h" style="margin:0">' + (tree ? "The tree it hires" : "It hires one team") + "</div>" + TemplateTree2(sel, edit) +
    (tree && !edit ? '<p class="muted" style="font-size:12.5px">Each line under the managing team is another template, taken at one version, with a range: how many teams stand from the start, and how many the managing team may reach by hiring on demand. A newer version of that template is used only when the tree is published again with it.</p>' : "") + bar +
    (tree && !edit ? '<p class="faint" style="font-size:12px">A tree is changed here one level deep. Deeper trees come as a file until their editor arrives.</p>' : "") +
    '<div class="sec-h" style="margin:0">In it</div>' + TemplateNode(sel) +
    '<div class="sec-h" style="margin:0">Versions</div><dl class="facts">' + m.versions.map(function (v) { return "<dt>Version " + v[0] + "</dt><dd>" + (v[0] === m.v ? '<span class="chip line">Current</span> ' : "") + v[1] + '. <span class="muted">' + v[2] + ".</span></dd>"; }).join("") + '</dl><p class="faint" style="font-size:12px">A version never changes. Hiring takes the current one; older versions stay because teams and trees were made from them.</p>' +
    '<p class="faint" style="font-size:12px">' + (usedAs.length ? "Hired as " + usedAs.join(", ") + "." : "Not hired yet.") + "</p></div></div></div>" +
    '<div class="callout">' + icon("book") + "<span><b>To make a template, save a team as one.</b> Open a team's settings and choose “Save as a template”. A later version of a template does not reach the teams already hired from it.</span></div>";
}
Actions["tpl-edit"] = function (id) { state.tplEdit = id; state.tplBad = false; };
Actions["tpl-bad"] = function () { state.tplBad = !tplBad(); };
Actions["tpl-back"] = function () { state.tplBack = true; toast("Research team is back in the list of templates"); };
Actions["tpl-publish"] = function (text) { state.tplEdit = ""; toast(text); };
Actions["tpl-menu"] = function (id, el) {
  var x = tplGet(id);
  openMenu(el, x.builtin ? [{ label: "Save a copy", sub: "Built-in templates cannot be changed or archived", icon: "copy", act: "toast", arg: "Saved as “Copy of " + x.name + "”, version 1" }] : [{ label: "Save a copy", icon: "copy", act: "toast", arg: "Saved as “Copy of " + x.name + "”, version 1" }, "-", { label: "Archive…", sub: "It leaves the list of templates to hire", icon: "x", act: "open-dlg", arg: "archive-template|" + id }]);
  return false;
};
Actions["open-dlg"] = function (a) { var p = a.split("|"); state.dialog = { name: p[0], arg: p[1] }; state.confirming = null; };

function limRow(ic, html) { return '<div class="lim">' + icon(ic, "sm") + "<span>" + html + "</span><span></span></div>"; }
Dialogs["save-template"] = function (arg) {
  var t = team(arg) || team("core"), from = t.template === "Product organization" ? "Management" : t.template, below = kids(t.id).length;
  var fresh = !from || (state.saveNew != null ? state.saveNew : state.q.kind === "new"), next = from ? (TPL_MORE[{ Management: "mgmt", Development: "dev", Writing: "writing" }[from]] || { v: 1 }).v + 1 : 1;
  var taken = fresh && state.q.err === "slug";
  var pick = function (on, kind, title, sub) { return '<button class="pick tight" style="grid-template-columns:minmax(0,1fr)" aria-pressed="' + on + '"' + act("save-kind", kind) + '><span class="col"><b style="font-weight:600">' + title + "</b><small>" + sub + "</small></span></button>"; };
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="st-h"><div class="dlg-h"><h2 id="st-h">Save ' + esc(t.name) + ' as a template</h2><span class="grow"></span><button class="btn btn-ghost btn-icon" autofocus aria-label="Close"' + act("close-dialog", "force") + ">" + icon("x") + '</button></div><div class="dlg-b col" style="gap:12px">' +
    (from ? '<div class="col" style="gap:6px">' + pick(!fresh, "", "A new version of " + from, "Version " + next + ". It becomes the one hired from now on. Teams already hired from " + from + " keep the version they have.") + pick(fresh, "new", "A new template", "Its own name, starting at version 1. " + from + " stays as it is.") + "</div>" : '<p class="muted" style="font-size:12.5px">' + esc(t.name) + " was hired without a template, so this makes a new one.</p>") +
    (fresh ? '<div class="form"><label for="st-name">Name</label><div><input id="st-name" class="input" value="' + esc(t.name) + '"' + (taken ? ' aria-invalid="true"' : "") + ">" + (taken ? '<div class="err" role="alert">' + icon("alert", "sm") + "<span>A template is already known as <span class=\"mono\">" + tplSlug(t.name) + "</span>. Choose another name.</span></div>" : '<p class="help">In files and in trees it is known as <span class="mono">' + tplSlug(t.name) + "</span>.</p>") + "</div></div>" : "") +
    '<div class="col" style="gap:2px"><div class="sec-h" style="margin:0">What goes in</div>' + limRow("check", esc(t.lead) + " and " + (t.roster.length - 1) + " subagents, with their names, roles, models and effort") + limRow("check", "The harness, " + esc(t.harness) + ", and the disciplines the team works in") + limRow("check", "The team’s instructions and the " + (TPL_RULES[{ Management: "mgmt", Development: "dev", Writing: "writing" }[from]] || ["a"]).length + " rules it owns") + (DATA.projects[t.project].repo ? limRow("check", "Its repository access: " + (access(t.id) || "write")) : "") + (t.staffing ? limRow("check", "That it may hire. The child entries of " + from + " and their ranges stay as they are") : "") + "</div>" +
    '<div class="col" style="gap:2px"><div class="sec-h" style="margin:0">What stays out</div>' + limRow("x", "Secrets and logins") + limRow("x", "Memory, issues, conversations and sessions") + limRow("x", "Its worker, its budget and who is responsible for it") + (below ? limRow("x", "The " + below + " teams under " + esc(t.name) + ". A tree lists templates, not teams: add them as child entries on the template.") : "") + "</div>" +
    '</div><div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><span class="grow"></span><button class="btn btn-primary"' + (taken ? " disabled" : act("save-done", fresh ? "“" + t.name + "” is a template at version 1. Hire it into any project." : from + ", version " + next + ", is published. Teams already hired keep theirs.")) + ">" + (fresh ? "Save as a new template" : "Save as " + from + ", version " + next) + "</button></div></div>";
};
Actions["save-kind"] = function (k) { state.saveNew = k === "new"; };
Actions["save-done"] = function (text) { state.dialog = null; state.saveNew = null; toast(text); };

Dialogs["export-template"] = function (arg) {
  var t = team(arg), x = t ? null : tplGet(arg || "org");
  var name = t ? t.name : tplTeam(x);
  var packs = t ? [name + ", as it is now"] : [x.name + ", version " + TPL_MORE[x.id].v].concat(x.children ? [tplGet(x.root).name + ", version " + TPL_MORE[x.root].v].concat(x.children.map(function (c) { return tplGet(c.tpl).name + ", version " + (c.v || TPL_MORE[c.tpl].v); })) : []);
  var file = tplSlug(t ? t.name : x.name) + ".gremlet-template";
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="ex-h"><div class="dlg-h"><h2 id="ex-h">Export ' + esc(name) + '</h2><span class="grow"></span><button class="btn btn-ghost btn-icon" autofocus aria-label="Close"' + act("close-dialog", "force") + ">" + icon("x") + '</button></div><div class="dlg-b col" style="gap:12px"><p class="muted" style="font-size:12.5px">One file that another Gremlet can import as it is' + (packs.length > 1 ? ": this template and every template it refers to, each at the version the tree pins." : ".") + '</p>' +
    '<div class="col" style="gap:2px"><div class="sec-h" style="margin:0">In the file</div>' + packs.map(function (p) { return limRow("check", esc(p)); }).join("") + limRow("check", "The rules " + (packs.length > 1 ? "these templates own" : "it owns") + ", as files") + limRow("check", "The names of the secrets it will ask for") + "</div>" +
    '<div class="col" style="gap:2px"><div class="sec-h" style="margin:0">Never in the file</div>' + limRow("x", "The value of any secret") + limRow("x", "Accounts, logins and members") + limRow("x", "Memory, issues and sessions") + "</div>" +
    '<span class="chip line" style="align-self:flex-start">' + icon("file", "sm") + '<span class="mono">' + file + "</span></span>" +
    '</div><div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><span class="grow"></span><button class="btn btn-primary"' + act("save-done", file + " is saved to your downloads") + ">Export</button></div></div>";
};
Dialogs["archive-template"] = function (arg) {
  var x = tplGet(arg || "writing"), pinned = x.id === "writing" || x.id === "dev" || x.id === "mgmt";
  return '<div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="at-h"><div class="dlg-h"><h2 id="at-h">Archive ' + esc(tplTeam(x)) + '?</h2></div><div class="dlg-b col" style="gap:4px">' + limRow("check", esc(x.name) + " leaves the list of templates to hire.") + limRow("check", "Teams hired from it keep working as they are.") + (pinned ? limRow("check", "Product organization and Our organization pin one of its versions. They keep hiring that version.") : limRow("check", "No tree uses it.")) + limRow("history", "It can be brought back from Archived in the list.") +
    '</div><div class="dlg-f"><button class="btn btn-ghost" autofocus' + act("close-dialog", "force") + '>Cancel</button><span class="grow"></span><button class="btn btn-outline" style="color:var(--destructive)"' + act("save-done", x.name + " is archived. Bring it back from Archived.") + ">Archive " + esc(x.name) + "</button></div></div>";
};

// ---- import: what the dialog says after Add, and a file that cannot be read ----
function ImportOther(kind) {
  var head = function (title, file) { return '<div class="dlg-h"><h2 id="im-h">' + title + '</h2><span class="grow"></span><span class="chip line">' + icon("file", "sm") + file + '</span><button class="btn btn-ghost btn-icon" autofocus aria-label="Close"' + act("close-dialog", "force") + ">" + icon("x") + "</button></div>"; };
  var b, f;
  if (kind === "done") {
    b = head("Templates added", "support-desk.gremlet-template") + '<div class="dlg-b col" style="gap:10px"><div class="callout">' + icon("check") + "<span><b>Added Support desk, version 4, and Triage, version 2.</b> Development, version 2, was already here and was not changed.</span></div>" + '<p class="muted" style="font-size:12.5px">Nothing was hired. The templates are in Team templates, marked Imported. Hiring from one shows first everything it creates, with the defaults Gremlet applies.</p></div>';
    f = '<button class="btn btn-ghost"' + act("close-dialog", "force") + '>Close</button><span class="grow"></span><button class="btn btn-outline"' + act("import-done", "hire") + '>Hire…</button><button class="btn btn-primary"' + act("close-dialog", "force") + ">Open Support desk</button>";
  } else if (kind === "changed") {
    b = head("Import a template", "support-desk.gremlet-template") + '<div class="dlg-b col" style="gap:10px"><div class="callout bad">' + icon("alert") + "<span><b>Something changed here since this preview.</b> Development now has version 3, published a minute ago by Tomás Herrera. Nothing was added, because what would be added is no longer what you were shown.</span></div>" + '<p class="muted" style="font-size:12.5px">Preview the file again to see what it brings now.</p></div>';
    f = '<button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><span class="grow"></span><button class="btn btn-primary"' + act("import-reset") + ">Preview again</button>";
  } else if (kind === "reading") {
    b = head("Import a template", "support-desk.gremlet-template") + '<div class="dlg-b col" style="gap:10px"><div class="skel" style="height:14px;width:60%"></div><div class="skel" style="height:80px"></div><p class="muted" style="font-size:12.5px">Reading the file and working out what it brings. Nothing is created.</p></div>';
    f = '<button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><span class="grow"></span><button class="btn btn-primary" disabled>Add templates</button>';
  } else {
    b = head("Import a template", "notes-backup.zip") + '<div class="dlg-b col" style="gap:10px"><div class="callout bad">' + icon("alert") + "<span><b>This is not a template file.</b> A template file ends in <span class=\"mono\">.gremlet-template</span> and is made by Export in Team templates. Nothing was created.</span></div>" + '<p class="muted" style="font-size:12.5px">A damaged file says “This file is damaged and cannot be read”, and a file from a newer Gremlet says “This file was made by a newer Gremlet. Update this one to import it.”</p></div>';
    f = '<button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><span class="grow"></span><button class="btn btn-primary"' + act("import-reset") + ">Choose another file</button>";
  }
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="im-h">' + b + '<div class="dlg-f" style="flex-wrap:wrap">' + f + "</div></div>";
}
Actions["import-reset"] = function () { state.importDone = null; delete state.q.imp; };
(function () { var open = Actions.dialog; Actions.dialog = function (name, el) { if (name === "import") { state.importDone = null; delete state.q.imp; } return open(name, el); }; })();

// ---- hiring without a template ----
function BlankPick(tpl) {
  return '<button class="pick tight" aria-pressed="' + (tpl === "blank") + '"' + (tpl === "blank" ? " autofocus" : "") + act("hire-tpl", "blank") + '><span class="person" style="--s:28px">' + icon("plus", "sm") + '</span><span class="col"><b style="font-weight:600">Blank team</b><small>No template. One agent, its lead.</small></span><span></span></button>';
}
function BlankHires(pr, bossName) {
  return '<div class="tt"><div class="tt-row">' + gremlinAv("Bolt", 28) + '<span class="col"><b style="font-weight:600">A new team</b><span class="muted" style="font-size:12px">Its lead, and nobody else yet</span></span><span class="chip line">1</span></div></div><p class="muted" style="font-size:12.5px">One team with one agent, in ' + esc(pr.name) + ", reporting to " + bossName + ". You name the team, choose its harness and name its lead. Nothing else is created; add subagents in its roster afterwards.</p>";
}
function BlankSetup(pk, pr, boss) {
  var v = state.q.blank || "", omp = v === "omp", harness = omp ? "oh-my-pi" : v === "noworker" ? "Codex CLI" : "Claude Code", more = state.blankMore;
  var models = { "Claude Code": ["Opus 5.5", "Sonnet 5.5", "Haiku 5.5"], "Codex CLI": ["GPT-6.2 Sol", "GPT-6 Luna"], "oh-my-pi": ["openai-codex / GPT-6.2 Sol", "anthropic / Opus 5.5", "anthropic / Sonnet 5.5"] }[harness];
  var busy = v === "sending";
  return '<div class="form"' + (busy ? ' aria-busy="true" style="opacity:.6;pointer-events:none"' : "") + '><label for="b-name">Name</label><div><input id="b-name" class="input" value="Tools team"' + (v === "taken" ? ' aria-invalid="true"' : "") + ">" + (v === "taken" ? '<div class="err" role="alert">' + icon("alert", "sm") + "A team of this project already has this name.</div>" : "") + "</div>" +
    '<label for="b-purpose">What it is for</label><div><textarea id="b-purpose" class="input" rows="2" style="height:auto;min-height:54px;padding-top:6px;padding-bottom:6px">Keeps the build scripts and CI of the other teams working.</textarea><p class="help">The lead reads this at the start of every run.</p></div>' +
    '<label for="b-harness">Harness</label><div><select id="b-harness" class="select">' + ["Claude Code", "Codex CLI", "oh-my-pi"].map(function (h) { return "<option" + (h === harness ? " selected" : "") + ">" + h + "</option>"; }).join("") + '</select><p class="help">Every agent of the team runs on it. ' + (v === "noworker" ? "" : "atlas and mira-mbp have " + harness + ".") + "</p></div>" +
    HireAccessRow(pr, { access: "write" }).replace("The template says write. ", "A blank team starts with write. ") +
    '<label for="b-lead">Lead</label><div><div class="row" style="gap:8px">' + gremlinAv("Bolt", 28) + '<input id="b-lead" class="input" value="Bolt" aria-label="Name of the lead"><button class="btn btn-ghost btn-sm"' + act("toast", "Another gremlin, another name") + '>Re-roll</button></div><p class="help">The team’s main agent. It takes every issue the team is given.</p></div>' +
    '<label for="b-model">Model</label><div><select id="b-model" class="select">' + models.map(function (m) { return "<option>" + m + "</option>"; }).join("") + '</select><p class="help">From what ' + harness + " offers with the credential the team will run on." + (omp ? " For oh-my-pi a model is written as provider / model." : "") + "</p>" + (omp ? '<div class="callout warn" style="margin-top:6px">' + icon("st-needs") + "<span><b>mira-mbp’s oh-my-pi login is Anthropic.</b> A model of another provider runs on the organization’s key for that provider, or waits. Gremlet HQ has no OpenAI key for oh-my-pi. <a class=\"link\" href=\"" + href("settings/api-keys") + '">Set the key</a> · <a class="link" href="' + href("worker/mira-mbp") + '">Change provider</a></span></div>' : "") + "</div>" +
    '<label for="b-effort">Effort</label><div><select id="b-effort" class="select"><option>The harness’s own</option><option>low</option><option>medium</option><option selected>high</option></select></div>' +
    (more ? '<label for="b-worker">Runs on</label><div><select id="b-worker" class="select"><option>Pool: ' + pr.pool + " · " + esc(pr.name) + '’s default</option><option>atlas · server · 4 of 8 slots free</option><option>mira-mbp · your laptop</option></select></div><label for="b-resp">Responsible</label><div><select id="b-resp" class="select"><option>Mira Kovač (you)</option><option>Tomás Herrera</option></select><p class="help">Usage is counted against this person unless an issue has another responsible member.</p></div><label for="b-budget">Budget</label><div class="row"><input id="b-budget" class="input" style="width:90px" value="" placeholder="none"><span class="muted">hours of run time a week, inside ' + esc(pr.name) + "’s</span></div>" : "") + "</div>" +
    (more ? "" : '<p class="muted" style="font-size:12.5px">Reports to ' + (boss ? esc(team(boss).name) : "you") + " · runs on " + esc(pr.name) + "’s default pool, " + pr.pool + ' · you are responsible for it · no budget of its own. <button class="link"' + act("blank-more") + ">Change</button></p>") +
    (v === "noworker" ? '<div class="callout warn">' + icon("st-needs") + '<span><b>No worker in the pool has a credential for Codex CLI.</b> The team can be hired now, but it cannot run until a worker is signed in to Codex CLI or the organization has a key for it. <button class="link"' + act("dialog", "signin") + ' data-arg2="Codex CLI|atlas">Sign atlas in</button> · <a class="link" href="' + href("settings/api-keys") + '">Set the key</a></span></div>' : "") +
    (v === "refused" ? '<div class="callout bad" role="alert">' + icon("alert") + "<span><b>Gremlet did not hire the team.</b> The project is archived. Nothing was created; what you entered is kept.</span></div>" : "");
}
function BlankHireButton() {
  var v = state.q.blank || "";
  return '<button class="btn btn-primary"' + (v === "taken" || v === "sending" ? " disabled" : act("blank-done")) + ">" + (v === "sending" ? "Hiring…" : "Hire Tools team") + "</button>";
}
Actions["blank-more"] = function () { state.blankMore = true; };
Actions["blank-done"] = function () { state.dialog = null; state.hireStep = 1; state.hireTpl = null; state.blankMore = false; toast("Tools team is hired. Write to it and its first issue opens."); };

// ---- the project's tree ----
DATA.projects.GRM.archived = [{ name: "Infra team", lead: "Girder", when: "Monday", by: "Mira Kovač", did: "GRM-101 and GRM-109" }];
function ptBranch(id, k, set) {
  var t = team(id), st = teamState(id), foreign = t.project !== k, shown = !!(state.ptOpen || {})[id], shut = !!(state.ptShut || {})[id];
  var open = DATA.issues.filter(function (i) { return i.team === id && i.status !== "done" && i.status !== "backlog"; }), cur = open[0];
  var ks = kids(id).filter(function (c) { return set.indexOf(c) >= 0; });
  var marks = (foreign ? '<span class="chip">' + projIcon(DATA.projects[t.project], "sm") + "in " + esc(DATA.projects[t.project].name) + "</span>" : "") + (t.staffing ? '<span class="chip line">' + icon("bolt", "sm") + "Hires</span>" : "") + (t.onDemand ? '<span class="chip line">' + icon("bolt", "sm") + "On demand</span>" : "") + (foreign ? "" : AccessChip(id));
  var row = '<div class="pt-row' + (foreign ? " dim" : "") + '">' +
    (foreign ? "<span></span>" : '<button class="btn btn-ghost btn-icon btn-sm pt-tog" aria-expanded="' + shown + '" title="' + (shown ? "Hide" : "Show") + " the agents of " + esc(t.name) + '"' + act("pt-open", id) + ">" + icon(shown ? "down" : "right", "sm") + '<span class="sr">Agents of ' + esc(t.name) + "</span></button>") +
    '<a class="pt-main" href="' + href("team/" + id) + '">' + teamAv(id, 32, st[0] === "paused" ? "asleep" : null) + '<span class="col"><span class="row" style="gap:6px;flex-wrap:wrap"><b style="font-weight:600">' + esc(t.name) + '</b><span class="faint" style="font-size:12px">' + esc(t.harness) + "</span>" + marks + '</span><span class="t2">' + statusIcon(st[0]) + '<span class="trunc">' + esc(st[1]) + "</span></span>" +
    (foreign ? "" : cur ? '<span class="t2"><span class="key">' + cur.key + '</span><span class="trunc">' + esc(cur.title) + "</span>" + (open.length > 1 ? '<span class="faint">+' + (open.length - 1) + "</span>" : "") + "</span>" : '<span class="t2 faint">No open issue</span>') + "</span></a>" +
    '<span class="row only-desk" style="gap:3px">' + t.roster.map(function (a) { return gremlinAv(a.name, 18); }).join("") + "</span>" +
    (foreign || isMember() ? "<span></span>" : '<button class="btn btn-ghost btn-icon btn-sm" title="Actions for ' + esc(t.name) + '"' + act("team-menu", id) + ">" + icon("more") + '<span class="sr">Actions for ' + esc(t.name) + "</span></button>") + "</div>";
  if (shown) row += '<div class="pt-agents">' + t.roster.map(function (a, n) { return '<div class="row" style="gap:8px;flex-wrap:wrap">' + gremlinAv(a.name, 20) + '<b style="font-weight:600">' + esc(a.name) + '</b><span class="muted">' + esc(a.role) + '</span><span class="faint" style="font-size:12px">' + esc(a.model) + " · " + esc(a.effort) + "</span>" + (a.name === "Snag" ? '<span class="chip line">Reads only</span>' : "") + "</div>"; }).join("") + (t.roster.length === 1 ? '<span class="faint" style="font-size:12px">Only its lead. Add subagents in the roster.</span>' : "") + '<a class="link" style="font-size:12.5px" href="' + href("team/" + id + "/roster") + '">Open the roster</a></div>';
  if (ks.length) {
    var all = subtree(id).filter(function (c) { return set.indexOf(c) >= 0; }), roll = all.length + (all.length === 1 ? " team" : " teams");
    if (shut) {
      var needs = all.filter(function (c) { return teamState(c)[0] === "needs"; }).length, n = DATA.issues.filter(function (i) { return all.indexOf(i.team) >= 0 && i.status !== "done"; }).length;
      roll += (needs ? " · " + needs + (needs === 1 ? " needs you" : " need you") : "") + " · " + n + " open issues";
    }
    row += '<div class="pt-kids"><button class="pt-fold" aria-expanded="' + !shut + '"' + act("pt-fold", id) + ">" + icon(shut ? "right" : "down", "sm") + roll + "</button>" + (shut ? "" : ks.map(function (c) { return ptBranch(c, k, set); }).join("")) + "</div>";
  }
  return '<div class="pt-node">' + row + "</div>";
}
function ProjectTree(k) {
  var ids = state.q.tree === "empty" ? [] : projectTeams(k), set = ids.slice();
  ids.forEach(function (id) { var p = team(id).parent; while (p) { if (set.indexOf(p) < 0) set.push(p); p = team(p).parent; } });
  if (!ids.length) return '<div class="callout">' + icon("st-idle") + "<span><b>No teams yet.</b> Issues in this project wait until a team is hired into it." + (isMember() ? " Ask an owner or admin to hire one." : "") + "</span></div>";
  var roots = orgRoots().filter(function (id) { return set.indexOf(id) >= 0; });
  return '<div class="pt">' + roots.map(function (id) {
    var m = person(team(id).responsible);
    return '<div class="pt-person">' + personAv(team(id).responsible, 32) + '<span class="col"><b style="font-weight:600">' + esc(m.name) + '</b><span class="t2">' + esc(team(id).name) + " reports to " + (team(id).responsible === "mira" ? "you" : "them") + "</span></span></div>" + '<div class="pt-kids">' + ptBranch(id, k, set) + "</div>";
  }).join("") + "</div>";
}
function ProjectTeams(k) {
  var p = DATA.projects[k];
  var gone = (p.dismissed || []).map(function (d) {
    return '<div class="setrow" style="grid-template-columns:36px minmax(0,1fr) auto">' + gremlinAv(d.lead, 36, { mood: "asleep" }) + '<span class="col"><b style="font-weight:600">' + d.name + ' <span class="muted" style="font-weight:400">· ' + d.template + ' template</span></b><span class="muted" style="font-size:12.5px">Hired on demand on ' + d.hired + ", dismissed on " + d.when + " after a day with no open issue. It finished " + d.did + '; their conversations and sessions are kept.</span></span><button class="btn btn-outline btn-sm"' + (isMember() ? " disabled" : act("dialog", "hire-one") + ' data-arg2="mgmt|writing|revive"') + ">Hire again</button></div>";
  }).join("");
  var arch = (p.archived || []).map(function (d) {
    return '<div class="setrow" style="grid-template-columns:36px minmax(0,1fr)">' + gremlinAv(d.lead, 36, { mood: "asleep" }) + '<span class="col"><b style="font-weight:600">' + d.name + '</b><span class="muted" style="font-size:12.5px">Archived on ' + d.when + " by " + d.by + ". It finished " + d.did + "; its issues, conversations and sessions are kept and can be read. An archived team takes no work and is not brought back.</span></span></div>";
  }).join("");
  var none = state.q.tree === "empty";
  return '<div class="page"><div class="page-in stack-v" style="gap:16px;max-width:860px">' + (none ? "" : StaffingNote(k)) + '<p class="lead">' + (p.repo ? "Teams hired into " + esc(p.name) + ". Each works in a checkout of " + esc(p.repo) + " and takes only this project’s issues." : "Teams hired into " + esc(p.name) + ". They work in the project’s Drive and take only this project’s issues.") + " The tree shows who reports to whom; a team of another project is shown where the line passes through it." + ' <a class="link" href="' + href("org") + '">The whole organization</a></p>' + ProjectTree(k) +
    (isMember() ? '<p class="faint" style="font-size:12.5px">Owners and admins hire teams, change who a team reports to, and archive teams.</p>' : '<div class="row" style="gap:10px;flex-wrap:wrap"><button class="btn btn-outline"' + act("dialog", "hire") + ' data-arg2="' + k + '">' + icon("plus", "sm") + 'Hire a team</button><span class="muted" style="font-size:12.5px">Blank, or from a template: ' + DATA.templates.map(function (x) { return x.name; }).join(", ") + ". More capacity is more teams.</span></div>") +
    (gone && !none ? '<section><div class="sec-h">Dismissed</div><div class="block">' + gone + "</div></section>" : "") + (arch && !none ? '<section><div class="sec-h">Archived</div><div class="block">' + arch + "</div></section>" : "") + "</div></div>";
}
Actions["pt-open"] = function (id) { state.ptOpen = state.ptOpen || {}; state.ptOpen[id] = !state.ptOpen[id]; };
Actions["pt-fold"] = function (id) { state.ptShut = state.ptShut || {}; state.ptShut[id] = !state.ptShut[id]; };
Actions["team-menu"] = function (id, el) {
  openMenu(el, [{ label: "Hire a team under it", icon: "plus", act: "hire-under", arg: id }, { label: "Change who it reports to", icon: "teams", act: "open-dlg", arg: "reports-to|" + id }, "-", { label: "Archive team…", icon: "x", act: "open-dlg", arg: "archive-team|" + id }]);
  return false;
};
Actions["hire-under"] = function (id) { state.hireProject = team(id).project; state.hireParent = id; state.hireStep = 1; state.dialog = { name: "hire" }; };

// ---- who a team reports to ----
Dialogs["reports-to"] = function (arg) {
  var t = team(arg) || team("core"), below = subtree(t.id), od = !!t.onDemand;
  var pick = state.rtPick != null && state.rtFor === t.id ? state.rtPick : (t.parent || "");
  var changed = pick !== (t.parent || ""), to = pick ? team(pick).name : "nobody";
  var opt = function (val, av, title, sub, off) { return '<button class="pick tight" role="radio" aria-checked="' + (val === pick) + '" aria-pressed="' + (val === pick) + '"' + (off || od ? " disabled" : act("rt-pick", val)) + ">" + av + '<span class="col"><b style="font-weight:600">' + title + "</b><small>" + sub + "</small></span>" + (val === (t.parent || "") ? '<span class="faint" style="font-size:12px">Now</span>' : "<span></span>") + "</button>"; };
  var groups = Object.keys(DATA.projects).map(function (k) {
    var opts = projectTeams(k).filter(function (id) { return id !== t.id; }).map(function (id) { var loop = below.indexOf(id) >= 0, n = kids(id).length; return opt(id, teamAv(id, 28), esc(team(id).name), loop ? "Under " + esc(t.name) + ": that would make a loop" : n ? n + (n === 1 ? " team reports" : " teams report") + " to it" : "No team reports to it yet", loop); }).join("");
    return opts ? '<div class="sec-h" style="margin:4px 0 0">' + esc(DATA.projects[k].name) + "</div>" + opts : "";
  }).join("");
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="rt-h"><div class="dlg-h"><h2 id="rt-h">Who ' + esc(t.name) + ' reports to</h2><span class="grow"></span><button class="btn btn-ghost btn-icon" autofocus aria-label="Close"' + act("close-dialog", "force") + ">" + icon("x") + '</button></div><div class="dlg-b col" style="gap:12px">' +
    (od ? '<div class="callout warn">' + icon("bolt") + "<span><b>" + esc(t.name) + " was hired on demand.</b> It counts against " + esc(team(t.onDemand.byTeam).name) + "’s range and holds a budget carved from it, so it stays under " + esc(team(t.onDemand.byTeam).name) + ". Keep this team first; a standing team can report elsewhere.</span></div>" : "") +
    '<p class="muted" style="font-size:12.5px">Work comes down to ' + esc(t.name) + " from there as issues, and what blocks it goes back up there.</p>" +
    '<div class="col" style="gap:6px" role="radiogroup" aria-label="Reports to"><div class="sec-h" style="margin:0">A person, at the top</div>' + opt("", personAv(t.responsible, 28), "Nobody above it", "It reports to " + esc(person(t.responsible).name), false) + groups + "</div>" +
    '<dl class="facts"><dt>Changes</dt><dd>Only the reporting line' + (changed ? ": " + (t.parent ? esc(team(t.parent).name) + " stops giving it work" : "it no longer reports to a person directly") + (pick ? ", and " + esc(to) + " may give it work, pause it and read its issues." : ", and it reports to " + esc(person(t.responsible).name) + ".") : ".") + "</dd><dt>Stays</dt><dd>Its project, " + esc(DATA.projects[t.project].name) + "; its issues; its worker; its rules; its budget and who pays.</dd></dl>" +
    (below.length ? '<p class="faint" style="font-size:12px">The ' + below.length + (below.length === 1 ? " team" : " teams") + " under " + esc(t.name) + " move with it. A team cannot report to a team under itself, and a line can be at most 16 teams deep.</p>" : "") +
    '</div><div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><span class="grow"></span>' + (od ? '<button class="btn btn-outline"' + act("save-done", t.name + " is a standing team now") + ">Keep this team</button>" : "") + '<button class="btn btn-primary"' + (changed && !od ? act("rt-done", t.name + " reports to " + (pick ? to : person(t.responsible).name) + " now") : " disabled") + ">" + (changed ? "Report to " + esc(pick ? to : person(t.responsible).name) : "Choose another line") + "</button></div></div>";
};
Actions["rt-done"] = function (text) { state.dialog = null; state.rtPick = null; toast(text); };
Actions["rt-pick"] = function (id) { state.rtPick = id; state.rtFor = (state.dialog && state.dialog.arg) || "core"; };

// ---- archive a team ----
Dialogs["archive-team"] = function (arg) {
  var t = team(arg) || team("web"), under = kids(t.id);
  var open = DATA.issues.filter(function (i) { return i.team === t.id && i.status !== "done"; });
  var live = t.id === "core" && state.run !== "stopped" && open.length;
  var sure = state.confirming === "arch-" + t.id;
  var body, ok = !under.length && !live;
  if (under.length) body = '<div class="callout bad">' + icon("alert") + "<span><b>" + esc(t.name) + " cannot be archived yet.</b> " + under.length + (under.length === 1 ? " team reports" : " teams report") + " to it: " + under.map(function (id) { return '<a class="link" href="' + href("team/" + id + "/settings") + '">' + esc(team(id).name) + "</a>"; }).join(", ") + ". Change who they report to, or archive them first.</span></div>";
  else if (live) body = '<div class="callout warn">' + icon("st-working") + '<span class="grow"><b>' + esc(t.lead) + " is working on " + open[0].key + ".</b> A team is archived only when nothing runs on it. Stop the run, or wait until it ends; the session and the workspace are saved either way.<br><button class=\"btn btn-outline btn-sm\" style=\"margin-top:8px\"" + act("stop-run") + ">Stop the run</button></span></div>";
  else body = "";
  body += '<div class="col" style="gap:2px">' + limRow("check", esc(t.name) + " leaves the sidebar, the tree and every picker, and takes no new work.") + (open.length ? limRow("check", "Its " + open.length + " open " + (open.length === 1 ? "issue stays" : "issues stay") + " in " + esc(DATA.projects[t.project].name) + " with no team: " + open.map(function (i) { return '<span class="key">' + i.key + "</span>"; }).join(", ") + ". " + (open.length === 1 ? "It waits" : "They wait") + " until someone gives " + (open.length === 1 ? "it" : "them") + " to another team.") : limRow("check", "It has no open issue.")) + limRow("check", "Its issues, conversations and sessions are kept and can be read.") + limRow("alert", "<b>This is not undone.</b> To have such a team again, hire one" + (t.template ? " from the " + esc(t.template === "Product organization" ? "Management" : t.template) + " template." : ".")) + "</div>";
  return '<div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="ar-h"><div class="dlg-h"><h2 id="ar-h">Archive ' + esc(t.name) + '?</h2></div><div class="dlg-b col" style="gap:12px">' + body + '</div><div class="dlg-f">' + (sure ? '<span class="muted grow" style="font-size:12.5px">The team is archived at once.</span>' : "") + '<button class="btn btn-ghost" autofocus' + act("close-dialog", "force") + ">Cancel</button>" + (sure ? "" : '<span class="grow"></span>') + '<button class="btn btn-danger"' + (ok ? act(sure ? "arch-done" : "arch-sure", t.id) : " disabled") + ">" + (sure ? "Archive for good" : "Archive " + esc(t.name)) + "</button></div></div>";
};
Actions["arch-sure"] = function (id) { state.confirming = "arch-" + id; };
Actions["arch-done"] = function (id) { state.dialog = null; state.confirming = null; toast(team(id).name + " is archived. Its open issues wait for another team."); };
