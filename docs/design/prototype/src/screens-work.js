// Issues list and board, every other issue, the panes of the issue view, new issue, command palette.
var GROUPS = [["needs", "Needs you"], ["working", "In progress"], ["waiting", "Waiting"], ["review", "In review"], ["failed", "Blocked"], ["queued", "Todo"], ["paused", "Paused"], ["backlog", "Backlog"], ["done", "Done"]];
function IssueRow(i) {
  return '<a class="lrow2" href="' + href("issue/" + i.key) + '">' + statusIcon(i.status) + '<span class="key">' + i.key + '</span><span class="trunc" style="font-weight:500">' + esc(i.title) + "</span>" +
    '<span class="runline trunc">' + esc(i.run) + '</span><span class="hide-phone">' + (i.team ? teamAv(i.team, 20) : '<span class="person" style="--s:20px;opacity:.5">?</span>') + "</span><time>" + i.updated + "</time></a>";
}
function IssueGroups(items) {
  if (typeof liveIssue === "function") items = items.map(liveIssue);
  return '<div class="page" data-scroll="issues">' + GROUPS.map(function (g) {
    var list = items.filter(function (i) { return i.status === g[0]; });
    return list.length ? '<div class="group-h">' + statusIcon(g[0]) + g[1] + '<span class="count">' + list.length + "</span></div>" + list.map(IssueRow).join("") : "";
  }).join("") + "</div>";
}
Screens.issues = {
  title: "Issues",
  render: function () {
    var f = state.q.team, pj = state.q.project || (f && team(f) ? team(f).project : null), view = state.q.view || "list";
    var items = state.scenario === "empty" ? [] : DATA.issues.filter(function (i) { return (!f || i.team === f) && (!pj || i.project === pj); });
    var body;
    if (state.scenario === "error") {
      body = '<div class="empty" role="alert">' + icon("alert") + "<h2>Could not load the issues</h2><p>The instance at gremlet.example.org did not answer. Teams keep working; this page will catch up when it does.</p><button class=\"btn btn-outline\"" + act("set-scenario", "normal") + '>Try again</button><p class="faint mono" style="font-size:11.5px">504 from /api/v1/issues · request 01JE3QK7 · 14:06:12</p></div>';
    } else if (state.scenario === "loading") {
      body = '<div class="page">' + [0, 1, 2, 3, 4, 5].map(function (n) { return '<div class="lrow2"><span class="skel" style="width:14px;height:14px;border-radius:50%"></span><span class="skel" style="height:10px"></span><span class="skel" style="height:11px;width:' + (40 + n * 9) + '%"></span><span></span><span></span><span></span></div>'; }).join("") + "</div>";
    } else if (!items.length) {
      body = '<div class="empty">' + gremlinAv("Gremlet", 56, { mood: "asleep" }) + "<h2>No issues here yet</h2><p>An issue is a piece of work and the conversation about it. Write one sentence and give it to a team.</p><button class=\"btn btn-primary\"" + act("dialog", "new-issue") + ">New issue</button></div>";
    } else if (view === "board") {
      body = '<div class="board">' + GROUPS.filter(function (g) { return ["needs", "working", "waiting", "review", "failed", "queued", "done"].indexOf(g[0]) >= 0; }).map(function (g) {
        var list = items.filter(function (i) { return i.status === g[0] || (g[0] === "queued" && (i.status === "paused" || i.status === "backlog")); });
        return '<section class="bcol" aria-label="' + g[1] + '"><div class="bcol-h">' + statusIcon(g[0]) + g[1] + '<span class="count">' + list.length + "</span></div>" + list.map(function (i) {
          return '<a class="bcard" href="' + href("issue/" + i.key) + '"><span class="row"><span class="key">' + i.key + '</span><span class="grow"></span>' + (i.team ? teamAv(i.team, 18) : "") + '</span><span style="font-weight:500">' + esc(i.title) + '</span><span class="muted" style="font-size:12px">' + esc(i.run) + "</span></a>";
        }).join("") + "</section>";
      }).join("") + "</div>";
    } else {
      body = IssueGroups(items);
    }
    var vq = function (q) { if (view === "board") q.view = "board"; return q; };
    var chip = function (label, on, q) { return '<a class="chip' + (on ? "" : " line") + '" href="' + href("issues", vq(q)) + '">' + label + "</a>"; };
    return ScenarioBanner() + '<header class="vh"><h1>Issues</h1><span class="grow"></span><span class="seg only-desk"><button aria-pressed="' + (view === "list") + '"' + act("go", "issues") + ">" + icon("list", "sm") + 'List</button><button aria-pressed="' + (view === "board") + '"' + act("issues-view", "board") + ">" + icon("board", "sm") + "Board</button></span>" +
      '<button class="btn btn-primary"' + act("dialog", "new-issue") + ">" + icon("plus", "sm") + 'New issue <span class="only-desk" style="opacity:.6;font-weight:400">C</span></button></header>' +
      '<div class="toolbar">' + chip("All projects", !pj, {}) + Object.keys(DATA.projects).map(function (k) { return chip(icon(DATA.projects[k].repo ? "branch" : "folder", "sm") + esc(DATA.projects[k].name), pj === k && !f, { project: k }); }).join("") +
      (pj ? '<span class="sep"></span>' + projectTeams(pj).map(function (id) { return chip(teamAv(id, 14) + esc(team(id).name), f === id, { project: pj, team: id }); }).join("") : "") +
      '<span class="grow"></span><button class="btn btn-ghost btn-sm only-desk">' + icon("filter", "sm") + "Filter</button></div>" + body;
  },
};
Actions["issues-view"] = function (v) { go("issues", { view: v }); return false; };

