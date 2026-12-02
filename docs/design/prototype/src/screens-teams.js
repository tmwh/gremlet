// Teams: the list, the team page (chat, queue, roster, context, settings), hiring, moving, pausing.
function teamState(id) {
  var t = team(id);
  if (state.paused[id]) return ["paused", "Paused by you"];
  if (state.stopAll) return ["paused", "Paused with everything else"];
  return [t.state, t.line];
}
function TeamCard(id) {
      var t = team(id), st = teamState(id), b = t.budget, pct = Math.round((b.used / b.limit) * 100);
      return '<a class="block" style="display:block" href="' + href("team/" + id) + '"><div class="hero" style="padding:14px">' + teamAv(id, 44, st[0] === "paused" ? "asleep" : null) +
        '<div class="col"><h2 class="h2">' + esc(t.name) + '</h2><span class="muted trunc">' + esc(t.purpose) + '</span></div><span class="stack">' + t.roster.slice(1).map(function (a) { return gremlinAv(a.name, 24); }).join("") + "</span></div>" +
        '<div class="block-b" style="padding-top:0;display:flex;flex-direction:column;gap:10px"><span class="row">' + status(st[0], st[1]) + '</span><span class="row" style="flex-wrap:wrap"><span class="chip line">' + esc(t.harness) + '</span><span class="chip line">' + icon(DATA.workers[t.worker].kind === "Server" ? "server" : "laptop", "sm") + esc(t.worker) + '</span><span class="chip line">' + personAv(t.responsible, 14) + esc(person(t.responsible).name.split(" ")[0]) + " pays</span>" + (t.onDemand ? '<span class="chip line">' + icon("bolt", "sm") + "On demand</span>" : "") + AccessChip(id) + "</span>" +
        '<span class="col" style="gap:4px"><span class="meter' + (pct >= 100 ? " bad" : pct >= 80 ? " warn" : "") + '"><i style="width:' + Math.min(pct, 100) + '%"></i></span><span class="faint num" style="font-size:12px">' + b.used + " of " + b.limit + " " + b.unit + " of run time this week</span></span></div></a>";
}

var TEAM_TABS = [["chat", "Chat"], ["issues", "Queue"], ["roster", "Roster"], ["context", "Context"], ["settings", "Settings"]];
// What the team spent of what it holds, and what its runs use, on every tab (US-13.5).

// Usage and the credential, in a block under the header (US-13.5; the build's team-status block).
function TeamStatusBlock(id) {
  var t = team(id), b = t.budget, pct = b.limit ? Math.round((b.used / b.limit) * 100) : 0;
  var use = state.q.use === "none" ? '<span class="muted">' + hrs(b.used) + ' h this week</span>'
    : '<span class="col" style="gap:2px"><span class="chip line' + (state.q.use === "out" || b.used >= b.limit ? ' bad' : pct >= 80 ? ' warn' : '') + '">' + (state.q.use === "out" || b.used >= b.limit ? 'Budget used up' : hrs(b.used) + ' of ' + b.limit + ' h this week') + "</span></span>";
  return '<div class="block"><div class="block-b row" style="flex-wrap:wrap;gap:18px"><span class="col" style="gap:2px"><span class="faint" style="font-size:12px">Worker</span><span class="row">' + icon(DATA.workers[t.worker].kind === "Server" ? "server" : "laptop", "sm") + esc(t.worker) + '</span></span>' + use + '<span class=\"col\" style=\"gap:2px\" title=\"The credential its last placed run used. The next run\u2019s limit is not readable here.\"><span class=\"faint\" style=\"font-size:12px\">Last placed run</span>' + CredChip(id) + "</span></div></div>";
}
function TeamChips(id) {
  var t = team(id), b = t.budget, pct = b.limit ? Math.round((b.used / b.limit) * 100) : 0;
  var use = state.q.use === "none" ? '<span class="chip line"><span class="num">' + hrs(b.used) + ' h this week</span></span>'
    : '<span class="chip line"' + (state.q.use === "out" || b.used >= b.limit ? " bad" : pct >= 80 ? " warn" : "") + '><span class="num">' + hrs(b.used) + " of " + b.limit + ' h this week</span></span>';
  return '<span class="sep only-desk"></span>' + use + CredChip(id);
}
function CredChip(id) {
  var t = team(id), w = DATA.workers[t.worker] || {}, h = (w.harnesses || []).filter(function (x) { return x.name === t.harness; })[0], l = h && h.login, q = state.q.cred;
  var to = '" href="' + href("worker/" + t.worker) + '">';
  if (q === "none") return '<a class="chip line bad"' + to + icon("alert", "sm") + "No credential</a>";
  if (q === "key") return '<a class="chip line"' + to + icon("key", "sm") + "Organization key</a>";
  if (q === "limited" || (l && l.state === "limited")) return '<a class="chip line warn"' + to + icon("clock", "sm") + (l ? esc(l.label) : "Claude Max") + " · limited until " + (l && l.resets ? l.resets : "16:40") + "</a>";
  if (!l) return '<a class="chip line bad"' + to + icon("alert", "sm") + "No credential</a>";
  return '<a class="chip line"' + to + icon("key", "sm") + esc(l.label) + "</a>";
}
// The team's issues by status, the most recent it may see (US-13.5).
function IssuesByStatus(id) {
  var all = teamIssues(id), order = [["working", "Working"], ["needs", "Needs you"], ["queued", "Up next"], ["waiting", "Waiting"], ["review", "In review"], ["failed", "Failed"], ["paused", "Paused"], ["done", "Done"]];
  var rows = order.map(function (o) {
    var list = all.filter(function (i) { return i.status === o[0]; });
    if (!list.length) return "";
    return '<div class="setrow" style="grid-template-columns:20px minmax(0,1fr) auto"><span>' + statusIcon(o[0]) + '</span><span class="col"><span style="font-weight:500">' + o[1] + '</span><span class="muted" style="font-size:12px">' + list.map(function (i) { return i.key; }).join(" · ") + "</span></span><span class=\"faint num\">" + list.length + "</span></div>";
  }).join("");
  return '<section><div class="sec-h">Issues by status<span class="faint" style="font-weight:400">the team\'s most recent visible issues</span></div>' + (rows ? '<div class="block">' + rows + "</div>" : '<p class="muted">The team has no issues yet.</p>') + "</section>";
}
// The team's ended runs, newest first, as run.list answers them (US-12.5).
var FINISHED = [
  { key: "GRM-137", title: "Change feed over server-sent events", outcome: "finished", note: "gremlet#28 is merged and the checks pass.", ended: "13:43", took: "2m 10s", compactions: 1 },
  { key: "GRM-131", title: "Team memory: list, read, write, delete", outcome: "finished", note: null, ended: "12:58", took: "9m 04s" },
  { key: "GRM-126", title: "Show the queue position on the issue", outcome: "needs_you", note: "Order by priority first or by age first? Both orderings are in the request.", ended: "11:40", took: "3m 31s" },
  { key: "GRM-119", title: "Group the inbox by team", outcome: "failed", note: null, detail: "cargo nextest failed in gremlet-server: pairing", ended: "10:22", took: "1m 47s", compactions: 1 },
  { key: "GRM-114", title: "Sign-in terminal closes when the harness exits", outcome: "stopped", note: "Stopped to take GRM-142 first.", ended: "Mon 17:05", took: "48s" }
];
function FinishedRuns(id) {
  var t = team(id), rows = id === "core" ? FINISHED : [], q = state.q.runs;
  var head = '<div class="sec-h">Finished runs<span class="count">' + rows.length + '</span><span class="faint" style="font-weight:400">newest first</span></div>';
  if (q === "loading") return "<section>" + head + '<div class="block"><div class="setrow"><span class="muted">Loading the finished runs…</span></div></div></section>';
  if (q === "error") return "<section>" + head + '<div class="callout">' + icon("alert") + "<span><b>Couldn’t load the finished runs.</b></span><button class=\"btn btn-outline btn-sm\">Try again</button></div></section>";
  if (!rows.length) return "<section>" + head + '<p class="muted">No run of ' + esc(t.name) + " has ended yet.</p></section>";
  var OUT = { finished: ["done", "Finished"], waiting: ["waiting", "Waiting"], needs_you: ["needs", "Needs you"], failed: ["failed", "Failed"], stopped: ["paused", "Stopped"] };
  return "<section>" + head + '<div class="block">' + rows.map(function (r) {
    var o = OUT[r.outcome];
    return '<a class="setrow" style="grid-template-columns:20px minmax(0,1fr) auto" href="' + href("issue/" + r.key) + '">' + statusIcon(o[0]) +
      '<span class="col"><span class="row" style="gap:6px"><span class="key">' + r.key + '</span><span style="font-weight:500">' + esc(r.title) + '</span><span class="chip line">' + o[1] + "</span></span>" +
      (r.note ? "<span>" + esc(r.note) + "</span>" : r.detail ? "<span>" + esc(r.detail) + "</span>" : "") +
      '<span class="muted" style="font-size:12px">ended ' + r.ended + " · " + r.took + (r.compactions ? " · " + r.compactions + " compaction" + (r.compactions === 1 ? "" : "s") : "") + "</span></span><span></span></a>";
  }).join("") + '</div><div class="row" style="margin-top:10px"><button class="btn btn-ghost btn-sm">Show earlier</button></div></section>';
}

