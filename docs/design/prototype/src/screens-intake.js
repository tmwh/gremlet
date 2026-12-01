// Intake and routing (D68), the terminal into an issue's workspace (D71), and compaction as an event (D69).

// ---- how an issue was assigned: one system line in the conversation, and the same origin under the team's name ----
function AssignedLine(html) { return '<div class="notice assigned">' + icon("arrow") + "<span>" + html + "</span></div>"; }
function AssignedHow(i) {
  var t = esc(team(i.team).name);
  if (i.how === "intake" || i.key === "GRM-120") return ["Assigned to " + t + ", the intake team: no rule matched", "The intake team: no rule matched"];
  if (i.key === "GRM-140") return ["Assigned to Web team by Management", "By Management, after Core team sent it back"];
  var by = i.by.length < 6 && person(i.by) ? esc(person(i.by).name.split(" ")[0]) : "Management";
  return ["Assigned to " + t + " by " + by, "Assigned by " + by];
}
function IntakeSay(pk) {
  var p = DATA.projects[pk];
  return ["Nobody is picked.", "The first routing rule of " + esc(p.name) + " that matches its labels sends it to a team. If none does, " + esc(team(p.intake).name) + ", the intake team, passes it on."];
}
// GRM-140: routed by a rule, sent back by the team that got it, and routed again by the intake team's lead.
function IntakeStory(i) {
  var h = '<div class="notice">' + icon("clock") + "<span>Wen moved this issue out of the backlog at 13:41. It had no team, so it was routed at once.</span></div>" +
    AssignedLine("Assigned to Core team by the rule <i>label worker, or a label for engineering → Core team</i>") +
    runDiv(1, "the issue being assigned", "13:42", "38s · 6k tokens", status("done", "Sent back")) +
    agentMsg("Rivet", "Core team lead", "13:42", "<p>This is a text change on the worker setup page of the web client, not worker code. It is not ours, so I am sending it back to intake.</p>") +
    AssignedLine("Sent back to intake by Core team: “A text change on the setup page of the web client, not worker code.”") +
    runDiv(2, "the issue coming back to intake", "13:44", "51s · 8k tokens", status("done", "Routed")) +
    agentMsg("Sprocket", "Management lead · intake", "13:44", "<p>The label <i>worker</i> sent this to Core team, but the page lives in <code>apps/web</code>. Web team has it now.</p>") +
    AssignedLine("Assigned to Web team by Management") +
    CantRun({ person: false, say: "tomas-mbp’s ChatGPT Pro, the only credential Web team can use for Codex CLI, is limited until 14:20.", until: "14:20" }, i.key);
  var bar = '<div class="runbar">' + status("waiting", "Waiting") + '<span class="what grow trunc">tomas-mbp’s ChatGPT Pro is limited until 14:20 · 3rd in Web team’s queue</span><a class="btn btn-ghost btn-sm" href="' + href("team/web/issues") + '">See the queue</a></div>';
  return [h, bar, "Cog reads this when Web team gets to this issue."];
}
// ---- a project's intake: the intake team and the ordered routing rules ----
function projectRules(k) { state.rules = state.rules || {}; return state.rules[k] || (state.rules[k] = (DATA.projects[k].rules || []).slice()); }
function IntakeBlock(k) {
  var p = DATA.projects[k], ids = projectTeams(k), rules = projectRules(k);
  var none = !p.intake && !rules.length;
  return '<div class="block"><div class="block-h"><h3 class="grow">Intake</h3><button class="btn btn-outline btn-sm"' + act("dialog", "route-rule") + ' data-arg2="' + k + '">' + icon("plus", "sm") + "Add a rule</button></div>" +
    '<div class="setrow"><label for="in-team">Intake team</label><select id="in-team" class="select in-team">' + ids.map(function (id) { return "<option" + (p.intake === id ? " selected" : "") + ">" + esc(team(id).name) + (team(id).staffing ? " · the managing team" : "") + "</option>"; }).join("") + "<option" + (p.intake ? "" : " selected") + ">No intake team</option></select>" +
    '<span class="d">Issues that are ready and have no assignee go here, unless a rule below sends them to a team. Its lead passes each one on.</span></div>' +
    rules.map(function (r, n) {
      return '<div class="setrow rrow" style="grid-template-columns:28px 20px minmax(0,1fr) auto"><button class="btn btn-ghost btn-sm btn-icon grip" title="Drag to reorder"' + act("rule-up", k + "|" + n) + ">" + icon("menu", "sm") + '<span class="sr">Drag to reorder. Activating it moves the rule up.</span></button><span class="pos">' + (n + 1) + "</span>" +
        '<span class="rule-s">' + r.when + ' <span class="faint">→</span> <span class="rule-to">' + teamAv(r.to, 16) + "<b>" + esc(team(r.to).name) + "</b></span></span>" +
        '<span class="row"><button class="btn btn-ghost btn-sm"' + act("dialog", "route-rule") + ' data-arg2="' + k + "|" + n + '">Edit</button><button class="btn btn-ghost btn-sm"' + act("rule-remove", k + "|" + n) + ">Remove</button></span></div>";
    }).join("") +
    '<div class="setrow"><span class="d" style="grid-column:1 / -1">' + (none ? "Issues nobody assigns wait unassigned." : (rules.length ? "The first rule that matches wins" + (p.intake ? ", and what no rule matches goes to " + esc(team(p.intake).name) + "." : ". What no rule matches waits unassigned.") : "No rules: everything nobody assigns goes to " + esc(team(p.intake).name) + ".") + " An issue in the backlog is routed when it leaves it. An issue created with a team is not touched.") + "</span></div></div>";
}
Actions["rule-up"] = function (arg) { var p = arg.split("|"), r = projectRules(p[0]), n = Number(p[1]); if (n > 0) { r.splice(n - 1, 0, r.splice(n, 1)[0]); toast("Rule " + (n + 1) + " is now rule " + n); } else return false; };
Actions["rule-remove"] = function (arg) { var p = arg.split("|"), r = projectRules(p[0]), n = Number(p[1]), was = r[n]; r.splice(n, 1); toast("Rule removed", function () { r.splice(n, 0, was); }); };
Dialogs["route-rule"] = function (arg) {
  var p = String(arg || "GRM").split("|"), k = p[0], ids = projectTeams(k), r = p[1] != null ? projectRules(k)[Number(p[1])] : null;
  var labels = r ? (r.when.match(/<i>[^<]+<\/i>/g) || []).slice(0, r.when.indexOf("a label for") >= 0 ? -1 : 9).map(function (x) { return x.replace(/<\/?i>/g, ""); }).join(", ") : "";
  var disc = r && r.when.indexOf("a label for") >= 0 ? r.when.replace(/^.*a label for <i>([^<]+)<\/i>.*$/, "$1") : "";
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="rr-h"><div class="dlg-h"><h2 id="rr-h">' + (r ? "Edit rule " + (Number(p[1]) + 1) : "Add a routing rule") + '</h2></div><div class="dlg-b">' +
    '<div class="form"><label for="rr-l">Has a label</label><div><input id="rr-l" class="input" value="' + esc(labels) + '" placeholder="bug, crash"><p class="help">Any one of them is enough.</p></div>' +
    '<label for="rr-d">Or a label for</label><div><select id="rr-d" class="select">' + ["No discipline", "engineering", "design", "qa", "writing", "operations"].map(function (x) { return "<option" + (x === disc ? " selected" : "") + ">" + x + "</option>"; }).join("") + '</select><p class="help">A discipline covers every label that stands for it.</p></div>' +
    '<label for="rr-t">Goes to</label><select id="rr-t" class="select">' + ids.map(function (id) { return "<option" + (r && r.to === id ? " selected" : "") + ">" + esc(team(id).name) + "</option>"; }).join("") + "</select></div>" +
    '<p class="muted" style="font-size:12.5px">Only teams of ' + esc(DATA.projects[k].name) + " can be picked. The rule applies to issues that are ready and have no assignee.</p></div>" +
    '<div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><button class="btn btn-primary"' + act("rule-save", r ? "Rule saved" : "Rule added as the last one") + ">" + (r ? "Save the rule" : "Add the rule") + "</button></div></div>";
};
Actions["rule-save"] = function (text) { state.dialog = null; toast(text); };