function ScenarioBanner() {
  var h = "";
  if (state.stopAll) h += '<div class="banner bad" role="alert">' + icon("st-paused") + '<span class="grow"><b>All teams are paused.</b> You paused Gremlet HQ at 14:06. Runs were stopped with their sessions saved; nothing starts until you resume.</span><button class="btn btn-outline btn-sm"' + act("resume-all") + ">Resume all</button></div>";
  if (state.scenario === "offline") h += '<div class="banner" role="status">' + icon("wifi") + '<span class="grow"><b>You are offline.</b> This is what Gremlet knew at 14:06. Teams keep working. What you write stays in the box until you are back.</span></div>';
  return h;
}
Actions["resume-all"] = function () { state.stopAll = false; toast("All teams resumed"); };

// ---- every issue that is not GRM-142 ----
function IssueOther(i) {
  var t = i.team ? team(i.team) : null;
  var lead = t ? t.lead : "Gremlet";
  var h = "", bar = "", ph = "Message " + (t ? t.name : "a team") + " about " + i.key, hint = "Starts a run on this issue.", send = "Send";
  var opener = i.by.length < 6 && person(i.by) ? personMsg(i.by, "Mon 11:02", "<p>" + esc(i.title) + ".</p>") : agentMsg("Sprocket", "Management · created this issue", "Mon 16:40", "<p>" + esc(i.title) + ". Details are in the parent issue.</p>");
  h += opener + (i.team && i.key !== "GRM-140" ? AssignedLine(AssignedHow(i)[0]) : "");
  if (i.key === "GRM-140") {
    var story = IntakeStory(i); h += story[0]; bar = story[1]; hint = story[2];
  } else if (i.status === "waiting" && i.team === "mgmt") {
    h += agentMsg(lead, t.name + " lead", "10:58", "<p>Two of Web team’s issues are stuck, and Core team and Core team 2 are busy. I am asking for a fourth development team. You said no to a laptop, so this revision puts it on atlas.</p>") + HireCard(hire("H-7"), DATA.inbox.filter(function (n) { return n.id === "n7"; })[0]);
    h += RefusedWrite();
    h += runDiv(4, "a finished sub-issue", "13:58", "1m 12s · 19k tokens", status("waiting", "Waiting on 2 issues"));
    h += agentMsg(lead, t.name + " lead", "14:00", "<p>GRM-137 is merged, so the change feed is done. Pairing is split in two: the code flow (GRM-142, Core team is on it now) and the fingerprint on the confirm screen (GRM-143, queued behind it). I will check both when they finish and then ask you to try pairing your laptop.</p>");
    h += StuckBelow(i.key);
    bar = (state.answered.n7 ? "" : '<div class="needbar">' + status("needs", "Needs you") + '<span class="grow trunc">Answer hire request H-7: a 4th development team</span><a class="btn btn-outline btn-sm" href="#ask-n7"' + act("scroll-ask") + ">Show</a></div>") + '<div class="runbar">' + status("waiting", "Waiting") + '<span class="what grow trunc">on <a class="link" href="' + href("issue/GRM-142") + '">GRM-142</a> (' + (coreCause() ? (coreCause().person ? "cannot run" : "held for now") : "in progress") + ') and <a class="link" href="' + href("issue/GRM-143") + '">GRM-143</a> (queued) · Management is free for other work</span></div>';
  } else if (i.status === "waiting") {
    h += runDiv(2, "your comment", "13:40", "3m 50s · 52k tokens", status("waiting", "Waiting on a limit"));
    h += agentMsg(lead, t.name + " lead", "13:44", "<p>The list and the one-tap answers work at 390 px. The two-step confirm for merges is half done.</p>");
    h += '<div class="notice">' + icon("st-waiting") + "<span>Run 2 ended at 13:44: tomas-mbp's ChatGPT Pro reached its 5-hour limit. It resumes by itself at 14:20, and nobody is asked.</span></div>";
    bar = '<div class="runbar">' + status("waiting", "Waiting on a limit") + '<span class="what grow trunc">tomas-mbp\'s ChatGPT Pro resets at 14:20 (seen 13:44)</span></div>';
    hint = "Sent now. Cog reads it when the run resumes at 14:20.";
  } else if (i.status === "failed") {
    h += runDiv(2, "a retry", "13:18", "14s", status("failed", "Failed"));
    h += '<div class="ask" style="box-shadow:inset 0 0 0 1px color-mix(in oklab,var(--status-failed) 55%,var(--border))"><div class="ask-h" style="color:var(--status-failed)">' + icon("st-failed", "sm") + 'Run failed<span class="muted" style="font-weight:400">2 of 2 attempts</span></div><div class="ask-b"><h3>Codex CLI exited with code 1 after 14 seconds</h3><div class="pre">error: thread 0198c2e4 not found in /workspace/.codex/sessions\nhint: the session file is not in this workspace</div>' +
      '<p class="muted" style="font-size:12.5px">Nothing was changed in the workspace. The session on the platform is intact.</p><div class="ask-f"><a class="btn btn-outline" href="' + href("issue/" + i.key, { pane: "session" }) + '">Open the session</a><span class="grow"></span><button class="btn btn-outline"' + act("toast", "Continuing in a new session seeded from the transcript") + '>Continue in a new session</button><button class="btn btn-primary"' + act("toast", "Run 3 started") + ">Retry</button></div></div></div>";
    bar = '<div class="runbar">' + status("failed", "Blocked") + '<span class="what grow trunc">The last run failed. Tomás was told.</span></div>';
  } else if (i.status === "review") {
    h += runDiv(3, "a CI result", "12:55", "1m 40s · 22k tokens", status("review", "Waiting on review"));
    h += agentMsg(lead, t.name + " lead", "12:57", "<p>The budget bar is on the team page: neutral up to 80%, amber from 80%, red and a pause notice at 100%. Checks pass. Submitted for review.</p>");
    h += '<div class="card deliv"><span class="ico">' + icon("pr") + '</span><div class="col"><span style="font-weight:600">Budget bar on the team page</span><span class="muted" style="font-size:12.5px"><span class="mono">gremlet#30</span> · Ready · <span style="color:var(--diff-add)">+188</span> <span style="color:var(--diff-del)">−12</span> · 5 of 5 checks passed</span></div><span class="chip">' + teamAv("mgmt", 16) + "Management reviews</span></div>";
    bar = '<div class="runbar">' + status("review", "In review") + '<span class="what grow trunc">Management reviews gremlet#30 · Web team is free for other work</span></div>';
  } else if (i.status === "needs") {
    h += runDiv(2, "your comment", "12:50", "5m 08s · 61k tokens", status("needs", "Needs you"));
    h += agentMsg(lead, t.name + " lead", "12:56", "<p>Second draft is in. I rewrote the opening around one person running a company of gremlins, and took pricing out until the hosted plan is decided.</p>");
    h += '<div class="card" style="margin-left:40px;overflow:hidden"><div class="block-h">' + icon("file") + '<h3 class="grow">launch/post.md</h3><span class="chip line">Rendered</span><span class="chip line">Changes since draft 1</span></div><div class="block-b prose" style="font-size:14px"><h3 style="font-size:17px;margin-bottom:8px">A company of gremlins</h3><p>You already pay for the agents. What you do not have is a company for them to work in: somewhere work is handed out, checked, paid for, and stopped when it should stop.</p><p class="muted">Gremlet is that company. You install it once, connect your machines, and hire teams…</p></div></div>';
    h += AskCard(DATA.inbox[2]);
    bar = state.answered.n3 ? "" : '<div class="needbar">' + status("needs", "Needs you") + '<span class="grow trunc">Review the second draft of the launch post</span></div>';
  } else if (i.status === "working") {
    if (t.onDemand) h += '<div class="notice">' + icon("bolt") + "<span>" + esc(t.onDemand.by) + " of " + esc(team(t.onDemand.byTeam).name) + " hired " + esc(t.name) + " for this issue " + t.onDemand.ago + ": Core team had two issues queued behind GRM-142, and the staffing range had room for one more development team.</span></div>";
    h += runDiv(1, "the issue being assigned", "14:04", "2m · 11k tokens", status("working", "Working"));
    h += agentMsg(lead, t.name + " lead", "14:04", "<p>Picked up. " + esc(t.roster[2] ? t.roster[2].name : lead) + " is reading how the sign-in dialog starts the harness before changing anything.</p>");
    bar = '<div class="runbar">' + status("working", "Working") + '<span class="what grow trunc">' + esc(i.run) + "</span></div>";
    hint = "Steers the run. " + lead + " reads it after its current step."; send = "Steer";
  } else if (i.status === "queued") {
    var pos = i.key === "GRM-143" ? "Next" : "2nd";
    var qc = i.team === "core" ? coreCause() : null;
    h += qc && qc.team ? CantRun(qc, i.key) : '<div class="notice">' + icon("st-queued") + "<span>Not started. " + pos + " in " + t.name + "'s queue: a team works on one issue at a time, by priority and then by age.</span></div>";
    bar = '<div class="runbar">' + status("queued", "Queued") + '<span class="what grow trunc">' + pos + " in " + t.name + '\'s queue, behind GRM-142</span><a class="btn btn-ghost btn-sm" href="' + href("team/" + i.team + "/issues") + '">See the queue</a></div>';
    if (qc && qc.team) bar = '<div class="runbar">' + status(qc.person ? "paused" : "waiting", qc.person ? "Cannot start" : "Waiting") + '<span class="what grow trunc">' + qc.say + "</span>" + causeBtn(qc) + "</div>";
    hint = t.lead + " reads this when the team gets to this issue."; ph = "Add to " + i.key + " before " + t.name + " starts";
  } else if (i.status === "done") {
    h += runDiv(4, "a merge", "11:02", "40s · 9k tokens", status("done", "Finished"));
    h += agentMsg(lead, t.name + " lead", "11:03", "<p>Merged by Tomás. The change feed streams over server-sent events and resumes from a cursor. Closing this issue.</p>");
    bar = '<div class="runbar">' + status("done", "Done") + '<span class="what grow trunc">Closed 3 hours ago · the workspace was released</span></div>';
    hint = "Sending reopens this issue and starts a run."; send = "Reopen and send";
  } else if (i.status === "paused") {
    h += '<div class="notice">' + icon("st-paused") + "<span>Tomás paused this issue on Sunday at 18:20. Nothing runs on it until someone resumes it.</span></div>";
    var member = state.q.as === "member";
    h += CantRun({ person: true, say: "Web team is moving to atlas, which has neither a login for Codex CLI nor the organization's key for it.", who: "Tomás, who manages atlas's logins,", btn: ["Sign in", "dialog", "signin", "Codex CLI|atlas"] }, i.key, member ? false : undefined) +
      (member ? '<p class="faint demo-note">For the demo: this is what a member who cannot clear it sees. An owner or admin gets a Sign in button here.</p>' : "");
    bar = '<div class="runbar">' + status("paused", "Paused by Tomás") + '<span class="what grow">Held until someone resumes it</span><button class="btn btn-outline btn-sm"' + act("toast", "Resumed. Web team has it in its queue.") + ">" + icon("play", "sm") + "Resume</button></div>";
    hint = "Sent now. Read when the issue is resumed.";
  } else {
    h += '<div class="ask" style="box-shadow:inset 0 0 0 1px var(--border)"><div class="ask-b"><h3>Nobody is working on this yet</h3><p class="muted" style="font-size:12.5px">Give it to a team of ' + esc(DATA.projects[i.project].name) + ' and its lead picks it up. Only this project\'s teams can take it.</p><div class="ask-f">' + projectTeams(i.project).map(function (id) { return '<button class="btn btn-outline"' + act("toast", "Assigned to " + team(id).name) + ">" + teamAv(id, 16) + team(id).name + "</button>"; }).join("") + "</div></div></div>";
    ph = "Comment on " + i.key; hint = "A comment. Nobody is woken until a team is assigned."; send = "Comment";
  }
  return ScenarioBanner() + '<div class="issue" data-pane="' + (state.paneOpen ? "open" : "closed") + '" data-sheet="' + (state.sheet ? "open" : "closed") + '"><section class="convo"><header class="vh"><a class="btn btn-ghost btn-icon only-phone" href="' + href("issues") + '" aria-label="Back">' + icon("back") + '</a><div class="vh-t"><span class="key">' + i.key + '</span><h1 class="trunc">' + esc(i.title) + '</h1></div><span class="only-desk">' + status(i.status, i.statusLabel) + '</span><span class="grow"></span>' +
    (t ? '<a class="chip only-desk" href="' + href("team/" + i.team) + '">' + teamAv(i.team, 16) + esc(t.name) + "</a>" : "") + '<button class="btn btn-ghost btn-icon only-desk" aria-pressed="' + state.paneOpen + '"' + act("toggle-pane") + ">" + icon("pane") + '<span class="sr">Context pane</span></button><button class="btn btn-ghost btn-icon only-phone"' + act("sheet") + ">" + icon("pane") + '<span class="sr">Details</span></button></header>' +
    '<div class="stream" data-scroll="stream-' + i.key + '" data-stick><div class="stream-in">' + h + "</div></div>" +
    '<div class="dock"><div class="dock-in">' + bar + '<div class="composer"><label class="sr" for="composer2">Message</label><textarea id="composer2" rows="1" placeholder="' + esc(ph) + '"></textarea><div class="comp-f"><button class="btn btn-ghost btn-sm btn-icon" title="Attach a file">' + icon("attach") + '<span class="sr">Attach</span></button><div class="ctx">' + (t ? '<span class="chip line">' + teamAv(i.team, 16) + esc(t.name) + '</span><span class="chip line only-desk">' + esc(t.harness) + '</span><span class="chip line only-desk">' + esc(t.worker) + "</span>" : "") + '</div><button class="btn btn-primary btn-sm"' + act("toast", "Sent") + ">" + send + '</button></div></div><div class="hint only-desk">' + hint + "</div></div></div></section>" +
    '<aside class="pane"><div class="pane-tabs"><div class="tabs"><button class="tab" aria-selected="true">Overview</button><button class="tab">Session</button><button class="tab">Changes</button>' + (mayOpenTerminal(t) ? '<button class="tab">Terminal</button>' : "") + '<button class="tab">Context</button></div><button class="btn btn-ghost btn-icon only-phone"' + act("sheet") + ' aria-label="Close">' + icon("x") + '</button></div><div class="pane-body"><div class="sec"><dl class="props"><dt>Status</dt><dd>' + status(i.status, i.statusLabel) + "</dd><dt>Team</dt><dd>" + (t ? '<span class="col how-col"><span class="row">' + teamAv(i.team, 18) + esc(t.name) + '</span><span class="faint how" style="padding-left:0">' + AssignedHow(i)[1] + "</span></span>" : '<span class="muted">Not assigned</span>') + "</dd><dt>Priority</dt><dd>" + i.priority + "</dd><dt>Project</dt><dd>" + DATA.projects[i.project].name + "</dd><dt>Labels</dt><dd>" + i.labels.map(function (l) { return '<span class="chip">' + l + "</span>"; }).join("") + "</dd>" + (t ? "<dt>Responsible</dt><dd>" + personAv(t.responsible, 18) + esc(person(t.responsible).name) + "</dd>" : "") + "</dl></div></div></aside></div>";
}

