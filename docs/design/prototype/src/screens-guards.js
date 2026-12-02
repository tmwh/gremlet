// Guards that keep work from getting stuck or from spending unseen: one plain statement with one action when a
// team cannot run, the same cause shown on every issue that waits on it, a hold when runs stop making progress,
// a cap on how often an issue is woken, and an action that ends a run without its worker.

// ---- why Core team cannot run GRM-142 now. One function, so every screen says the same thing. ----
// person: the cause needs a person and raises one card. Otherwise it clears with time and raises none.
// team: the cause holds the whole team, so its queued issues cannot start either.
function coreCause() {
  if (state.paused.core || state.stopAll || state.q.run === "team-paused") return { k: "paused", person: true, team: true, say: "Core team is paused. You paused it at 14:06, and nothing starts until someone resumes it.", btn: ["Resume Core team", "resume-team", "core"], who: "You, or an admin" };
  return {
    stopped: { k: "stopped", person: true, team: false, say: "You stopped the run on GRM-142 at 14:06. A stop holds until a person resumes it.", btn: ["Resume GRM-142", "resume-run"], who: "You, or an admin" },
    budget: { k: "budget", person: true, team: true, say: "Core team used its 20 hours of run time for this week.", btn: ["Raise the limit", "dialog", "raise"], who: "Mira, who is responsible for Core team, or an admin" },
    limit: { k: "limit", person: false, team: true, say: "mira-mbp’s Claude Max, the only credential Core team can use for oh-my-pi, is limited until 16:40.", until: "16:40" },
    "worker-offline": { k: "worker", person: true, team: true, say: "mira-mbp, the only worker Core team runs on, has not answered since 14:03.", btn: ["Move Core team", "dialog", "move", "core"], who: "Mira can start mira-mbp. An admin can move the team" },
    checkout: { k: "checkout", person: false, team: false, say: "GRM-142 waits for the one checkout of gremlet/gremlet on atlas, which Core team 2 holds.", until: "Core team 2 lets go" },
    disk: { k: "disk", person: true, admin: true, team: false, say: "atlas has no room for the workspace of GRM-142: Gremlet uses 119.2 of its 120 GB there.", btn: ["Free space", "dialog", "disk"], who: "Tomás, who set the disk budget, or an admin" },
    container: { k: "container", person: true, admin: true, team: true, say: "oh-my-pi needs an organization key in a container. Core team runs on atlas, which runs teams in containers, where oh-my-pi cannot use the worker’s login.", btn: ["Add the key", "dialog", "api-key", "oh-my-pi"], who: "An owner or admin" },
    provider: { k: "provider", person: true, team: true, say: "A model’s provider is not the worker’s oh-my-pi login. Core team’s models are Anthropic’s, and mira-mbp’s oh-my-pi login is xAI.", btn: ["Change provider", "dialog", "signin", "oh-my-pi|mira-mbp|use"], who: "mira-mbp’s owner" },
    noprogress: { k: "noprogress", person: true, team: false, say: "GRM-142 is held: 5 runs in a row changed nothing.", btn: ["Show the hold", "go", "issue/GRM-142"], who: "Mira, who is responsible for GRM-142, or an admin" },
    capped: { k: "capped", person: false, team: false, say: "GRM-142 started 12 runs in the last hour, so the next triggers are kept.", until: "14:31" },
    model: { k: "model", person: true, team: true, say: "Claude Max on mira-mbp does not offer Opus 5.5. Nothing starts until the model changes.", btn: ["Change the model", "go", "team/core/roster"], who: "Mira, who is responsible for Core team, or an admin" },
    recovery: { k: "recovery", person: true, team: true, say: "Run 3 on GRM-142 has been ending for 14 minutes, and mira-mbp does not answer.", btn: ["End the run now", "dialog", "end-run"], who: "Mira, or anyone who may stop this run" },
  }[state.run] || null;
}
// A cause marked admin is cleared by an owner or admin. A plain member (?as=member) gets no button for it, and a name.
function mayClear(c) { return !(c.admin && state.q.as === "member"); }
// Where the run on GRM-142 is. Several states say the issue moved to atlas, and the side panel and the composer follow.
function runWorker() { return ["reseeded", "checkout", "disk", "container"].indexOf(state.run) >= 0 || state.q.own === "1" ? "atlas" : "mira-mbp"; }
function causeBtn(c, cls) {
  if (!c.btn || !mayClear(c)) return "";
  return '<button class="btn ' + (cls || "btn-outline") + ' btn-sm"' + act(c.btn[1], c.btn[2]) + (c.btn[3] ? ' data-arg2="' + c.btn[3] + '"' : "") + ">" + c.btn[0] + "</button>";
}
// The statement an assignment gets at once, and the issue keeps until the cause clears.
// lead: the two opening sentences for a place that is not one issue, such as a team's queue.
function CantRun(c, key, mine, lead) {
  if (mine === undefined && !mayClear(c)) mine = false;
  return '<div class="callout cant' + (c.person ? " warn" : "") + '">' + icon(c.person ? "alert" : "clock") + "<span><b>" + (lead ? lead[c.person ? 0 : 1] : c.person ? "Nothing will run on " + key + " until this is cleared." : key + " cannot start yet.") + "</b> " + c.say + " " +
    (c.person ? (mine === false ? c.who + " can clear it, and has been told." : "") : "It starts by itself" + (c.until ? " when " + (/^[0-9]/.test(c.until) ? "the limit resets at " + c.until : c.until) : "") + ". Nothing is needed from you.") + "</span>" + (mine === false ? "" : causeBtn(c)) + "</div>";
}
// On an issue that waits on another one: the cause comes up the chain, with the issue it comes from.
function StuckBelow(key) {
  var c = coreCause();
  if (!c) return "";
  var chain = '<span class="chain"><a class="key" href="' + href("issue/GRM-142") + '">GRM-142</a>' + icon("right", "sm") + '<span class="key">' + key + "</span></span>";
  if (!c.person) return '<div class="notice">' + icon("clock") + "<span>" + key + " waits on GRM-142, and " + c.say.charAt(0).toLowerCase() + c.say.slice(1) + " It clears by itself" + (c.until && /^[0-9]/.test(c.until) ? " at " + c.until : "") + ", so nobody is asked.</span></div>";
  return '<div class="ask" id="ask-stuck"><div class="ask-h">' + icon("alert", "sm") + "Stuck below" + '<span class="muted" style="font-weight:400">the cause is not on this issue</span></div><div class="ask-b"><h3>' + key + " waits on GRM-142, which cannot run</h3>" +
    '<dl class="facts"><dt>Cause</dt><dd>' + c.say + "</dd><dt>Comes from</dt><dd>" + chain + "</dd><dt>Also waits</dt><dd>" + (c.team ? "GRM-143, queued for Core team" : "Nothing else: Core team can still take GRM-143") + "</dd><dt>Who can clear it</dt><dd>" + c.who + "</dd></dl>" +
    '<p class="faint" style="font-size:12px">One cause raises one card for each member, however many of their issues wait on it. It goes away when the cause clears.</p>' +
    '<div class="ask-f"><a class="btn btn-ghost" href="' + href("issue/GRM-142") + '">Open GRM-142</a><span class="grow"></span>' + causeBtn(c, "btn-primary") + "</div></div></div>";
}

