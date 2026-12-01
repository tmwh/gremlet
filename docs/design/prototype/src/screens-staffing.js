// Staffing as the platform has it: the states of a hire request beyond the five drawn first, the refusals,
// the ask when nothing can run the new team, a person's own hire from a range, and dismissing a team.
HIRE_STATE.worker = ["needs", "Waiting for a worker"];
HIRE_STATE.refused = ["failed", "Refused"];
HIRE_STATE.failed = ["failed", "Failed"];
HIRE_STATE.expired = ["failed", "Denied"];
HIRE_STATE.own = ["todo", "Preview"];
var HIRE_LIMITS = [["Development teams under Management", "3 of 3", "", false], ["Teams hired on demand under Management", "1 of 4", "", false], ["Hires today", "1 of 4", "", false], ["Levels below Management", "1 of 1", "", false], ["Largest budget for one hire", "5 of 8 h", "", false], ["Budget Management has left to carve", "5 of 5.6 h", "", false]];
DATA.hires.push(
  { id: "H-9", state: "worker", rev: 1, team: "mgmt", by: "Sprocket", issue: "GRM-145", tpl: "dev", name: "Development 4", project: "GRM", ago: "20m",
    why: "GRM-145 needs oh-my-pi, and no development team runs on it.", carve: 5, worker: "mira-mbp", harness: "oh-my-pi", limits: [],
    history: [["13:40", "Sprocket submitted the request"], ["13:40", "No worker could run the team, so Management asked for one"]] },
  { id: "H-10", state: "refused", rev: 1, team: "mgmt", by: "Sprocket", issue: "GRM-138", tpl: "dev", name: "Development 4", project: "GRM", ago: "1h",
    why: "GRM-138 waits on Web team.", carve: 5, worker: "atlas", harness: "Claude Code", limits: [],
    history: [["13:02", "Sprocket submitted the request"], ["13:02", "Refused: a team of this kind is free"]] },
  { id: "H-11", state: "failed", rev: 1, team: "mgmt", by: "Sprocket", issue: "GRM-139", tpl: "dev", name: "Development 4", project: "GRM", ago: "2h", who: "mira",
    why: "GRM-139 failed twice on Web team.", carve: 5, worker: "atlas", harness: "Claude Code", limits: [],
    history: [["11:50", "Sprocket submitted the request"], ["12:04", "Mira approved it"], ["12:04", "The hire failed"]] },
  { id: "H-4", state: "expired", rev: 1, team: "mgmt", by: "Sprocket", issue: "GRM-131", tpl: "dev", name: "Development 3", project: "GRM", ago: "Saturday",
    why: "Core team had three issues queued.", carve: 6, worker: "atlas", harness: "Claude Code", limits: [],
    history: [["Fri 18:10", "Sprocket submitted the request"], ["Sat 18:10", "Nobody answered in a day"]] }
);
// One sentence for each reason the platform refuses a hire. Each is followed by "Nothing was hired."
var REFUSAL = {
  staffing_off: function () { return 'Management may not hire: its hiring mode is “Only people hire”. <a class="link" href="' + href("team/mgmt/settings") + '">Staffing of Management</a>'; },
  project_closed: function () { return 'Gremlet takes no hires by managing teams. <a class="link" href="' + href("project/GRM/settings") + '">Hiring into Gremlet</a>'; },
  free_team_exists: function () { return '<a class="link" href="' + href("team/core2") + '">Core team 2</a> is this kind of team and is free. The work goes to it instead.'; },
  account_limited: function () { return "Every login that could run the new team is inside a limit window. Hire again after it resets, at 16:00."; },
  budget_exceeds_parent: function () { return "The budget asked for, 8 h a week, is more than Management has left to carve: 5.6 h."; },
  over_max_budget_per_hire: function () { return "The budget asked for, 10 h, is above the largest one hire may carve: 8 h, set on Management."; },
  no_template: function () { return "Management was hired blank, so it lists no kinds of team to hire. A managing team is hired from a tree template."; },
  no_child_entry: function () { return "Management’s template lists no such kind of team."; },
  team_archived: function () { return "Management is archived."; },
  staffing_capacity: function () { return "Nothing could run this team: no worker in the pool laptops is signed in to oh-my-pi, and Gremlet HQ has no key for it. " + capLinks(); },
};
function capLinks() { return '<a class="link" href="' + href("worker/mira-mbp") + '">Sign a worker in</a> · <a class="link" href="' + href("settings/api-keys") + '">Set a key</a> · <a class="link" href="' + href("workers") + '">Pair a worker</a>'; }
function refusalOf(h) { var c = state.q.refusal; return REFUSAL[c] ? c : h.state === "own" ? (state.q.h1 === "capacity" ? "staffing_capacity" : "free_team_exists") : "free_team_exists"; }
// The refusal in a few words, for the request's history.
var REFUSAL_SHORT = { staffing_off: "Management may not hire", project_closed: "Gremlet takes no hires by managing teams", free_team_exists: "a team of this kind is free", account_limited: "every login is inside a limit window", budget_exceeds_parent: "the budget is more than Management has left", over_max_budget_per_hire: "the budget is above the largest for one hire", no_template: "Management was hired blank", no_child_entry: "the template lists no such kind of team", team_archived: "Management is archived" };
function hireHistory(h) { return h.state === "refused" ? [h.history[0], [h.history[1][0], "Refused: " + REFUSAL_SHORT[refusalOf(h)]]] : h.history; }
// More facts on the card: every team a tree hires, and a team that is brought back.
function hireFacts(h, facts) {
  if (h.teams) facts.splice(2, 0, ["Creates", h.teams.map(function (t) { return "<b style=\"font-weight:600\">" + t[0] + '</b> <span class="muted">· ' + t[1] + "</span>"; }).join("<br>") + '<br><span class="faint">All of them are hired on demand.</span>']);
  if (h.revives) facts.splice(1, 0, ["Brings back", "<b style=\"font-weight:600\">" + h.revives + "</b>, dismissed on Friday, with its memory and its earlier issues. No new team is made."]);
  if (h.state === "worker") facts.forEach(function (f) {
    if (f[0] === "Runs on") f[1] = "The pool laptops. No worker there can run it yet: none is signed in to " + esc(h.harness) + ", and Gremlet HQ has no key for it.";
    if (f[0] === "Pays") f[1] = f[1].replace(/ Runs use .*$/, "");
    if (f[0] === "Repository") f[1] = f[1].replace(/ On .*$/, "");
  });
  // A team a person hires is a standing team.
  if (h.state === "own") facts.forEach(function (f) {
    if (f[0] === "Afterwards") f[1] = "A standing team, because a person hires it. It is not dismissed when idle, and " + esc(team(h.team).name) + " cannot dismiss it.";
    if (f[0] === "Budget") f[1] = f[1].replace(/ It returns when the team is dismissed\.$/, "");
    if (f[0] === "Creates") f[1] = f[1].replace("All of them are hired on demand.", "All of them are standing teams.");
  });
}
// What the card says under its facts in the states the first drawing did not have.
function hireNote(h) {
  var m = team(h.team), bad = function (title, text) { return '<div class="callout bad">' + icon("alert") + "<span><b>" + title + "</b> " + text + "</span></div>"; };
  if (h.state === "waiting" && state.q.who === "approver") return '<div class="callout">' + icon("clock") + "<span><b>Waits for Tomás Herrera.</b> The hiring policy names him to answer hire requests, so only he answers. Taking the issue over does not change that.</span></div>";
  if (h.state === "waiting" && isMember()) return '<div class="callout">' + icon("clock") + "<span><b>Waits for Mira Kovač.</b> She is responsible for " + h.issue + ", so only she answers. An owner or admin can take the issue over and answer.</span></div>";
  if (h.state === "worker") return '<div class="callout warn">' + icon("st-needs") + "<span><b>Nothing can run this team yet.</b> " + esc(m.name) + " asked for a worker and submits the request again when that is answered. There is nothing to approve.</span></div>";
  if (h.state === "refused") return bad("Refused.", REFUSAL[refusalOf(h)]() + " Nothing was hired.");
  if (h.state === "failed") return bad("It was approved, and the hire failed.", "Gremlet could not make the team: the project’s repository is not on atlas yet. Nothing was hired. " + esc(m.name) + " can ask again.");
  if (h.state === "expired") return '<div class="callout">' + icon("clock") + "<span><b>Nobody answered in time.</b> Nothing was hired. " + esc(m.name) + " can ask again.</span></div>";
  if (h.state === "own") {
    var v = state.q.h1 || "";
    if (v === "refused" || v === "capacity") return bad("Gremlet did not hire the team.", REFUSAL[refusalOf(h)]() + " Nothing was hired; what you entered is kept.");
    if (v === "limit") return '<div class="callout warn">' + icon("st-needs") + "<span><b>This passes a limit.</b> You are the one who would be asked, so it goes ahead when you press Hire.</span></div>";
  }
  return "";
}
// The ask a managing team raises when no worker could run the team it wants. The platform sends it as a
// manual step; the browser draws it as this card.
function CapacityAsk(h) {
  if (h.state !== "worker") return "";
  var m = team(h.team), done = state.capDone, again = state.q.cap === "again", member = isMember();
  return '<div class="ask' + (done ? " answered" : "") + '" id="ask-cap"><div class="ask-h">' + icon("alert", "sm") + 'Cannot hire yet<span class="muted" style="font-weight:400">' + esc(m.name) + '</span><span class="grow"></span>' + status(done ? "working" : "needs", done ? "Answered" : "Needs you") + '</div><div class="ask-b"><h3>No worker can run a Development team</h3>' +
    '<p class="muted" style="font-size:12.5px">' + (again ? "<b>Still nothing can run it.</b> " : "") + esc(m.name) + " wants to hire a Development team for " + h.issue + ". It would run on oh-my-pi in the pool laptops. No worker there is signed in to oh-my-pi, and Gremlet HQ has no key for it.</p>" +
    '<dl class="facts"><dt>To clear it</dt><dd>' + capLinks() + "</dd><dt>Then</dt><dd>Press Done. " + esc(m.name) + " asks again, and the request goes on from where it stopped.</dd></dl>" +
    (done ? '<div class="callout">' + icon("check") + "<span><b>You marked it done at 14:20.</b> " + esc(m.name) + " is asking again.</span></div>" :
      member ? '<div class="callout">' + icon("clock") + "<span><b>Waits for Mira Kovač.</b> She is responsible for GRM-120, the issue " + esc(m.name) + " is working on, so only she answers. An owner or admin can take that issue over.</span></div>" :
      '<div class="ask-f"><label class="sr" for="cap-note">Note</label><input id="cap-note" class="input grow" style="min-width:160px" placeholder="Note (optional)"><button class="btn btn-primary"' + act("cap-done") + '>Done</button></div><p class="faint" style="font-size:12px">Answering starts a run so the team can continue.</p>') +
    "</div></div>";
}
Actions["cap-done"] = function () { state.capDone = true; };