// ---- panes of GRM-142 ----
function PaneSession() {
  var agents = [["Rivet", "Team lead", "3 runs · 58 steps", "121k"], ["Fizz", "Developer", "runs 1 and 3 · 26 steps", "34k"], ["Snag", "QA", "run 1 · 6 steps", "5k"]];
  return '<div class="sec"><div class="sec-h">Agents on this issue</div>' +
    '<button class="lrow" aria-pressed="' + !state.agentFilter + '"' + act("agent-filter", "") + ">" + icon("teams") + '<span>Everyone, in order</span><span class="t2">' + (!state.agentFilter ? icon("check", "sm") : "") + "</span></button>" +
    agents.map(function (a, n) {
      return '<button class="lrow" style="padding-left:' + (n ? 28 : 8) + 'px"' + act("agent-filter", a[0]) + ">" + gremlinAv(a[0], 22) + '<span class="col"><span><b style="font-weight:600">' + a[0] + '</b> <span class="muted">' + a[1] + '</span></span><span class="t2">' + a[2] + '</span></span><span class="t2 num">' + (state.agentFilter === a[0] ? icon("check", "sm") : a[3]) + "</span></button>";
    }).join("") + "</div>" +
    '<div class="sec"><div class="sec-h">Show</div>' +
    '<label class="check"><input type="checkbox" checked><span>Steps and tool calls</span></label><label class="check"><input type="checkbox"><span>Reasoning summaries</span></label><label class="check"><input type="checkbox"><span>Full tool output</span></label></div>' +
    '<div class="sec"><div class="sec-h">Usage on this issue</div><dl class="props"><dt>Tokens</dt><dd class="num">160k <span class="faint">in 121k · out 39k</span></dd><dt>Run time</dt><dd class="num">12m 24s</dd>' + CompactUsage() + '<dt>Cost</dt><dd class="num">$3.10 <span class="badge" title="A subscription has no per-token price. This is what the same tokens would cost on the API.">Estimate</span></dd></dl>' +
    '<p class="faint" style="font-size:12px;margin-top:6px">oh-my-pi reports one total per turn, so the split by agent counts run time exactly and tokens approximately.</p></div>' +
    '<div class="sec"><div class="sec-h">Session</div><dl class="props"><dt>Harness</dt><dd>oh-my-pi 0.74.2</dd><dt>Stored</dt><dd>On the platform · synced 14:06</dd><dt>Resumes</dt><dd>On any worker with oh-my-pi</dd></dl>' +
    '<div class="row" style="margin-top:8px"><button class="btn btn-outline btn-sm"' + act("toast", "Link to this moment copied") + ">" + icon("copy", "sm") + 'Copy link to this moment</button><button class="btn btn-ghost btn-sm" disabled title="Planned for v1.0">Export</button></div></div>';
}
function AgentSession(name) {
  var h = '<div class="banner info" style="border-radius:8px;border:0">' + gremlinAv(name, 20) + '<span class="grow">Only <b>' + name + "</b>'s session, across all runs.</span><button class=\"btn btn-outline btn-sm\"" + act("agent-filter", "") + ">Show everyone</button></div>";
  if (name === "Rivet") return h + '<div class="notice">' + icon("st-idle") + "<span>Rivet's own messages and steps, without the subagents' work. Run 1 is shown.</span></div>" + LeadSession();
  if (name !== "Fizz") return h + '<div class="notice">' + icon("st-idle") + "<span>Snag ran once, in run 1: 6 steps, 58 seconds.</span></div>";
  h += runDiv(3, "Rivet", "14:02", "", "", state.run === "live");
  h += '<div class="work" style="margin-left:0"><div class="step">' + icon("arrow") + '<span><span class="what">brief from Rivet</span></span><span></span></div><div class="out" style="margin-left:24px;font-family:var(--font-prose);font-size:13px">Add a 10-minute expiry and single use to pairing codes in gremlet-server. Reject a used or expired code with a typed error. Tests for both. Do not change the shape of the confirm response.</div>' +
    step("book", "read", "crates/gremlet-server/src/pairing.rs", "0.4s") + step("bolt", "thought", "for 6s", "") +
    step("edit", "edit", 'crates/gremlet-server/src/pairing.rs <span class="add">+48</span> <span class="del">−6</span>', "1.2s") +
    '<div class="out">+ const CODE_TTL: Duration = Duration::from_secs(600);\n+ if pairing.used_at.is_some() { return Err(PairingError::AlreadyUsed); }\n+ if pairing.created_at + CODE_TTL &lt; now { return Err(PairingError::Expired); }</div>' +
    step("edit", "edit", 'crates/gremlet-server/tests/pairing.rs <span class="add">+61</span>', "0.9s") +
    step("st-working", "bash", "cargo nextest run -p gremlet-server pairing", "0:42", "running st-working") +
    '<div class="out">    Starting 14 tests across 1 binary\n        PASS [   0.031s] pairing::code_is_single_use\n        PASS [   0.029s] pairing::code_expires_after_ten_minutes\n     RUNNING pairing::confirm_rejects_unknown_code</div></div>';
  return h;
}
Actions["agent-filter"] = function (n) { state.agentFilter = n || null; state.stick = true; };