Screens.team = {
  title: function (a) { return team(a[0]) ? team(a[0]).name : "Team"; },
  render: function (a) {
    var id = team(a[0]) ? a[0] : "core", t = team(id), tab = a[1] || "chat", st = teamState(id), paused = st[0] === "paused", hc = id === "core" && !paused ? coreCause() : null, hrs = hc && hc.team ? RUNSTATE[state.run] : null, hs = hrs ? [hrs.st, hrs.label] : st;
    var body = { chat: TeamChat, issues: TeamQueue, roster: TeamRoster, context: TeamContext, settings: TeamSettings }[tab](id);
    return ScenarioBanner() + (paused && !state.stopAll ? '<div class="banner">' + icon("st-paused") + '<span class="grow"><b>' + esc(t.name) + " is paused.</b> You paused it at 14:06. Its run was stopped with the session saved. Nothing starts until you resume.</span><button class=\"btn btn-outline btn-sm\"" + act("resume-team", id) + ">" + icon("play", "sm") + "Resume</button></div>" : "") +
      (t.onDemand ? '<div class="banner">' + icon("bolt") + '<span class="grow"><b>Hired on demand.</b> ' + esc(t.onDemand.by) + " of " + esc(team(t.onDemand.byTeam).name) + " hired this team " + t.onDemand.ago + " for " + t.onDemand.forIssue + ", inside its staffing range. " + MadeBy(id) + "It is dismissed after a day with no open issue.</span>" + (isMember() ? "" : '<button class="btn btn-outline btn-sm"' + act("dialog", "keep-team") + ' data-arg2="' + id + '">Keep this team</button><button class="btn btn-ghost btn-sm"' + act("dialog", "dismiss-team") + ' data-arg2="' + id + '">Dismiss</button>') + "</div>" : "") +
      '<div class="hero">' + teamAv(id, 48, paused ? "asleep" : null) + '<div class="col"><h1><a class="crumb" href="' + href("project/" + t.project) + '">' + esc(DATA.projects[t.project].name) + '</a><span class="crumb-s">/</span>' + esc(t.name) + PrivateMark("team", id) + '</h1><span class="row muted" style="flex-wrap:wrap;gap:6px">' + status(hs[0], hs[1]) + '<span class="sep only-desk"></span><span class="only-desk">' + esc(t.harness) + '</span><span class="sep only-desk"></span><a class="only-desk link" style="color:inherit" href="' + href("worker/" + (id === "core" ? runWorker() : t.worker)) + '">' + esc(id === "core" ? runWorker() : t.worker) + '</a><span class="sep only-desk"></span><span class="only-desk">' + esc(person(t.responsible).name) + " is responsible</span></span></div>" + TeamStatusBlock(id) +
      '<div class="acts">' + (paused ? '<button class="btn btn-outline"' + act("resume-team", id) + ">" + icon("play", "sm") + "Resume</button>" : '<button class="btn btn-outline"' + act("dialog", "pause") + ' data-arg2="' + id + '">' + icon("pause", "sm") + "Pause</button>") +
      MoveHeadBtn(id) + "</div></div>" +
      '<div class="subtabs tabs" role="tablist">' + TEAM_TABS.map(function (x) { return '<a class="tab" role="tab" aria-selected="' + (tab === x[0]) + '" href="' + href("team/" + id + "/" + x[0]) + '">' + x[1] + "</a>"; }).join("") + "</div>" + body;
  },
};
Actions["resume-team"] = function (id) { delete state.paused[id]; if (id === "core") state.run = "live"; toast(team(id).name + " resumed"); };
Dialogs.pause = function (id) {
  id = id || "core"; var t = team(id);
  return '<div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="p-h"><div class="dlg-h"><h2 id="p-h">Pause ' + esc(t.name) + '?</h2></div><div class="dlg-b"><p>' + (t.state === "working" ? "Its run on " + t.issue + " stops now, after saving the session and the workspace." : "It has no run right now.") + ' Nothing new starts until someone resumes the team.</p><dl class="facts"><dt>Queue</dt><dd>Stays as it is. Issues keep their order.</dd><dt>Waiting issues</dt><dd>Their answers are kept and read after you resume.</dd></dl></div><div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><button class="btn btn-solid"' + act("do-pause", id) + ">Pause team</button></div></div>";
};
Actions["do-pause"] = function (id) { state.paused[id] = true; if (id === "core") state.run = "stopped"; state.dialog = null; toast(team(id).name + " paused"); };