// ---- a person hires one team of a range, or brings a dismissed one back ----
Dialogs["hire-one"] = function (arg) {
  var p = (arg || "mgmt|dev").split("|"), m = team(p[0]) || team("mgmt"), tpl = p[1] || "dev", v = state.q.h1 || "", revive = p[2] === "revive" || v === "revive";
  var kind = template(tpl).name, name = revive ? "Docs team" : tpl === "writing" ? "Writing 2" : "Development 4";
  var h = { id: "", state: "own", rev: 1, team: m.id, by: "", issue: tpl === "writing" ? "LCH-9" : "GRM-120", tpl: tpl, name: name, project: tpl === "writing" ? "LCH" : "GRM", why: "", carve: 5, worker: "atlas", harness: "Claude Code", history: [],
    limits: HIRE_LIMITS.map(function (l, n) { return n === 0 ? [kind + " teams under " + m.name, v === "limit" ? "3 of 3" : "2 of 3", v === "limit" ? "This would be the 4th." : "", v === "limit"] : l; }) };
  if (revive) h.revives = "Docs team";
  if (v === "tree") h.teams = [["Support desk", "the managing team"], ["Triage 1", "under Support desk"], ["Triage 2", "under Support desk"]];
  var stop = v === "refused" || v === "capacity", busy = v === "sending";
  return '<div class="dialog wide" role="dialog" aria-modal="true" aria-labelledby="h1-h"><div class="dlg-h"><h2 id="h1-h">' + (revive ? "Hire Docs team again" : "Hire a " + esc(kind) + " team under " + esc(m.name)) + '</h2><span class="grow"></span><button class="btn btn-ghost btn-icon" autofocus aria-label="Close"' + act("close-dialog", "force") + ">" + icon("x") + '</button></div><div class="dlg-b col" style="gap:12px"' + (busy ? ' aria-busy="true"' : "") + ">" +
    '<p class="muted" style="font-size:12.5px">You hire it yourself, so nobody is asked. Everything it creates is below, and nothing is created that is not shown. A team you hire is a standing team.</p>' +
    '<div class="form"><label for="h1-b">Budget</label><div class="row" style="flex-wrap:wrap"><input id="h1-b" class="input" style="width:72px" value="5"><span class="muted">h of run time a week, carved from what ' + esc(m.name) + " has left</span></div><label for=\"h1-i\">For</label><select id=\"h1-i\" class=\"select\" style=\"width:100%;min-width:0\"><option>" + h.issue + " · " + esc((issueByKey(h.issue) || {}).title || "") + "</option><option>No issue</option></select></div>" +
    HireCard(h) +
    '</div><div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><span class="grow"></span><button class="btn btn-primary"' + (stop || busy ? " disabled" : act("save-done", revive ? "Docs team is back, with its memory" : name + " is hired under " + m.name)) + ">" + (busy ? "Hiring…" : "Hire " + esc(name)) + "</button></div></div>";
};