// ---- the Terminal tab of the context pane: a shell in the issue's workspace ----
function PaneTerminal() {
  var t = state.term || "closed", w = "mira-mbp";
  var lead = '<p class="muted" style="font-size:12.5px">A shell in this issue\'s workspace on ' + w + ". The team keeps working and does not see what you do here. Nothing typed here is recorded.</p>";
  var body;
  if (t === "open") {
    body = '<div class="row" style="font-size:12px;flex-wrap:wrap">' + status("working", "Open") + '<span class="muted mono trunc grow" style="font-size:11.5px">mira@' + w + ' · GRM-142</span><button class="btn btn-ghost btn-sm"' + act("term", "closed") + ">Close</button></div>" +
      '<div class="term" role="log" aria-label="Terminal in the workspace of GRM-142" tabindex="0"><span class="d">GRM-142 %</span> git status --short\n M crates/gremlet-server/src/pairing.rs\n?? crates/gremlet-server/tests/pairing.rs\n<span class="d">GRM-142 %</span> cargo nextest run -p gremlet-server pairing 2&gt;&amp;1 | tail -1\n<span class="g">     Summary</span> [   1.204s] 14 tests run: 14 passed\n<span class="d">GRM-142 %</span> <span class="cur"></span></div>' +
      '<p class="faint" style="font-size:12px">It ends when you close it, or by itself after 15 minutes without input. The audit log records who opened and closed it, where and when.</p>';
  } else if (t === "ended") {
    body = '<div class="callout">' + icon("clock") + "<span><b>This terminal ended by itself at 14:21.</b> Nothing was typed for 15 minutes. The workspace is as you left it.</span></div>" +
      '<div class="row"><button class="btn btn-primary btn-sm"' + act("term", "open") + ">" + icon("terminal", "sm") + "Open again</button></div>";
  } else {
    body = '<div class="row"><button class="btn btn-primary btn-sm"' + act("term", "open") + ">" + icon("terminal", "sm") + "Open a terminal</button></div>" +
      '<p class="faint" style="font-size:12px">It opens in the workspace\'s directory, as your own user on ' + w + ". It works during a run and between runs.</p>";
  }
  return '<div class="sec"><div class="sec-h">Terminal</div><div class="term-b">' + lead + body + "</div></div>" +
    '<div class="sec"><p class="faint" style="font-size:12px">You see this tab because ' + w + " is your computer. On a shared worker, the issue's responsible member and the organization's owners and admins see it. Nobody else does.</p></div>";
}
Actions.term = function (v) { state.term = v; };
// Who may open one (D71): the worker's owner on a personal worker; on a shared one the issue's responsible member and the
// organization's owners and admins. Everyone else does not get the tab.
function mayOpenTerminal(t) { var w = t && DATA.workers[t.worker]; return !!w && (w.owner ? w.owner === DATA.me : person(DATA.me).role !== "Member" || t.responsible === DATA.me); }