function teamIssues(id) { return DATA.issues.filter(function (i) { return i.team === id; }); }
function QRail(id, cur) {
  var all = teamIssues(id);
  var sec = function (title, list, extra) {
    return list.length ? '<div class="qh">' + title + '<span class="count">' + list.length + "</span></div>" + list.map(function (i, n) {
      return '<a class="qitem" href="' + href("issue/" + i.key) + '"' + (i.key === cur ? ' aria-current="true"' : "") + ">" + statusIcon(i.status) + '<span class="trunc" style="font-weight:500">' + esc(i.title) + '</span><span class="t2 trunc">' + (extra ? extra(i, n) : i.key + " · " + esc(i.run)) + "</span></a>";
    }).join("") : "";
  };
  return '<div class="qrail">' + sec("Now", all.filter(function (i) { return i.status === "working"; })) +
    sec("Needs you", all.filter(function (i) { return i.status === "needs" || i.status === "failed"; })) +
    sec("Up next", all.filter(function (i) { return i.status === "queued"; }), function (i, n) { return (n + 1) + ". " + i.key + " · " + i.priority; }) +
    sec("Waiting", all.filter(function (i) { return i.status === "waiting" || i.status === "review"; })) +
    sec("Paused", all.filter(function (i) { return i.status === "paused"; })) +
    sec("Done", all.filter(function (i) { return i.status === "done"; })) + "</div>";
}
function TeamChat(id) {
  var t = team(id);
  var convo;
  if (id === "core") {
    convo = '<section class="convo"><header class="vh" style="height:40px"><span class="faint" style="font-size:12px">Working on</span><a class="row link" style="color:inherit" href="' + href("issue/GRM-142") + '"><span class="key">GRM-142</span><span class="trunc" style="font-weight:600">Worker pairing by short-lived code</span></a><span class="grow"></span><button class="btn btn-ghost btn-sm only-phone"' + act("rail") + '>Queue</button><a class="btn btn-ghost btn-sm only-desk" href="' + href("issue/GRM-142") + '">Open issue</a></header>' +
      '<div class="stream" data-scroll="stream" data-stick><div class="stream-in">' + issueStream() + "</div></div>" + Dock() + "</section>";
  } else {
    var free = id === "mgmt" || t.state === "idle", ask = id === "launch", busy = t.state === "working";
    convo = '<section class="convo"><header class="vh" style="height:40px"><span class="faint" style="font-size:12px">' + (free ? "Free" : ask ? "Needs you" : busy ? "Working on" : "Waiting") + '</span><span class="trunc muted">' + (id === "mgmt" ? "Its last issue, GRM-120, waits on two others" : free ? "Nothing in its queue" : ask ? "LCH-12 waits for your review of the draft" : busy ? esc(t.issue + " · " + issueByKey(t.issue).title) : "GRM-138 waits on a limit until 14:20") + '</span><span class="grow"></span><button class="btn btn-ghost btn-sm only-phone"' + act("rail") + ">Queue</button></header>" +
      '<div class="stream"><div class="stream-in"><div class="empty" style="padding:64px 0 24px">' + teamAv(id, 64, free || busy ? null : "asleep") + "<h2>" + (free ? esc(t.lead) + " has nothing on its desk" : ask ? esc(t.lead) + " is waiting for you" : busy ? esc(t.lead) + " is working on " + t.issue : esc(t.lead) + " is waiting for a limit to reset") + "</h2><p>" + (free ? "Say what you need. Your first message becomes a new issue and " + esc(t.lead) + " starts on it." : busy ? "Run 1 started two minutes ago. Open the issue to follow it or to steer it. What you write here waits in the queue as a new issue." : ask ? "The second draft of the launch post is ready for your review on LCH-12. You can also give the team something else to do meanwhile." : "You can still give it work. It starts when Tomás's ChatGPT Pro resets at 14:20.") + "</p>" + (ask || busy ? '<a class="btn btn-outline" href="' + href("issue/" + t.issue) + '">Open ' + t.issue + "</a>" : "") + "</div></div></div>" +
      '<div class="dock"><div class="dock-in"><div class="composer"><label class="sr" for="composer2">Message</label><textarea id="composer2" rows="1" placeholder="Give ' + esc(t.name) + ' something to do"></textarea><div class="comp-f"><button class="btn btn-ghost btn-sm btn-icon">' + icon("attach") + '<span class="sr">Attach</span></button><div class="ctx"><span class="chip line">' + teamAv(id, 16) + esc(t.name) + '</span><span class="chip line only-desk">' + esc(t.harness) + " · " + esc(t.roster[0].model) + '</span><span class="chip line only-desk">' + esc(t.worker) + '</span><span class="chip line only-desk">' + icon(DATA.projects[t.project].repo ? "branch" : "folder", "sm") + esc(DATA.projects[t.project].name) + '</span></div><button class="btn btn-primary btn-sm"' + act("chat-new", id) + '>New issue <span class="only-desk" style="opacity:.6;font-weight:400">⏎</span></button></div></div><div class="hint only-desk">Opens a new issue for ' + esc(t.name) + ". The title is written from your first line.</div></div></div></section>";
  }
  return '<div class="teamchat" data-rail="' + (state.rail ? "open" : "closed") + '">' + QRail(id, t.issue) + convo + "</div>";
}
Actions.rail = function () { state.rail = !state.rail; };
Actions["chat-new"] = function (id) {
  var ta = document.getElementById("composer2"); var text = ta ? ta.value.trim() : "";
  if (!text) { if (ta) ta.focus(); return false; }
  DATA.issues.unshift({ key: "GRM-146", title: text.slice(0, 80), status: id === "mgmt" ? "working" : "queued", statusLabel: "In progress", team: id, project: "GRM", priority: "Medium", labels: [], by: "mira", updated: "now", run: "Run 1 starting" });
  toast("GRM-146 opened. " + team(id).lead + " is starting."); go("issue/GRM-146"); return false;
};
function TeamQueue(id) {
  var all = teamIssues(id), t = team(id);
  var now = all.filter(function (i) { return i.status === "working"; })[0];
  var next = all.filter(function (i) { return i.status === "queued"; });
  var waiting = all.filter(function (i) { return ["waiting", "review", "needs", "failed", "paused"].indexOf(i.status) >= 0; });
  // Core team's queue follows the state of its run on GRM-142: the cause that keeps it from running, and what the run waits for.
  var qc = id === "core" ? coreCause() : null, rs = id !== "core" ? null : state.run === "stopped" ? { st: "paused", label: "Stopped by you", what: "A stop holds until a person resumes it" } : RUNSTATE[state.run];
  return '<div class="page"><div class="page-in stack-v" style="gap:20px">' + (qc ? CantRun(qc, "GRM-142", undefined, qc.team ? ["Core team runs nothing until this is cleared.", "Core team cannot start anything yet."] : null) : "") +
    '<section><div class="sec-h">Now<span class="faint" style="font-weight:400">one issue at a time</span></div>' + (now ? '<a class="slot now" href="' + href("issue/" + now.key) + '">' + statusIcon(rs ? rs.st : "working") + '<span class="col"><span style="font-weight:600">' + esc(now.title) + '</span><span class="muted" style="font-size:12.5px">' + now.key + " · " + (rs ? esc(rs.label) + " · " + rs.what : esc(now.run)) + "</span></span>" + (rs ? "<span></span>" : '<span class="num faint">4m 12s</span>') + "</a>" : '<div class="slot"><span class="status st-idle">' + icon("st-idle") + '</span><span class="muted">' + (id === "web" ? "Nothing is running: the next issue waits on a limit until 14:20." : "Free. The next issue that arrives starts at once.") + "</span><span></span></div>") + "</section>" +
    '<section><div class="sec-h">Up next<span class="count">' + next.length + '</span><span class="faint" style="font-weight:400">by priority, then by how long it has waited</span></div>' + (next.length ? '<div class="block">' + next.map(function (i, n) {
      return '<a class="setrow" style="grid-template-columns:20px minmax(0,1fr) auto" href="' + href("issue/" + i.key) + '"><span class="pos">' + (n + 1) + '</span><span class="col"><span style="font-weight:500">' + esc(i.title) + '</span><span class="muted" style="font-size:12px">' + i.key + " · waiting " + i.updated + '</span></span><span class="chip line">' + i.priority + "</span></a>";
    }).join("") + "</div>" : '<p class="muted">Nothing is queued.</p>') + "</section>" +
    '<section><div class="sec-h">Not holding the team<span class="count">' + waiting.length + '</span><span class="faint" style="font-weight:400">each rejoins the queue when what it waits on arrives</span></div><div class="block">' + waiting.map(function (i) {
      return '<a class="setrow" style="grid-template-columns:20px minmax(0,1fr) auto" href="' + href("issue/" + i.key) + '">' + statusIcon(i.status) + '<span class="col"><span style="font-weight:500">' + esc(i.title) + '</span><span class="muted" style="font-size:12px">' + i.key + " · " + esc(i.run) + "</span></span><span></span></a>";
    }).join("") + "</div></section>" + FinishedRuns(id) + IssuesByStatus(id) + "</div></div>";
}