// ---- dismissing a team hired on demand ----
Dialogs["dismiss-team"] = function (arg) {
  var t = team(arg) || team("core2"), v = state.q.dis || "", by = t.onDemand ? team(t.onDemand.byTeam).name : "Management";
  var made = DATA.hires.filter(function (x) { return x.made === t.id; })[0], hold = made ? made.carve : 8;
  var body = v === "busy" ? '<div class="callout bad">' + icon("alert") + "<span><b>" + esc(t.name) + ' has work.</b> It has 1 open issue, <a class="link" href="' + href("issue/GRM-144") + '">GRM-144</a>, and a run going on it. Finish, move or stop them first.</span></div>' :
    v === "standing" ? '<div class="callout bad">' + icon("alert") + "<span><b>A standing team is under it.</b> " + '<a class="link" href="' + href("team/web/settings") + '">Tools team</a> reports to ' + esc(t.name) + " and is a standing team. Archive it, or change who it reports to, first.</span></div>" : "";
  var ok = !body;
  return '<div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="dm-h"><div class="dlg-h"><h2 id="dm-h">Dismiss ' + esc(t.name) + '?</h2></div><div class="dlg-b col" style="gap:12px">' + body + '<div class="col" style="gap:2px">' +
    limRow("check", (v === "tree" ? "Dismisses 2 teams: " + esc(t.name) + " and Docs team under it. They are archived with their agents." : esc(t.name) + " is archived with its agents.") + " It leaves the sidebar and the tree, and moves to Dismissed on its project.") +
    limRow("check", "Its budget of " + hold + " h a week returns to " + esc(by) + ".") +
    limRow("check", "Its issues, conversations and sessions are kept and can be read.") +
    limRow("history", "Hiring this kind of team again brings it back, with its memory.") +
    '</div></div><div class="dlg-f"><button class="btn btn-ghost" autofocus' + act("close-dialog", "force") + '>Cancel</button><span class="grow"></span><button class="btn btn-danger"' + (ok ? act("save-done", t.name + " is dismissed. Its budget is back with " + by + ".") : " disabled") + ">Dismiss " + esc(t.name) + "</button></div></div>";
};