// ---- states of the run on GRM-142 ----
// oh-my-pi on a worker in containers, and the organization has no key for it: the status line reads as the product does.
RUNSTATE.container = { st: "paused", label: "Cannot run", head: ["paused", "Cannot run"], what: "oh-my-pi needs an organization key in a container", btn: ["Add the key", "api-key", "oh-my-pi"],
  notice: "Run 3 ended at 14:06 when this issue moved to atlas, and run 4 cannot start. oh-my-pi cannot use the worker’s login in a container. Add an organization key for oh-my-pi, or run the team on a personal worker without a container.", hint: "Sent now. Rivet reads it when the run can start." };
// A model of the team is of another provider than the worker's chosen oh-my-pi login, and no organization key serves it.
RUNSTATE.provider = { st: "paused", label: "Cannot run", head: ["paused", "Cannot run"], what: "A model’s provider is not the worker’s oh-my-pi login", btn: ["Change provider", "signin", "oh-my-pi|mira-mbp|use"],
  notice: "Run 3 ended at 14:06. mira-mbp’s oh-my-pi login is now xAI, so run 4 cannot start. This team's model uses Anthropic; this worker's oh-my-pi login is xAI. Choose Anthropic as the worker's login, or change the team's models.", hint: "Sent now. Rivet reads it when the run can start." };
RUNSTATE.capped = { st: "waiting", label: "Holding triggers", what: "12 runs started here in the last hour. 3 CI results are kept until 14:31.", btn: null,
  notice: "GRM-142 started 12 runs in the last hour, the most one issue may start. The 3 CI results that arrived since are kept and delivered together at 14:31, in one run. Your own message is never held: send one and a run starts now.", hint: "Starts a run now. A person’s message is never held by the cap." };