// Model and effort come from what the credential the team runs with offers (US-10.2).
function ModelField(id, sel) {
  var t = team(id), q = state.q.mdl || "", own = "The harness’s own", cred = "Claude Max on mira-mbp";
  if (q === "nocred") return '<div class="row"><select class="select" aria-label="Model" disabled><option>' + own + '</option></select><select class="select" style="width:140px" aria-label="Effort" disabled><option>' + own + '</option></select></div><p class="help">' + esc(t.name) + " has no credential for " + esc(t.harness) + " yet. Models can be chosen when it has one.</p>";
  if (q === "unread") return '<div class="row"><select class="select" aria-label="Model" disabled><option>' + esc(sel.model) + '</option></select><select class="select" style="width:140px" aria-label="Effort" disabled><option>' + sel.effort + '</option></select><button class="btn btn-outline btn-sm">Try again</button></div><p class="help">Could not read what the credential offers. The stored values stay as they are.</p>';
  var bad = q === "gone" || q === "refused";
  var modelOpts = [own, "Opus 5.5", "Sonnet 5.5", "Haiku 5.5"].map(function (m) {
    var label = q === "gone" && m === "Opus 5.5" ? m + " · not offered by " + cred : m;
    return "<option" + (m === sel.model ? " selected" : "") + ">" + label + "</option>";
  }).join("");
  var effOpts = [own, "low", "medium", "high"].map(function (e) { return "<option" + (e === sel.effort ? " selected" : "") + ">" + e + "</option>"; }).join("");
  var err = q === "gone" ? '<p class="help" style="color:var(--status-failed)">' + cred + " does not offer Opus 5.5. Pick one it offers, or the team’s runs do not start.</p>"
    : q === "refused" ? '<p class="help" style="color:var(--status-failed)">' + cred + " does not offer Opus 5.5 at high effort. Nothing was changed.</p>" : "";
  return '<div class="row"><select class="select" aria-label="Model"' + (bad ? ' aria-invalid="true"' : "") + ">" + modelOpts + '</select><select class="select" style="width:140px" aria-label="Effort">' + effOpts + "</select></div>" + err +
    '<p class="help">What ' + cred + " offers " + esc(t.harness) + ". A model or effort it does not offer is not in the list, so it cannot be chosen. Haiku 5.5 has no high effort: changing the model to it puts the effort back to the harness’s own.</p>";
}
function TeamRoster(id) {
  var t = team(id), sel = state.rosterSel && t.roster.filter(function (a) { return a.handle === state.rosterSel; })[0] || t.roster[1] || t.roster[0];
  var partial = t.harness !== "Claude Code";
  var tools = [["Shell", true, true], ["Read and write files", true, true], ["Git", true, true], ["Create issues for other teams", sel.handle === "lead", true], ["Team memory", sel.handle === "lead", true], ["Web search", sel.handle !== "qa", !partial]];
  return '<div class="page"><div class="page-in"><div class="roster"><div class="col" style="gap:2px">' + t.roster.map(function (a) {
    return '<button class="agent-row"' + (a.handle === sel.handle ? ' aria-current="true"' : "") + act("roster-sel", a.handle) + ">" + gremlinAv(a.name, 36) + '<span class="col"><b style="font-weight:600">' + esc(a.name) + "</b><small>" + esc(a.role) + '</small></span><span class="faint" style="font-size:12px">' + esc(a.model) + "</span></button>";
  }).join("") + '<button class="agent-row" style="color:var(--muted-foreground)"' + act("toast", "A new subagent was added to the roster") + '><span class="person" style="--s:36px">' + icon("plus") + "</span><span>Add a subagent</span><span></span></button></div>" +
    '<div class="block"><div class="block-h">' + gremlinAv(sel.name, 28) + "<h3 class=\"grow\">" + esc(sel.name) + '</h3><button class="btn btn-ghost btn-sm"' + act("toast", "New look for " + sel.name) + ">Re-roll the gremlin</button></div><div class=\"block-b\"><div class=\"form\">" +
    '<label for="r-name">Name</label><input id="r-name" class="input" value="' + esc(sel.name) + '">' +
    '<label for="r-role">Role</label><div><input id="r-role" class="input" value="' + esc(sel.role) + '"><p class="help">The handle <span class="mono">' + sel.handle + "</span> is what rules are addressed to.</p></div>" +
    '<label for="r-desc">What it does</label><div><textarea id="r-desc" class="area">' + (sel.handle === "lead" ? "Picks up every issue given to the team, plans it, calls the subagents, checks what they return, and submits the result." : sel.handle === "eng-manager" ? "Breaks an issue into steps, decides who takes each one, and checks the result against the plan before QA sees it." : sel.handle === "qa" ? "Tries to break the change. Runs the tests the developer did not think of and reports exactly what it ran." : sel.handle === "writer" ? "Writes the draft from the brief and the notes, and says what it left out and why." : sel.handle === "editor" ? "Reads the draft as a stranger would, cuts it, and checks every claim against its source." : "Writes the change and its tests, and hands back a summary of what changed and what it did not do.") + '</textarea><p class="help">' + esc(t.roster[0].name) + " reads this to decide when to call " + esc(sel.name) + ".</p></div>" +
    '<span class="lab">Disciplines</span><div class="row" style="flex-wrap:wrap;min-height:32px">' + sel.tags.map(function (g) { return '<span class="chip">' + g + "</span>"; }).join("") + '<button class="chip line">' + icon("plus", "sm") + 'Add</button><a class="link" style="font-size:12.5px;margin-left:auto" href="' + href("team/" + id + "/context") + '">See what ' + esc(sel.name) + " is told</a></div>" +
    '<label for="r-model">Model</label>' + ModelField(id, sel) +
    '<span class="lab">Tools</span><div>' + tools.map(function (x) {
      return '<label class="check"><input type="checkbox"' + (x[1] ? " checked" : "") + "><span>" + x[0] + (x[2] ? "" : ' <span class="badge warn">Not enforced by ' + esc(t.harness) + "</span>") + "</span></label>";
    }).join("") + (partial ? '<div class="callout warn" style="margin-top:8px">' + icon("alert") + "<span><b>" + esc(t.harness) + " enforces a subagent's tool limits only in part.</b> Limits marked “not enforced” are written into the subagent's instructions, but the harness will not stop a call." + (t.harness === "Codex CLI" ? " On Codex CLI the brief the lead gives a subagent is also not readable in the session." : "") + "</span></div>" : "") + "</div>" +
    '</div></div><div class="dlg-f"><span class="faint grow" style="font-size:12px">Changes apply from the team\'s next run.</span><button class="btn btn-ghost">Discard</button><button class="btn btn-primary"' + act("toast", "Roster saved. It applies from the next run.") + ">Save</button></div></div></div></div></div>";
}
Actions["roster-sel"] = function (h) { state.rosterSel = h; };
// The groups of Gremlet's tools a team can be given, by the names team.update takes, each with what it opens. Every team
// holds issues and delegation, and pull_requests comes with access to the project's repositories. The last two open nothing
// yet. A grant is written without a scope. One that was stored with a scope is shown as not limited by it.
var TEAM_GROUPS = [
  ["pull_requests", "Open, edit and read pull requests on the project’s repositories, with their checks, failed job logs, comments and review threads."],
  ["projects.manage", "Create and edit projects and their repositories."],
  ["teams.manage", "Hire teams into projects it can see, from scratch or from a template, and edit rosters and instructions."],
  ["staffing", "Hire under itself the teams its template lists, give them issues, and dismiss the ones hired on demand."],
  ["budgets.manage", "Set budgets of what is below it."],
  ["workers.read", "List workers and pools."],
  ["usage.read", "Read usage and budgets of what it can see."],
  ["routines.manage", "Create, edit, enable, disable and fire routines.", true],
  ["plugins.propose", "Propose a plugin, for a person to approve.", true]];