function PaneChanges() {
  return '<div class="sec"><div class="sec-h">Workspace<span class="count">3 files</span><span class="grow"></span><span class="num" style="color:var(--diff-add)">+109</span><span class="num" style="color:var(--diff-del)">−6</span></div>' +
    [["crates/gremlet-server/src/pairing.rs", "+48", "−6"], ["crates/gremlet-server/tests/pairing.rs", "+61", ""], ["docs/architecture.md", "", ""]].map(function (f, n) {
      return '<button class="lrow">' + icon("file") + '<span class="trunc mono" style="font-size:12px">' + f[0] + '</span><span class="t2 num">' + (n === 2 ? "read only" : '<span style="color:var(--diff-add)">' + f[1] + '</span> <span style="color:var(--diff-del)">' + f[2] + "</span>") + "</span></button>";
    }).join("") + "</div>" +
    '<div class="sec"><div class="diff"><div class="fh"><span class="trunc">crates/gremlet-server/src/pairing.rs</span></div>' +
    '<div class="ln"> pub async fn confirm(&amp;self, code: &amp;str) -&gt; Result&lt;Worker&gt; {</div><div class="ln x">-    let pairing = self.find(code).await?;</div><div class="ln a">+    let pairing = self.find(&amp;code.to_uppercase()).await?;</div><div class="ln a">+    if pairing.used_at.is_some() {</div><div class="ln a">+        return Err(PairingError::AlreadyUsed);</div><div class="ln a">+    }</div><div class="ln a">+    if pairing.created_at + CODE_TTL &lt; now {</div><div class="ln a">+        return Err(PairingError::Expired);</div><div class="ln a">+    }</div></div>' +
    '<p class="faint" style="font-size:12px;margin-top:8px">Uncommitted work in the issue\'s workspace on ' + runWorker() + ', checkpointed at 14:06. Comments on lines reach Rivet as comments on this issue.</p></div>' +
    '<div class="sec"><div class="sec-h">Pull request</div><div class="lrow">' + icon("pr") + '<span class="col"><span style="font-weight:500">gremlet#31 · Draft</span><span class="t2">5 of 5 checks passed at 9c41e7a</span></span>' + icon("external", "sm") + "</div></div>";
}
function PaneContext() {
  var who = state.ctxAgent || "Rivet";
  var rules = {
    Rivet: [["standing", "Gremlet", "always", "How to use the toolset, outcomes, untrusted content"], ["team-instructions", "Core team", "always", "How this team works: plan, delegate, verify, submit"], ["AGENTS.md", "Gremlet (repository)", "always", "Read by oh-my-pi itself in the checkout"], ["merge-policy", "Gremlet HQ", "always", "Never merge without an explicit instruction"], ["rust-errors", "Gremlet (repository)", "index", "How errors are typed and propagated in the Rust crates"], ["feature-checklist", "Gremlet HQ", "trigger", "Delivered at the start of run 1: the issue has the label “feature”"]],
    Fizz: [["standing", "Gremlet", "always", "How to use the toolset, outcomes, untrusted content"], ["role: developer", "Core team roster", "always", "Write the change and its tests; hand back a summary"], ["AGENTS.md", "Gremlet (repository)", "always", "Added to Fizz's text: oh-my-pi subagents do not read it themselves"], ["rust-errors", "Gremlet (repository)", "index", "How errors are typed and propagated in the Rust crates"]],
    Snag: [["standing", "Gremlet", "always", "How to use the toolset, outcomes, untrusted content"], ["role: qa", "Core team roster", "always", "Try to break it; report what you ran"], ["qa-checklist", "Gremlet HQ", "index", "What a change needs before it is called tested"]],
  }[who];
  return '<div class="sec"><div class="sec-h">What run 3 was told</div><div class="row" style="flex-wrap:wrap;gap:6px">' + ["Rivet", "Fizz", "Snag"].map(function (n) { return '<button class="chip' + (who === n ? "" : " line") + '"' + act("ctx-agent", n) + ">" + gremlinAv(n, 16) + n + "</button>"; }).join("") + "</div>" +
    '<p class="faint" style="font-size:12px;margin-top:8px">Compiled at 14:02 for this run. Bundle <span class="mono">c41f…9ab2</span>.</p></div>' +
    '<div class="sec" style="padding-bottom:4px"><div class="block">' + rules.map(function (r) {
      return '<div class="rule"><span class="k">' + r[0] + '</span><span class="badge">' + r[2] + '</span><span class="d">' + r[3] + '</span><span class="m"><span class="chip line">' + r[1] + "</span></span></div>";
    }).join("") + "</div></div>" +
    '<div class="sec"><div class="callout">' + icon("history") + "<span><b>A newer version is waiting.</b> Tomás edited <span class=\"mono\">rust-errors</span> at 14:04. A run keeps the context it started with; the new text applies from the next run.</span></div>" +
    '<a class="btn btn-outline btn-sm" style="margin-top:10px" href="' + href("team/core/context") + '">' + icon("book", "sm") + "Effective context of Core team</a></div>";
}
Actions["ctx-agent"] = function (n) { state.ctxAgent = n; };