RUNSTATE.noprogress = { st: "paused", label: "Held: no progress", head: ["paused", "Held: no progress"], what: "5 runs in a row changed nothing. Nothing runs until you decide.", btn: null,
  notice: "Run 3 finished at 14:06. Since then 5 more runs started on this issue and none of them changed anything, so the issue is held.", hint: "Sent now. Rivet reads it when the issue is resumed." };
RUNSTATE.deactivating = { st: "working", label: "Working", what: "Fizz is running cargo nextest", btn: null,
  notice: "Tomás Herrera is responsible for this issue and was deactivated at 14:06. Run 3 finishes. After it nothing runs on the issue until it has another responsible member.", hint: "Rivet reads this after the current step." };
RUNSTATE.deactivated = { st: "paused", label: "Held: no responsible member", head: ["paused", "Held: no responsible member"], what: "Tomás Herrera, who is responsible for this issue, is deactivated. Nothing runs until someone else is responsible.", btn: null,
  notice: "Tomás Herrera is responsible for this issue and was deactivated at 14:06. Nothing runs on it until it has another responsible member. Choose one under Responsible in the issue’s Overview.", hint: "Sent now. Rivet reads it when the issue has a responsible member." };
RUNSTATE.recovery = { st: "failed", label: "Needs recovery", head: ["failed", "Needs recovery"], what: "Run 3 has been ending for 14 minutes. mira-mbp does not answer.", btn: ["End the run now", "end-run"],
  notice: "Run 3 began to end at 14:07 and should have taken seconds. mira-mbp has not answered since, so Gremlet cannot confirm that the run is over. Core team is held by it.", hint: "Sent now. Rivet reads it in the next run." };
RUNSTATE.ended = { st: "canceled", label: "Ended by you", head: ["paused", "Run ended"], what: "Run 3 was ended at 14:21 without its worker. Core team is free.", btn: null,
  notice: "You ended run 3 at 14:21 without waiting for mira-mbp. The run is marked lost and fenced: nothing it sends from now on is accepted. Work up to the checkpoint of 14:03 is kept. Its usage is unknown until mira-mbp reports it, and nothing waits for that.", hint: "Starts run 4 from the checkpoint of 14:03." };
function runUsage() { return state.run === "recovery" || (state.run === "ended" && !state.back) ? "usage unknown" : null; }
// The issue as lists show it while its run is in one of these states.
function liveIssue(i) {
  var rs = i.key === "GRM-142" && RUNSTATE[state.run];
  if (!rs || !rs.head) return i;
  var x = {}; Object.keys(i).forEach(function (k) { x[k] = i[k]; });
  x.status = rs.head[0]; x.statusLabel = rs.head[1]; x.run = rs.label + " · " + rs.what;
  return x;
}