function ttHeld(id, g) {
  var k = id + ":" + g, on = (state.ttOn || {})[k];
  return on != null ? on : id === "mgmt" && ["projects.manage", "teams.manage", "staffing", "budgets.manage", "workers.read", "usage.read"].indexOf(g) >= 0;
}
Actions["tt-tick"] = function (a) {
  var p = a.split("|"), on = !ttHeld(p[0], p[1]);
  state.ttOn = state.ttOn || {}; state.ttOn[p[0] + ":" + p[1]] = on;
  toast(team(p[0]).name + (on ? " holds " : " no longer holds ") + p[1] + " from its next run.");
};
function TeamTools(id) {
  var acc = access(id), can = !isMember(), repo = acc === "write" || acc === "read";
  return '<div class="block"><div class="block-h"><h3>Which of Gremlet’s tools it holds</h3></div><p class="sx-note muted tt-lead">' + (can ? "" : "Owners and admins choose this. ") + 'Its lead gets the tools of every group that is ticked, from the team’s next run. Every team holds <code class="mono">issues</code> and <code class="mono">delegation</code>.</p><div class="tk-scopes tt-list">' +
    TEAM_GROUPS.map(function (g) {
      var via = g[0] === "pull_requests" && repo, on = via || ttHeld(id, g[0]), scoped = state.q.tools === "scoped" && g[0] === "staffing" && on;
      return '<label class="check' + (via || !can ? " off" : "") + '"><input type="checkbox" id="tt-' + g[0].replace(".", "-") + '"' + (on ? " checked" : "") + (via || !can ? " disabled" : act("tt-tick", id + "|" + g[0])) + '><span class="col"><code class="mono">' + g[0] + '</code><small class="muted">' + g[1] + "</small>" +
        (via ? '<small class="tk-elev">Comes with its repository access (' + acc + ")" + (acc === "read" ? ": the reading tools only." : ".") + "</small>" : "") +
        (g[2] ? '<small class="tk-elev">No tool uses it yet.</small>' : "") +
        (scoped ? '<small class="tk-elev">Stored with a scope, “team:core”. The scope limits nothing: the team holds the whole group.</small>' : "") + "</span></label>";
    }).join("") + "</div></div>";
}
function TeamSettings(id) {
  var t = team(id), b = t.budget, w = DATA.workers[t.worker], pr = DATA.projects[t.project];
  var slug = t.name.toLowerCase().replace(/[^a-z0-9]+/g, "-");
  return '<div class="page"><div class="page-in stack-v" style="max-width:720px">' + (t.staffing ? StaffingBlock(id) + StaffingMore(id) : "") +
    '<div class="block"><div class="block-h"><h3>Project</h3></div><div class="setrow"><span class="row">' + icon(pr.repo ? "branch" : "folder") + '<b style="font-weight:600">' + esc(pr.name) + '</b><span class="muted">· ' + (pr.repo ? esc(pr.repo) : "no repository") + '</span></span><a class="btn btn-outline btn-sm" href="' + href("project/" + pr.key) + '">Open project</a><span class="d">A team belongs to one project and takes only that project\'s issues. ' + (pr.repo ? "Its workspaces are checkouts of the project\'s repository." : "Its workspaces hold the project\'s Drive.") + " To have the same team in another project, hire it there from its template.</span></div></div>" + AccessBlock(id) +
    '<div class="block"><div class="block-h"><h3>Where it runs</h3></div><div class="setrow"><span><b style="font-weight:600">' + esc(t.worker) + '</b> <span class="muted">· ' + w.kind + " · " + w.isolation + '</span></span>' + MoveRowBtn(id) + '<span class="d">Sessions and workspaces follow the team. A login does not: the team runs on the login of the worker it moves to, or on the organization\'s key.' + MoveRowWho(id) + "</span></div>" + LastMove(id) +
    '<div class="setrow"><span>Runs with</span><span class="muted">' + esc(t.account.worker) + "'s " + esc(t.account.label) + '</span><span class="d">The login of the worker it runs on. On a worker that is not signed in to ' + esc(t.harness) + ", the organization's key for it. Its limit: " + t.account.used + "% of the " + t.account.window + ", resets " + t.account.resets + " (seen " + t.account.seen + ").</span></div>" +
    '<div class="setrow"><span>Harness</span><span class="muted">' + esc(t.harness) + " " + t.harnessVersion + '</span><span class="d">Every agent of the team runs on it. Rules and memory do not depend on the harness; sessions do.</span></div>' + CompactRow(id) + "</div>" +
    '<div class="block"><div class="block-h"><h3>Who pays and who it answers to</h3></div><div class="setrow"><span>Responsible member</span><span class="row">' + personAv(t.responsible, 20) + esc(person(t.responsible).name) + '</span><span class="d">Usage is counted against this person unless an issue has another responsible member.</span></div><div class="setrow"><span>Reports to <b style="font-weight:600">' + esc(t.reportsTo) + '</b></span>' + (isMember() ? "<span></span>" : '<button class="btn btn-outline btn-sm"' + act("dialog", "reports-to") + ' data-arg2="' + id + '">Change</button>') + '<span class="d">Work comes down from there as issues, and what blocks this team goes back up. <a class="link" href="' + href("project/" + pr.key) + '">See it in ' + esc(pr.name) + '’s tree</a></span></div></div>' +
    '<div class="block"><div class="block-h"><h3 class="grow">Budget</h3><button class="btn btn-outline btn-sm"' + act("dialog", "raise") + '>Change</button></div><div class="block-b col" style="gap:6px"><span class="row"><b class="num" style="font-size:16px">' + b.used + " of " + b.limit + " " + b.unit + '</b><span class="muted">of run time this week</span></span><span class="meter' + (b.used / b.limit >= 0.8 ? " warn" : "") + '"><i style="width:' + Math.round((b.used / b.limit) * 100) + '%"></i></span><span class="faint" style="font-size:12px">You are told at 50% and 80%. At 100% the team is paused until someone raises the limit. A team cannot raise its own budget.</span></div></div>' +
    '<div class="block"><div class="block-h"><h3>What it may do without asking</h3></div><div class="setrow"><span>Inside its workspace</span><span class="chip">Free</span><span class="d">Files, commands, commits, branches, drafts.</span></div><div class="setrow"><span>Merge, publish, send, deploy, delete</span><span class="chip">Asks first</span><span class="d">Anything that leaves the workspace or cannot be undone.</span></div><div class="setrow"><span>Hire teams, change budgets or rules</span><span class="chip">Asks first</span><span class="d">' + (id === "mgmt" ? "Management holds the management tools." : "This team does not hold the management tools.") + "</span></div></div>" + TeamTools(id) +
    SeenByBlock("team", id) +
    '<div class="block"><div class="block-h"><h3>Template</h3></div><div class="setrow"><span>Hired from</span><span class="muted">' + esc(t.template) + ' template</span><span class="d">Hiring made a copy. Later changes to the template do not reach this team, and changes here do not reach the template.</span></div><div class="setrow"><span>Save this team as a template</span><button class="btn btn-outline btn-sm"' + act("dialog", "save-template") + ' data-arg2="' + id + '">Save as a template</button><span class="d">Lead, roster, instructions and the rules the team owns, as a new template or as the next version of the one it was hired from. Secrets and memory are left out. The template belongs to Gremlet HQ, so it can be hired into any project.</span></div><div class="setrow"><span>Export as a file</span><button class="btn btn-outline btn-sm"' + act("dialog", "export-template") + ' data-arg2="' + id + '">Export</button><span class="d">The same package as a file, for another Gremlet.</span></div></div>' +
    (isMember() ? "" : '<div class="block"><div class="block-h"><h3>Archive</h3></div><div class="setrow"><span>Archive ' + esc(t.name) + '</span><button class="btn btn-outline btn-sm" style="color:var(--destructive)"' + act("dialog", "archive-team") + ' data-arg2="' + id + '">Archive…</button><span class="d">The team leaves the lists and takes no new work. Its issues, conversations and sessions are kept. It is not brought back.</span></div></div>') + "</div></div>";
}