// ---- compaction: an event in the session, a count on the run ----
// Whether a harness reports its compactions differs by harness; ?compact=unseen shows what is said when it does not.
function compactSeen() { return state.q.compact !== "unseen"; }
function compactV() { return state.q.compact || ""; }
function compactMeta() { return compactSeen() && compactV() !== "failed" ? " · 1 compaction" : ""; }
function CompactStep() {
  var v = compactV();
  if (!compactSeen()) return "";
  if (v === "failed") return step("alert", "compaction", "failed · the session went on with its context as it was", "");
  return step("history", "compaction", (v === "nosize" ? "" : "182k → 41k tokens · ") + (v === "inforce" ? "standing context still in force" : v === "unchecked" ? "standing context not checked yet" : "standing context delivered again"), "");
}
function CompactEvent() {
  if (!compactSeen()) return '<div class="notice">' + icon("eye") + "<span>oh-my-pi does not report when it compacts a session, so none is shown here. Gremlet cannot tell whether one happened in this run, or check the standing context after it.</span></div>";
  var open = !!state.open.compsum, v = compactV();
  if (v === "failed") return '<div class="notice">' + icon("alert") + "<span><b>A compaction failed</b> at step 24 of run 1. The session went on with its context as it was. It is not counted.</span></div>";
  return '<div class="compact" id="compaction-1"><div class="compact-h">' + icon("history") + '<b>Context compacted' + (v === "manual" ? " on request" : "") + '</b><span class="faint num">Mon 17:23 · step 24 of run 1</span></div>' +
    '<dl class="facts">' + (v === "nosize" ? "<dt>Size</dt><dd>" + esc(team("core").harness) + " does not say how large the context was.</dd>" : '<dt>Before</dt><dd class="num">182k tokens</dd><dt>After</dt><dd class="num">41k tokens</dd>') +
    "<dt>Summary</dt><dd>" + (open ? "“Pairing by code: request, confirm and identity are implemented and tested. Open: expiry and single use. Fizz owns the server change, Snag the tests. The pull request is gremlet#31.” " : "oh-my-pi wrote one in place of the earlier turns. ") + '<button class="link"' + act("toggle", "compsum") + ">" + (open ? "Hide it" : "Show it") + "</button></dd>" +
    "<dt>Standing context</dt><dd>" + (v === "unchecked" ? "Not checked yet." : 'Checked by the hash of its bundle, <span class="mono">7be0…d315</span>: ' + (v === "inforce" ? "still in force. Nothing was sent again." : "no longer in force after the compaction. Delivered again at 17:23, with a pointer to the plan of this issue and to Core team’s memory." + (v === "steer" ? " It reached Rivet with its next request." : ""))) + "</dd></dl></div>";
}
function LeadSession() {
  return runDiv(1, "assignment", "Mon 17:20", "6m 02s · 88k tokens" + compactMeta(), status("waiting", "Waiting on CI for gremlet#31")) +
    '<div class="work" style="margin-left:0">' + step("book", "read", "docs/architecture.md", "0.3s") + step("bolt", "thought", "for 11s", "") + step("arrow", "brief", "to Fizz · Developer", "") + step("clock", "wait", "Fizz · 22 steps", "4m 48s") + "</div>" +
    CompactEvent() +
    '<div class="work" style="margin-left:0">' + step("arrow", "brief", "to Snag · QA", "") + step("clock", "wait", "Snag · 6 steps", "58s") + step("pr", "deliverable_submit", "gremlet#31", "1.1s") + "</div>";
}
function CompactUsage() {
  return "<dt>Compactions</dt><dd>" + (compactSeen() ? '<a class="link num" href="#compaction-1"' + act("agent-filter", "Rivet") + ">1</a> <span class=\"faint\">in run 1</span>" : '<span class="muted">Not reported by oh-my-pi</span>') + "</dd>";
}