// ---- cards that a guard raises: in the issue, and one in the inbox of each member it concerns ----
DATA.inbox.push(
  { id: "n8", kind: "guard", guard: "recovery", runs: ["recovery"], team: "core", verb: "has a run that needs recovery on", title: "Run 3 has been ending for 14 minutes", issue: "GRM-142", ago: "now",
    facts: [["State", "Ending since 14:07. It should take seconds."], ["Worker", "mira-mbp has not answered since 14:07"], ["Holds", "Core team, so GRM-143 cannot start"]] },
  { id: "n9", kind: "guard", guard: "noprogress", runs: ["noprogress"], team: "core", verb: "is held on", title: "5 runs in a row changed nothing", issue: "GRM-142", ago: "now",
    facts: [["Started by", "CI results on gremlet#31, where one check fails and passes in turn"], ["Spent", "3m 10s and 41k tokens in the 5 runs"], ["Holds", "Only this issue. Core team took GRM-143."]] },
  { id: "n10", kind: "guard", guard: "stuck", runs: ["budget", "disk", "worker-offline", "container", "provider"], team: "core", verb: "cannot run", title: "", issue: "GRM-142", ago: "now", facts: [] }
);
function syncGuards() {
  var c = coreCause(), n = DATA.inbox.filter(function (x) { return x.id === "n10"; })[0];
  if (!c || !n) return;
  n.title = c.say;
  n.facts = [["Waiting on it", c.team ? "GRM-142 and GRM-143, and GRM-120 above them" : "GRM-142, and GRM-120 above it"], ["Who can clear it", c.who], ["One card", "For this cause, however many of your issues wait on it"]];
}
function guardActs(n, big) {
  var cls = big ? "btn" : "btn";
  if (n.guard === "recovery") return '<button class="' + cls + ' btn-primary"' + act("dialog", "end-run") + ">End the run now</button>";
  if (n.guard === "noprogress") return '<button class="' + cls + ' btn-ghost"' + act("np-stop") + ">Stop the issue</button>" + (big ? '<span class="grow"></span>' : "") + '<button class="' + cls + ' btn-outline"' + act("np-resume", "10") + ">Resume, hold after 10</button>" + '<button class="' + cls + ' btn-primary"' + act("np-resume", "5") + ">Resume</button>";
  var c = coreCause();
  return c ? causeBtn(c, "btn-primary").replace(" btn-sm", "") : "";
}
function GuardCard(n) {
  syncGuards();
  var head = { recovery: "Needs recovery", noprogress: "Held: no progress", stuck: "Cannot run" }[n.guard];
  var more = "";
  if (n.guard === "noprogress") {
    more = '<table class="mini"><tbody>' + [[4, "14:08", "41s"], [5, "14:10", "38s"], [6, "14:13", "36s"], [7, "14:16", "39s"], [8, "14:19", "36s"]].map(function (r) { return "<tr><td>Run " + r[0] + '</td><td class="muted">a CI result</td><td class="muted num">' + r[1] + '</td><td class="muted num">' + r[2] + '</td><td class="muted">nothing changed</td></tr>'; }).join("") + "</tbody></table>" +
      '<p class="muted" style="font-size:12.5px">“Nothing changed” means no status change, no comment, no change in the workspace, no deliverable, and no issue, ask or approval created. A run’s one-line note and a renewed timer do not count.</p>';
  } else if (n.guard === "recovery") {
    more = '<p class="muted" style="font-size:12.5px">Ending the run does not need mira-mbp. It frees Core team and this issue at once, and whatever the old run sends afterwards is refused.</p>';
  }
  return '<div class="ask" id="ask-' + n.id + '"><div class="ask-h">' + icon(n.guard === "noprogress" ? "st-paused" : "alert", "sm") + head + '<span class="muted" style="font-weight:400">' + esc(team(n.team).name) + " · " + n.issue + '</span></div><div class="ask-b"><h3>' + esc(n.title) + '</h3><dl class="facts">' + n.facts.map(function (f) { return "<dt>" + esc(f[0]) + "</dt><dd>" + esc(f[1]) + "</dd>"; }).join("") + "</dl>" + more + '<div class="ask-f">' + (n.guard === "noprogress" ? "" : '<span class="grow"></span>') + guardActs(n, true) + "</div></div></div>";
}
function GuardInStream() {
  var n = DATA.inbox.filter(function (x) { return x.kind === "guard" && x.guard !== "stuck" && x.runs.indexOf(state.run) >= 0; })[0];
  if (n) return GuardCard(n);
  if (state.run !== "ended") return "";
  if (!state.back) return '<div class="notice">' + icon("laptop") + '<span>mira-mbp is still away. <button class="link"' + act("worker-back") + ">For the demo: bring it back</button></span></div>";
  return '<div class="ask answered" id="ask-back"><div class="ask-h">' + icon("laptop", "sm") + "mira-mbp is back</div>" + '<div class="ask-b"><h3>Run 3 left work that was never saved</h3><dl class="facts"><dt>After 14:03</dt><dd><span class="mono">crates/gremlet-server/src/pairing.rs</span> <span class="add">+9</span> <span class="del">−2</span>, <span class="mono">crates/gremlet-server/tests/pairing.rs</span> <span class="add">+18</span></dd><dt>Kept as</dt><dd>A checkpoint of its own, beside the workspace. It is not applied unless you say so.</dd><dt>Usage</dt><dd>Reported late: 4m 31s and 44k tokens. It is counted in Core team’s budget now.</dd></dl>' +
    '<div class="ask-f"><button class="btn btn-ghost"' + act("toast", "The unsaved work of run 3 was discarded") + '>Discard</button><span class="grow"></span><a class="btn btn-outline" href="' + href("issue/GRM-142", { pane: "changes" }) + '">Look at it</a><button class="btn btn-primary"' + act("toast", "Applied on top of the checkpoint of 14:03. Run 4 starts from it.") + ">Apply to the workspace</button></div></div></div>";
}
Actions["worker-back"] = function () { state.back = true; state.stick = true; };
Actions["np-resume"] = function (n) { state.run = "live"; state.stick = true; toast("GRM-142 resumed. It is held again after " + n + " runs in a row that change nothing."); };
Actions["np-stop"] = function () { state.run = "stopped"; state.stick = true; toast("GRM-142 stopped. Nothing runs on it until someone resumes it."); };
Dialogs["end-run"] = function () {
  return '<div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="er-h"><div class="dlg-h"><h2 id="er-h">End run 3 now?</h2></div><div class="dlg-b"><p>This does not wait for mira-mbp and does not ask it anything. Use it when a run is stuck and its worker does not answer.</p>' +
    '<dl class="facts"><dt>At once</dt><dd>Run 3 is marked lost. Core team and GRM-142 are free, and GRM-143 can start.</dd><dt>The old run</dt><dd>Fenced. Nothing it sends from now on is accepted, so it cannot write to this issue or to gremlet#31 afterwards.</dd><dt>Its work</dt><dd>Everything up to the checkpoint of 14:03 is kept. What it did after that stays on mira-mbp and is offered to you as a separate checkpoint when the worker returns.</dd><dt>Usage</dt><dd>Shown as unknown until mira-mbp reports it, then counted. Nothing waits for the report.</dd><dt>Record</dt><dd>Written on the issue and in the audit log, with your name.</dd></dl>' +
    '<p class="faint" style="font-size:12px">Anyone who may stop this run may end it. A run on a worker that answers is stopped the usual way, with its session saved.</p></div>' +
    '<div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Keep waiting</button><span class="grow"></span><button class="btn btn-solid"' + act("end-run") + ">End run 3</button></div></div>";
};
Actions["end-run"] = function () { state.run = "ended"; state.back = false; state.dialog = null; state.stick = true; toast("Run 3 ended. Core team is free."); };