// ---- keeping a team hired on demand: it becomes a standing team, and nothing turns it back ----
Dialogs["keep-team"] = function (arg) {
  var t = team(arg) || team("core2"), by = t.onDemand ? team(t.onDemand.byTeam).name : "Management", over = state.q.keep === "over";
  return '<div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="kp-h"><div class="dlg-h"><h2 id="kp-h">Keep ' + esc(t.name) + '?</h2></div><div class="dlg-b col" style="gap:12px">' + (over ? '<div class="callout bad">' + icon("alert") + "<span><b>" + esc(t.name) + " is above the top of its range.</b> " + esc(by) + " has 4 development teams and the range is up to 3. A team above the range is not kept: it stays hired on demand.</span></div>" : "") + '<div class="col" style="gap:2px">' +
    limRow("check", esc(t.name) + " becomes a standing team. It is no longer dismissed when idle.") +
    limRow("check", esc(by) + " can no longer dismiss it. It still reports to " + esc(by) + " and takes its work.") +
    limRow("x", "This is not undone. A standing team that is no longer wanted is archived.") +
    '</div></div><div class="dlg-f"><button class="btn btn-ghost" autofocus' + act("close-dialog", "force") + '>Cancel</button><span class="grow"></span><button class="btn btn-primary"' + (over ? " disabled" : act("save-done", t.name + " is a standing team now")) + ">Keep " + esc(t.name) + "</button></div></div>";
};