// ---- staffing: what a managing team may hire by itself ----
function StaffingBlock(id) {
  var t = team(id), sf = t.staffing, mode = state.staffMode || sf.mode;
  var modes = [["off", "Only people hire"], ["propose", "Proposes each hire"], ["auto", "Hires inside the limits"]];
  var say = { off: t.name + " gives work to the teams it has. Hiring is done by people.", propose: t.name + " asks for each team it wants. Nothing is hired until a person approves the ask.", auto: t.name + " gives each issue to a free team of its subtree, or hires another from the template to work in parallel. Inside the ranges it does not ask. At the top of a range it asks you first." }[mode];
  return '<div class="block"><div class="block-h"><h3 class="grow">Staffing</h3><span class="seg seg-stack" role="group" aria-label="Who hires under ' + esc(t.name) + '">' + modes.map(function (m) { return '<button aria-pressed="' + (mode === m[0]) + '"' + act("staff-mode", m[0]) + ">" + m[1] + "</button>"; }).join("") + '</span></div><div class="setrow"><span class="d" style="grid-column:1 / -1">' + say + "</span></div>" +
    (mode === "off" ? "" : sf.ranges.map(function (r) {
      var full = r.now >= r.max;
      return '<div class="setrow one-col rng"><span class="col"><b style="font-weight:600">' + r.name + ' teams</b><span class="muted" style="font-size:12.5px">in ' + esc(DATA.projects[r.project].name) + " · " + r.now + " now" + (full ? " · at the top of the range" : " · room for " + (r.max - r.now) + " more") + '</span><span class="faint" style="font-size:12px">From the <a class="link" href="' + href("settings/templates", { tpl: "org" }) + '">Product organization</a> template, version 1. The numbers are the template’s.</span></span><span class="row" style="gap:8px;flex-wrap:wrap"><span class="chip line">' + r.min + " standing · up to " + r.max + "</span>" + (isMember() ? "" : '<button class="btn btn-outline btn-sm"' + act("dialog", "hire-one") + ' data-arg2="' + id + "|" + ({ Development: "dev", Writing: "writing" }[r.name] || "dev") + '">Hire one</button>') + "</span></div>";
    }).join("") +
    '<div class="setrow one-col"><span>Budget</span><span class="muted">Carved for each hire</span><span class="d">Each hire carves a budget for the new team from what ' + esc(t.name) + ' has left, shown below. When nothing is left, hiring stops and ' + esc(t.name) + ' asks.</span></div>' +
    '<div class="setrow one-col"><span>Hired teams run on</span><span class="muted">' + esc(sf.runAs) + '</span><span class="d">The person responsible for ' + esc(t.name) + " is also responsible for a team it hires. A run is paid by the member responsible for its issue, as for any team. If the pool is busy, the hire goes ahead and its first run waits its turn.</span></div>" +
    '<div class="setrow one-col"><span>Dismissal</span><span class="muted">After ' + sf.idle + ' with no open issue</span><span class="d">Only teams hired on demand, and never below the standing number. Their issues, conversations and sessions are kept.</span></div>') + "</div>";
}
Actions["keep-team"] = function (id) { toast(team(id).name + " is a standing team now. It is no longer dismissed when idle."); };
Actions["staff-mode"] = function (m) { state.staffMode = m; toast("Applies from the next issue the team takes up"); };