// ---- usage that has not been reported never blocks anything ----
function UsageUnknown() {
  if (!runUsage() && state.run !== "worker-offline") return "";
  return '<div class="callout">' + icon("clock") + "<span><b>The usage of 1 run is not known yet.</b> Run 3 on GRM-142 ran on mira-mbp, which has not reported it. Budgets count what has been reported, and the rest is added when it arrives. No start, resume or budget waits for it." + ' <a class="link" href="' + href("issue/GRM-142") + '">GRM-142</a></span></div>';
}

// ---- settings: the guard values, for the organization and narrower for a team ----
function RunGuardsSettings() {
  var rows = [
    ["Runs one issue may start in an hour", "12", "More triggers are kept and delivered together when the hour allows. A person’s own message is never held."],
    ["Runs one team may start in an hour", "60", ""],
    ["Runs in a row that change nothing before an issue is held", "5", "Nothing changed: no status change, comment, workspace change or deliverable, and no issue, ask or approval created. The responsible member gets one card: resume, resume with a higher count, or stop."],
    ["First retry after a failed start or a passing harness error", "30 s", "Then twice as long each time, up to 30 min. A limit error that names its reset waits for that reset instead."],
    ["Attempts before the run ends as failed", "5", ""],
  ];
  return '<h2 class="h2">Run guards</h2><p class="lead">What stops a loop from spending a budget unseen. Each value is set for Gremlet HQ and can be narrower for one team.</p>' +
    '<div class="block">' + rows.map(function (r) { return '<div class="setrow"><span>' + r[0] + '</span><input class="input num" style="width:72px" value="' + r[1] + '" aria-label="' + r[0] + '">' + (r[2] ? '<span class="d">' + r[2] + "</span>" : "") + "</div>"; }).join("") + "</div>" +
    '<div class="block"><div class="block-h"><h3 class="grow">Narrower for a team</h3><button class="btn btn-outline btn-sm"' + act("toast", "Pick a team, then the values that are narrower for it") + '>Add a team</button></div><a class="setrow one-col" href="' + href("team/web/settings") + '"><span class="row">' + teamAv("web", 20) + '<b style="font-weight:600">Web team</b></span><span class="row" style="flex-wrap:wrap"><span class="chip line">6 runs an hour for an issue</span><span class="chip line">held after 3 runs</span></span><span class="d">Set by Tomás on Monday, after GRM-139 failed twice.</span></a></div>' +
    '<div class="block"><div class="block-h"><h3>Always there, not a setting</h3></div><div class="setrow"><span><b style="font-weight:600">A person can end any run</b></span><span></span><span class="d">Every run that has not ended, and every hold, has an action that does not need its worker: end the run now, or release the hold. Whoever may stop a run may take it, and it is written on the issue and in the audit log.</span></div>' +
    '<div class="setrow"><span><b style="font-weight:600">Late usage never blocks</b></span><span></span><span class="d">A usage report that is missing or late holds no budget, start or resume. The run shows its usage as unknown, and the report is counted when it arrives.</span></div></div>';
}