// ---- new issue: one sentence, a project, and one of its teams ----
var NEW_SAY = { core: ["Core team is working on GRM-142.", "This will be 2nd in its queue, after GRM-143."], web: ["Web team cannot start this yet.", "tomas-mbp’s ChatGPT Pro, the only credential it can use for Codex CLI, is limited until 14:20. It starts by itself then."], mgmt: ["Management is free.", "Sprocket starts on it right away."], core2: ["Core team 2 is working on GRM-144.", "This will be next in its queue."], launch: ["Launch team is waiting for your review of LCH-12.", "That does not hold it: Quill starts on this right away."] };
function newIssuePick() {
  var pk = state.newProject || "GRM", ids = projectTeams(pk);
  var pick = state.newTeam === "intake" && DATA.projects[pk].intake ? "intake" : state.newTeam && ids.indexOf(state.newTeam) >= 0 ? state.newTeam : pk === "GRM" ? "core" : ids[0];
  return [pk, pick, ids];
}
Dialogs["new-issue"] = function (arg) {
  if (arg && DATA.projects[arg]) { state.newProject = arg; state.dialog.arg = null; }
  var x = newIssuePick(), pk = x[0], pick = x[1], ids = x[2];
  var routed = pick === "intake", t = routed ? null : team(pick), say = routed ? IntakeSay(pk) : NEW_SAY[pick] || [t.name + " is free.", t.lead + " starts on it right away."];
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="ni-h"><div class="dlg-h"><h2 id="ni-h">New issue</h2><span class="seg" role="group" aria-label="Project">' + Object.keys(DATA.projects).map(function (k) {
      return '<button aria-pressed="' + (k === pk) + '"' + act("new-project", k) + ">" + icon(DATA.projects[k].repo ? "branch" : "folder", "sm") + esc(DATA.projects[k].name) + "</button>";
    }).join("") + '</span><span class="grow"></span><button class="btn btn-ghost btn-icon"' + act("close-dialog", "force") + ' aria-label="Close">' + icon("x") + '</button></div><div class="dlg-b">' +
    '<label class="sr" for="ni-text">What needs doing</label><textarea id="ni-text" class="area" autofocus style="min-height:96px;font-size:14px" placeholder="What needs doing? One sentence is enough.">' + esc(state.newText || "") + "</textarea>" +
    '<div class="row" style="flex-wrap:wrap">' + (DATA.projects[pk].intake ? '<button class="chip' + (routed ? "" : " line") + '" aria-pressed="' + routed + '"' + act("new-team", "intake") + ">" + icon("inbox", "sm") + "Intake decides</button>" : "") + ids.map(function (id) {
      return '<button class="chip' + (pick === id ? "" : " line") + '" aria-pressed="' + (pick === id) + '"' + act("new-team", id) + ">" + teamAv(id, 16) + team(id).name + "</button>";
    }).join("") + '<span class="grow"></span><button class="chip line">' + icon("chart", "sm") + "Medium</button></div>" +
    (routed ? '<div class="callout">' + icon("inbox") + "<span><b>" + say[0] + "</b> " + say[1] + "</span></div>" : NewIssueSay(pk, pick, say)) +
    (state.newErr ? '<div class="err" role="alert">' + icon("alert", "sm") + "Write what needs doing first.</div>" : "") +
    '</div><div class="dlg-f"><span class="faint grow" style="font-size:12px">Becomes ' + pk + "-" + (pk === "GRM" ? 146 : 13) + '. The title comes from your first line.</span><button class="btn btn-primary"' + act("create-issue") + ">" + (routed ? "Create and route" : "Give to " + esc(t.name)) + ' <span class="only-desk" style="opacity:.6;font-weight:400">⌘⏎</span></button></div></div>';
};
Actions["new-team"] = function (id) { var ta = document.getElementById("ni-text"); if (ta) state.newText = ta.value; state.newTeam = id; };
Actions["new-project"] = function (k) { var ta = document.getElementById("ni-text"); if (ta) state.newText = ta.value; state.newProject = k; state.newTeam = null; };
Actions["create-issue"] = function () {
  var ta = document.getElementById("ni-text"); var text = ta ? ta.value.trim() : "";
  if (!text) { state.newErr = true; return; }
  var x = newIssuePick(), pk = x[0], routed = x[1] === "intake", id = routed ? DATA.projects[pk].intake : x[1], key = pk + "-" + (pk === "GRM" ? 146 : 13), now = id === "mgmt" || id === "launch";
  DATA.issues.unshift({ key: key, title: text.split("\n")[0].slice(0, 80), status: now ? "working" : "queued", statusLabel: now ? "In progress" : "Todo", team: id, project: pk, priority: "Medium", labels: [], by: "mira", how: routed ? "intake" : null, updated: "now", run: now ? "Run 1 starting" : "In " + team(id).name + "'s queue" });
  state.dialog = null; state.newText = ""; state.newErr = false;
  toast(routed ? key + " created. No rule matched, so " + team(id).name + ", the intake team, has it." : key + " created for " + team(id).name);
  go("issue/" + key); return false;
};