// ---- hire: instantiate a template here (under a team, in a project) ----
function TemplateTree(id) {
  var x = template(id), root = x.root ? template(x.root) : x;
  var row = function (t, range, sub) {
    return '<div class="tt-row' + (sub ? " sub" : "") + '">' + gremlinAv(t.lead, 28) + '<span class="col"><b style="font-weight:600">' + t.name + ' team</b><span class="muted trunc" style="font-size:12px">' + t.roles + "</span></span>" + '<span class="chip line">' + (range || "1") + "</span></div>";
  };
  return '<div class="tt">' + row(root, null, false) + (x.children || []).map(function (c) { return row(template(c.tpl), c.min + " at the start · up to " + c.max, true); }).join("") + "</div>";
}
Dialogs.hire = function (arg) {
  if (arg && DATA.projects[arg]) { state.hireProject = arg; state.hireParent = null; state.dialog.arg = null; }
  var s = state.hireStep || Number(state.q.step) || 1, tpl = state.hireTpl || state.q.tpl || "dev";
  var pk = state.hireProject || "GRM", pr = DATA.projects[pk];
  var T = template(tpl) || template("dev"), tree = !!T.children, blank = tpl === "blank";
  var boss = state.hireParent != null ? state.hireParent : (pr.staffedBy && !tree ? pr.staffedBy : "");
  var bossName = boss ? team(boss).name : "you";
  var first = tree ? T.children.reduce(function (n, c) { return n + c.min; }, 0) : 0;
  var name = { dev: "Core team 3", mgmt: "Management 2", writing: "Docs team", org: "Management" }[T.id];
  var crew = { dev: ["Pivot", "Hinge", "Spoke", "Clasp"], mgmt: ["Flint", "Dial", "Gauge", "Nub"], writing: ["Inkwell", "Smudge", "Serif"], org: ["Flint", "Dial", "Gauge", "Nub", "Pivot", "Hinge", "Spoke", "Clasp"] }[T.id];
  var b = "";
  if (s === 1) {
    b = '<div class="form"><label for="h-project">Project</label><div><select id="h-project" class="select">' + Object.keys(DATA.projects).map(function (k) { return '<option value="' + k + '"' + (k === pk ? " selected" : "") + ">" + esc(DATA.projects[k].name) + " · " + (DATA.projects[k].repo ? esc(DATA.projects[k].repo) : "no repository") + "</option>"; }).join("") + '</select><p class="help">The team works only in this project: ' + (pr.repo ? "in checkouts of " + esc(pr.repo) : "in the project\'s Drive") + ", on this project\'s issues, under its rules.</p></div>" +
      '<label for="h-parent">Reports to</label><div><select id="h-parent" class="select"><option value=""' + (boss ? "" : " selected") + ">Nobody: it reports to you</option>" + Object.keys(DATA.teams).filter(function (id) { return kids(id).length || team(id).staffing || boss === id; }).map(function (id) { return '<option value="' + id + '"' + (boss === id ? " selected" : "") + ">" + esc(team(id).name) + " · " + esc(DATA.projects[team(id).project].name) + "</option>"; }).join("") + '</select><p class="help">Work comes down from there as issues. A managing team gives work only to the teams under it.</p></div></div>' +
      '<div class="hire-cols"><div class="col" style="gap:6px"><div class="sec-h" style="margin:0">Start from</div>' + BlankPick(tpl) + DATA.templates.map(function (x) {
        var used = x.children ? 0 : templateUses(x.name).filter(function (id) { return team(id).project === pk; }).length;
        return '<button class="pick tight" aria-pressed="' + (tpl === x.id) + '"' + (tpl === x.id ? " autofocus" : "") + act("hire-tpl", x.id) + ">" + gremlinAv(x.lead, 28) + '<span class="col"><b style="font-weight:600">' + x.name + (x.children ? "" : " team") + '</b><small class="trunc">' + x.roles + "</small></span>" + (x.children ? '<span class="chip line">Tree</span>' : used ? '<span class="chip line">' + used + " here</span>" : '<span class="faint" style="font-size:12px">' + (x.builtin ? "Built in" : "Yours") + "</span>") + "</button>";
      }).join("") + '<div class="row" style="gap:8px"><button class="btn btn-ghost btn-sm"' + act("dialog", "import") + ">" + icon("file", "sm") + 'From a file</button></div></div>' +
      '<div class="col" style="gap:6px"><div class="sec-h" style="margin:0">This hires</div>' + (blank ? BlankHires(pr, bossName) : TemplateTree(T.id) + '<p class="muted" style="font-size:12.5px">' + (tree ? (1 + first) + " teams now, in " + esc(pr.name) + ", reporting to " + bossName + ". " + template(T.root).name + " may hire the rest on demand, inside these ranges, without asking." : "One team, in " + esc(pr.name) + ", reporting to " + bossName + "." + (boss && team(boss).staffing ? " " + esc(team(boss).name) + " can also hire this kind of team by itself, inside its ranges." : "")) + "</p>") + "</div></div>";
  } else if (s === 2 && blank) {
    b = BlankSetup(pk, pr, boss);
  } else if (s === 2) {
    b = '<div class="form"><label for="h-name">Name</label><input id="h-name" class="input" value="' + name + '">' +
      '<label for="h-harness">Harness</label><div><select id="h-harness" class="select"><option>Codex CLI</option><option>oh-my-pi</option><option>Claude Code</option></select><p class="help">Every agent of the team runs on it.' + (tree ? " The teams under it start on the same harness; change it per team after hiring." : "") + "</p></div>" +
      '<label for="h-worker">Runs on</label><div><select id="h-worker" class="select"><option>atlas · server · 4 of 8 slots free</option><option>mira-mbp · your laptop</option><option>Pool: ' + pr.pool + " · " + esc(pr.name) + '\'s default</option></select></div>' + HireAccessRow(pr, T) +
      '<label for="h-resp">Responsible</label><div><select id="h-resp" class="select"><option>Mira Kovač (you)</option><option>Tomás Herrera</option></select><p class="help">Usage is counted against this person unless an issue has another responsible member.' + (tree ? " The teams " + template(T.root).name + " hires later get the same responsible member." : "") + "</p></div>" +
      '<label for="h-budget">Budget</label><div class="row"><input id="h-budget" class="input" style="width:90px" value="20"><span class="muted">hours of run time a week</span></div></div>' +
      '<div class="callout warn">' + icon("st-needs") + '<span><b>atlas has no credential for Codex CLI.</b> The team can be hired now, but it cannot run until this worker is signed in to Codex CLI or the organization has a key for it. <button class="link"' + act("dialog", "signin") + ' data-arg2="Codex CLI|atlas">Sign atlas in</button> · <a class="link" href="' + href("settings/api-keys") + '">Set the key</a></span></div>';
  } else {
    b = '<dl class="facts"><dt>' + (tree ? "Teams" : "Team") + "</dt><dd>" + (tree ? name + " and " + first + " team under it now, from the " + T.name + " template" : name + ", from the " + T.name + " template") + "</dd><dt>Project</dt><dd>" + esc(pr.name) + " · " + (pr.repo ? "works in checkouts of " + esc(pr.repo) : "works in the project\'s Drive") + "</dd><dt>Reports to</dt><dd>" + (boss ? esc(team(boss).name) : "You") + '</dd><dt>Roster</dt><dd class="row" style="gap:6px;flex-wrap:wrap">' + crew.map(function (n) { return gremlinAv(n, 22); }).join("") + '<span class="muted">' + (tree ? "8 agents in 2 teams" : T.roles) + "</span></dd>" + (tree ? "<dt>On demand</dt><dd>" + template(T.root).name + " may hire up to " + T.children.map(function (c) { return c.max + " " + template(c.tpl).name.toLowerCase(); }).join(" and ") + " teams in all, without asking</dd>" : "") + "<dt>Harness</dt><dd>Codex CLI on atlas, in containers</dd><dt>Runs with</dt><dd>atlas's Codex CLI login once it is signed in, or the organization's key once it has one</dd><dt>Pays</dt><dd>Mira Kovač · she is responsible, and usage is counted against her</dd><dt>Budget</dt><dd>20 hours of run time a week, inside " + esc(pr.name) + "\'s " + pr.budget.split(" of ")[1] + "</dd><dt>Rules</dt><dd>4 rules come with the template. " + esc(pr.name) + "\'s rules apply on top" + (pr.repo && T.id !== "writing" ? "; the repository\'s AGENTS.md applies because the team is tagged engineering." : ".") + "</dd></dl>" +
      HirePreview(T, pk, boss) + '<p class="faint" style="font-size:12px">You can rename the gremlins and edit the roster after hiring. What is hired is a copy of the template: changing one later does not change the other.</p>';
  }
  return '<div class="dialog' + (s !== 2 ? " wide" : "") + '" role="dialog" aria-modal="true" aria-labelledby="h-h"><div class="dlg-h"><h2 id="h-h"' + (s === 3 ? ' tabindex="-1" autofocus style="outline:none"' : "") + '>Hire into ' + esc(pr.name) + '</h2><span class="grow"></span><span class="steps"><span class="' + (s === 1 ? "on" : "") + '">Template</span>' + icon("right", "sm") + '<span class="' + (s === 2 ? "on" : "") + '">Setup</span>' + (blank ? "" : icon("right", "sm") + '<span class="' + (s === 3 ? "on" : "") + '">Review</span>') + '</span></div><div class="dlg-b">' + b + '</div><div class="dlg-f">' + (s > 1 ? '<button class="btn btn-ghost"' + act("hire-step", s - 1) + ">Back</button>" : '<button class="btn btn-ghost"' + act("close-dialog", "force") + ">Cancel</button>") + '<span class="grow"></span>' + (blank && s === 2 ? BlankHireButton() : s < 3 ? '<button class="btn btn-primary"' + act("hire-step", s + 1) + ">Continue</button>" : '<button class="btn btn-primary"' + act("hire-done", name + (tree ? " and its first team are" : " is") + " hired into " + pr.name) + ">Hire " + name + (tree ? " and " + first + " team" : "") + "</button>") + "</div></div>";
};
Actions["hire-tpl"] = function (t) { state.hireTpl = t; };
Actions["hire-step"] = function (n) { state.hireStep = Number(n); };
Actions["hire-done"] = function (text) { state.dialog = null; state.hireStep = 1; toast(text + ". atlas needs a credential for Codex CLI before the first run."); };
document.addEventListener("change", function (ev) {
  if (ev.target.id === "h-project") { state.hireProject = ev.target.value; state.hireParent = null; render(); }
  if (ev.target.id === "h-parent") { state.hireParent = ev.target.value; render(); }
});

// Moving a team to another worker is in screens-move.js.