Dialogs.palette = function () {
  var q = (state.palQ || "").toLowerCase();
  var rows = [
    ["Go to", "inbox", "Inbox", "inbox", "G I"], ["Go to", "issues", "Issues", "issues", "G S"], ["Go to", "org", "Organization", "teams", "G O"], ["Go to", "projects", "Projects", "folder", "G P"], ["Go to", "project/GRM", "Gremlet", "branch", ""], ["Go to", "project/LCH", "Launch", "folder", ""], ["Go to", "workers", "Workers", "server", "G W"], ["Go to", "usage", "Usage and budgets", "gauge", "G U"], ["Go to", "settings", "Settings", "gear", "G ,"],
    ["Teams", "team/core", "Chat with Core team", "teams", ""], ["Teams", "team/mgmt", "Chat with Management", "teams", ""], ["Teams", "team/web", "Chat with Web team", "teams", ""], ["Teams", "team/core2", "Chat with Core team 2", "teams", ""], ["Teams", "team/launch", "Chat with Launch team", "teams", ""],
    ["Issues", "issue/GRM-142", "GRM-142 Worker pairing by short-lived code", "issues", ""], ["Issues", "issue/LCH-12", "LCH-12 Launch post: why a company of gremlins", "issues", ""], ["Issues", "issue/GRM-139", "GRM-139 Restore a Codex session after a move", "issues", ""],
  ].filter(function (r) { return !q || r[2].toLowerCase().indexOf(q) >= 0; });
  var last = "";
  return '<div class="dialog palette" role="dialog" aria-modal="true" aria-label="Search and commands"><input id="pal" placeholder="Search issues and teams, or type a command" value="' + esc(state.palQ || "") + '" autocomplete="off"><div class="res">' +
    (q ? '<button class="mi"' + act("pal-create") + ">" + icon("plus") + "<span><b>Create issue: “" + esc(state.palQ) + "”</b><small>Pick the team next</small></span>" + kbd("Tab") + "</button>" : "") +
    rows.map(function (r) { var g = r[0] !== last ? '<div class="gh">' + r[0] + "</div>" : ""; last = r[0]; return g + '<button class="mi"' + act("pal-go", r[1]) + ">" + icon(r[3]) + "<span><b>" + esc(r[2]) + "</b></span>" + (r[4] ? '<span class="row" style="gap:3px">' + r[4].split(" ").map(kbd).join("") + "</span>" : "<span></span>") + "</button>"; }).join("") +
    (!q ? '<div class="gh">Actions</div><button class="mi"' + act("dialog", "new-issue") + ">" + icon("edit") + "<span><b>New issue</b></span>" + kbd("C") + '</button><button class="mi"' + act("dialog", "hire") + ">" + icon("plus") + '<span><b>Hire a team</b></span><span></span></button><button class="mi"' + act("dialog", "pair") + ">" + icon("server") + '<span><b>Add a worker</b></span><span></span></button><button class="mi"' + act("dialog", "stop-all") + ">" + icon("pause") + '<span><b>Pause all teams</b></span><span></span></button><button class="mi"' + act("pal-go", "settings/appearance") + ">" + icon("sun") + "<span><b>Change the theme</b></span><span></span></button>" : "") +
    (!rows.length && !q ? "" : "") + "</div></div>";
};
Actions["pal-go"] = function (p) { state.dialog = null; state.palQ = ""; go(p); return false; };
Actions["pal-create"] = function () { state.newText = state.palQ; state.palQ = ""; state.dialog = { name: "new-issue" }; };
document.addEventListener("input", function (ev) { if (ev.target.id === "pal") { state.palQ = ev.target.value; render(); } });

Dialogs["stop-all"] = function () {
  return '<div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="sa-h"><div class="dlg-h"><h2 id="sa-h">Pause all teams in Gremlet HQ?</h2></div><div class="dlg-b"><p>This stops every run now. Each run saves its session and its workspace first, so nothing is lost.</p><dl class="facts"><dt>Stops now</dt><dd>1 run: Core team on GRM-142</dd><dt>Holds</dt><dd>3 teams, 9 open issues</dd><dt>Until</dt><dd>You or another admin resumes</dd></dl></div><div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><button class="btn btn-danger-solid"' + act("do-stop-all") + ">Pause all teams</button></div></div>";
};
Actions["do-stop-all"] = function () { state.stopAll = true; state.run = "stopped"; state.dialog = null; toast("All teams are paused"); };

// ---- keyboard: g then a key, c for a new issue ----
var goKey = 0;
function onKey(ev) {
  var tag = (ev.target.tagName || "").toLowerCase();
  if (tag === "input" || tag === "textarea" || tag === "select" || ev.metaKey || ev.ctrlKey || ev.altKey || state.dialog) return;
  var k = ev.key.toLowerCase();
  if (goKey && Date.now() - goKey < 1200) {
    var map = { i: "inbox", s: "issues", t: "teams", w: "workers", u: "usage", ",": "settings" };
    goKey = 0;
    if (map[k]) { ev.preventDefault(); go(map[k]); }
    return;
  }
  if (k === "g") { goKey = Date.now(); return; }
  if (k === "c") { ev.preventDefault(); state.dialog = { name: "new-issue" }; render(); }
  if (k === "/") { ev.preventDefault(); var c = document.getElementById("composer") || document.getElementById("composer2"); if (c) c.focus(); }
  if (k === "?") { ev.preventDefault(); state.dialog = { name: "keys" }; render(); }
}
Dialogs.keys = function () {
  var rows = [["⌘ K", "Search and commands"], ["C", "New issue"], ["G then I", "Inbox"], ["G then S", "Issues"], ["G then O", "Organization"], ["G then P", "Projects"], ["G then W", "Workers"], ["/", "Write to the team"], ["⏎", "Send: steer while a run is working"], ["⌘ ⇧ ⏎", "Send as an interrupt"], ["⌘ .", "Stop the run"], ["J / K", "Next and previous in a list"], ["A / D", "Approve or deny the selected ask"], ["1 to 9", "Choose an option of a question"], ["⌘ \\", "Show or hide the context pane"], ["?", "This list"]];
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="k-h"><div class="dlg-h"><h2 id="k-h">Keyboard</h2><span class="grow"></span><button class="btn btn-ghost btn-icon"' + act("close-dialog", "force") + ' aria-label="Close">' + icon("x") + '</button></div><div class="dlg-b"><dl class="facts" style="grid-template-columns:120px 1fr;row-gap:8px">' + rows.map(function (r) { return "<dt>" + r[0].split(" ").map(function (p) { return p.length <= 2 || p === "Tab" ? kbd(p) : p; }).join(" ") + "</dt><dd>" + r[1] + "</dd>"; }).join("") + "</dl></div></div>";
};
