// Moving an issue or a team to another worker (WRK-12, TEAM-10, US-22). It follows the platform's operations:
// relocation.preflight, relocation.start, relocation.get, relocation.list and relocation.cancel. One dialog
// serves a team and a single issue. Before the start it shows what the preflight answers; after it, the move's progress.

function mvq(k) { return state.mvS && state.mvS[k] !== undefined ? state.mvS[k] : state.q[k] || ""; }
Actions.mv = function (a) { state.mvS = state.mvS || {}; a.split("&").forEach(function (kv) { var p = kv.split("="); state.mvS[p[0]] = p[1] || ""; }); };
Actions["mv-close"] = function () { state.dialog = null; state.mvS = null; };
Actions["mv-show"] = function (a) { state.dialog = { name: "move", arg: a }; };
Actions["mv-last"] = function (a) { state.mvS = { mv: "done" }; state.dialog = { name: "move", arg: a }; };
Actions["mv-cancel"] = function () { Actions.mv("mv=cancelled"); toast("The move was cancelled. Nothing was moved."); };
document.addEventListener("change", function (ev) {
  if (ev.target.id === "mv-to") { state.mvS = state.mvS || {}; state.mvS.to = ev.target.value; state.mvS.pf = ""; render(); }
});

// What is moved: a team with its open issues, or one issue.
function mvScope(arg) {
  if (!arg && state.route.name === "issue") arg = state.route.args[0] || "GRM-142";
  var i = /^[A-Z]+-[0-9]+$/.test(arg || "") ? issueByKey(arg) : null;
  var id = i ? i.team : team(arg) ? arg : "web", t = team(id);
  var open = i ? [i] : DATA.issues.filter(function (x) { return x.team === id && x.status !== "done"; });
  return { arg: i ? i.key : id, issue: i, id: id, team: t, name: i ? i.key : t.name, from: t.worker, issues: open, harness: t.harness, lead: t.lead };
}
// Who may move: owners, admins and the team's responsible member; and one issue, also the issue's own responsible
// member. ?who=resp draws a member who is responsible for the team, ?who=issue one who is responsible for the issue only.
function mvResp(sc) { return state.q.who === "resp" ? viewer() : sc.team.responsible; }
function mvAdmin() { return person(viewer()).role !== "Member"; }
function mvMay(sc) { return mvAdmin() || mvResp(sc) === viewer() || !!(sc.issue && state.q.who === "issue"); }
function mvWho(sc) { return "Owners, admins" + (sc.issue ? ", " : " and ") + esc(person(sc.team.responsible).name) + ", who is responsible for " + esc(sc.team.name) + (sc.issue ? ", and the member responsible for " + esc(sc.issue.key) : "") + " can move it."; }
// What a waiting move says: its own sentence, and where the ask is. No name: an ask moves between people.
function mvWaits(sc, here) {
  var k = sc.issue ? sc.issue.key : sc.issues.length ? sc.issues[0].key : "";
  return "The target has no login for " + esc(sc.harness) + " that can serve the team, and the organization has no key for it. Sign the target in, or set the organization’s key; the move goes on by itself once one is there." +
    (here && sc.issue ? " The ask is on this issue." : k ? ' The ask is on <a class="link" href="' + href("issue/" + k) + '"' + act("mv-close") + ">" + k + "</a>." : "");
}
function mvPool(to) { return to.indexOf("pool:") === 0; }
function mvOn(to) { return mvPool(to) ? "a worker of the pool " + esc(to.slice(5)) : esc(to); }
function mvName(to) { return mvPool(to) ? "the pool " + esc(to.slice(5)) : esc(to); }

// The select's options. Every worker and pool can be chosen: what a target cannot take comes back from the check as a
// cause, in the platform's words.
function mvTargets(sc) {
  var pools = {}, to = mvq("to");
  var ws = Object.keys(DATA.workers).filter(function (n) { return n !== sc.from; }).map(function (n) {
    var w = DATA.workers[n], personal = w.kind === "Personal", mine = w.owner === viewer();
    return '<option value="' + n + '"' + (to === n ? " selected" : "") + ">" + n + " · " + (personal ? (mine ? "your computer" : esc(person(w.owner).name) + "’s computer") : "shared server") + " · " + w.isolation.toLowerCase() + "</option>";
  }).join("");
  Object.keys(DATA.workers).forEach(function (n) { var p = DATA.workers[n].pool; pools[p] = (pools[p] || 0) + 1; });
  var ps = Object.keys(pools).map(function (p) { return '<option value="pool:' + p + '"' + (to === "pool:" + p ? " selected" : "") + ">" + p + " · " + pools[p] + (pools[p] === 1 ? " worker" : " workers") + "</option>"; }).join("");
  return '<select id="mv-to" class="select"><option value="">Choose a worker or a pool</option><optgroup label="Workers">' + ws + '</optgroup><optgroup label="Pools">' + ps + "</optgroup></select>";
}

// The twelve causes the preflight can name. The sentence is the platform's and is shown as it comes; the client adds the
// button for the one action a cause carries, or who can clear it. Only a missing credential lets the move start.
function mvBlocking(sc, to) {
  var T = mvName(to), H = esc(sc.harness), ks = sc.issues.map(function (x) { return x.key; });
  var k = function (n) { return ks[Math.min(n, ks.length - 1)]; }, may = mvAdmin();
  var B = {
    cred: { waits: true, may: may, actors: "Owners and admins", text: "The target has no login for " + H + " that can serve the team, and the organization has no key for it. Sign the target in, or set the organization’s key; the move goes on by itself once one is there.",
      btn: mvPool(to) ? '<button class="btn btn-outline btn-sm"' + act("dialog", "api-key") + ' data-arg2="' + H + '">Set the organization’s key</button>' : '<button class="btn btn-outline btn-sm"' + act("dialog", "signin") + ' data-arg2="' + H + "|" + esc(to) + '">Sign in on ' + T + "</button>" },
    harness: { text: "The target does not offer " + H + " at a version the team accepts." },
    noworker: { text: "The placement rules do not let the team’s runs go to the target." },
    offline: { text: "The target worker is away." },
    runtime: { text: "The target is shared and does not run attempts in containers; a shared worker never runs a team’s work on its host." },
    unlinked: { text: "The workspace policy on the target works in a member’s own checkout, and the target has no linked folder for the project’s repositories." },
    personal: { text: "The target is another member’s personal worker; only its owner, or an owner or admin, moves work there." },
    removed: { text: "The target worker was removed." },
    git: { issue: k(1), text: "A checkout of the issue’s workspace is in the middle of a rebase (as of its last checkpoint); finish or abort it on its worker, then move." },
    shared: { issue: k(0), text: "The project’s checkout on the issue’s worker is in use by an issue that does not move; move when it is free, or move that issue too." },
    moving: { text: "The team already has a move under way (rel_01a2344f0c7e7b1d9a3e5c6f8a9b0c1d); wait for it, or cancel it with relocation.cancel.", btn: '<button class="btn btn-ghost btn-sm"' + act("mv", "mv=fetch") + ">Show the move</button>" },
    there: { text: "The work is on the target already." },
  };
  return mvq("pf").split(",").filter(function (x) { return B[x] && !(state.moveSigned && B[x].waits); }).map(function (x) {
    var b = B[x];
    if (b.issue) b.btn = '<a class="btn btn-ghost btn-sm" href="' + href("issue/" + b.issue) + '"' + act("mv-close") + ">Open " + b.issue + "</a>";
    return b;
  });
}

// One row per issue: whether a run is cut, what its session does on the target, and when it was last saved. The plan
// says that a session continues or that a new one starts, and gives no reason.
function mvFresh(x) { return x.statusLabel === "Todo" || x.statusLabel === "Backlog"; }
function mvIssueRows(sc, to) {
  var sess = mvq("sess"), off = mvq("src") === "offline", times = ["14:02", "13:41", "11:20", "Yesterday 18:20", "Yesterday 16:05"];
  var tail = sess ? ". Starts a new session." : ", in the same session.";
  return sc.issues.map(function (x, n) {
    var say = mvFresh(x) ? "Has not run yet. Its first run starts on " + mvOn(to) + "." :
      x.status === "working" && !off ? "Running. Its run stops at the end of its current step and continues on " + mvOn(to) + tail :
      "Not running. Its workspace is restored on " + mvOn(to) + " at its next run" + tail;
    var meta = mvFresh(x) ? "" : "Saved " + times[n % times.length] + (mvq("skip") === "1" && n === 0 ? " · 1 file stays behind: data/dump.bin, 70 MB" : "");
    return '<div class="mv-i"><span class="row" style="gap:8px;min-width:0"><a class="key" href="' + href("issue/" + x.key) + '"' + act("mv-close") + ">" + x.key + '</a><span class="trunc">' + esc(x.title) + '</span></span><span class="d">' + say + "</span>" + (meta ? '<span class="d faint">' + meta + "</span>" : "") + "</div>";
  }).join("");
}

// ---- before the start ----
function mvBefore(sc) {
  var to = mvq("to"), pf = mvq("pf"), T = mvName(to), S = esc(sc.from), N = esc(sc.name), n = sc.issues.length;
  var label = sc.issue ? "Move " + N : "Move " + N + (n ? " and its " + n + " open " + (n === 1 ? "issue" : "issues") : "");
  var field = '<div class="mv-f"><label for="mv-to">Move to</label>' + mvTargets(sc) + "</div>";
  var cancel = '<button class="btn btn-ghost"' + act("mv-close") + ">Cancel</button>";
  if (!to) return { body: field + '<p class="muted">Choose a worker or a pool. Nothing changes until you start the move.</p>', foot: '<span class="grow"></span>' + cancel + '<button class="btn btn-primary" disabled>' + label + "</button>" };
  if (pf === "checking") return { body: field + '<p class="row" role="status" style="gap:8px">' + statusIcon("working") + "<span>Checking " + T + "…</span></p>", foot: '<span class="grow"></span>' + cancel + '<button class="btn btn-primary" disabled>' + label + "</button>" };
  if (pf === "error") return { body: field + '<div class="callout bad" role="alert">' + icon("alert") + "<span><b>The check did not finish.</b> Nothing was changed.</span></div>", foot: '<span class="grow"></span>' + cancel + '<button class="btn btn-primary"' + act("mv", "pf=") + ">Check again</button>" };
  var bl = mvBlocking(sc, to), refuse = bl.filter(function (b) { return !b.waits; }).length, waits = bl.length - refuse;
  var blocking = bl.length ? '<div class="sec-h">Before it can move</div><div class="block">' + bl.map(function (b) {
    return '<div class="mv-b">' + statusIcon("needs") + "<span>" + b.text + "</span>" + (b.btn && b.may !== false ? b.btn : "") + (b.may === false ? '<span class="d">' + b.actors + " can clear it. They are asked when you start the move.</span>" : "") + "</div>";
  }).join("") + "</div>" : '<p class="row" role="status" style="gap:8px">' + statusIcon("done") + "<span>Nothing stands in the way of this move.</span></p>";
  var offline = mvq("src") === "offline" ? '<div class="callout warn">' + icon("alert") + "<span><b>" + S + " is offline.</b> The move uses what the platform last saved, shown for each issue. Work on " + S + " after that is not moved.</span></div>" : "";
  var fetch = mvq("fetch") === "1" ? '<div class="callout">' + icon("clock") + "<span><b>" + T + " does not have gremlet/gremlet yet.</b> It fetches it first, and " + N + " keeps running on " + S + " until " + T + " is ready.</span></div>" : "";
  var issues = n ? '<div class="sec-h">' + (sc.issue ? "What happens to it" : "What happens to each issue") + '</div><div class="block">' + mvIssueRows(sc, to) + "</div>" :
    '<p class="muted">' + N + " has no open issue. Only where it runs changes.</p>";
  var facts = '<dl class="facts"><dt>Travels</dt><dd>commits including unpushed ones, staged, unstaged and untracked files, the workspace’s other files</dd>' +
    "<dt>Stays behind</dt><dd>ignored files, files above 50 MiB (listed), files outside the workspace, running processes</dd>" +
    "<dt>Not on a worker</dt><dd>The session, the roster, the rules and the memory are kept by the platform, so they are there on any worker. A login never travels: runs on " + mvOn(to) + " use its own login for " + esc(sc.harness) + " or the organization’s key.</dd>" +
    "<dt>While it moves</dt><dd>" + N + " is held only for the cut-over, while " + (n === 1 ? "its workspace is" : "each workspace is") + " saved. Until then it keeps running on " + S + ".</dd></dl>";
  var foot = refuse ? '<span class="muted grow" style="font-size:12.5px">' + (refuse === 1 ? "1 thing stands" : refuse + " things stand") + ' in the way.</span>' + cancel + '<button class="btn btn-primary" disabled>' + label + "</button>" :
    waits ? '<span class="muted grow" style="font-size:12.5px">The move waits for this. ' + N + " keeps running on " + S + " until " + T + ' has a credential, and then moves by itself.</span>' + cancel + '<button class="btn btn-primary"' + act("mv", "mv=wait") + ">Move once this is cleared</button>" :
    '<span class="grow"></span>' + cancel + '<button class="btn btn-primary"' + act("mv", "mv=" + (mvq("fetch") === "1" ? "fetch" : "cut")) + ">" + label + "</button>";
  return { body: field + blocking + offline + fetch + issues + facts, foot: foot };
}

// ---- after the start ----
function mvAfter(sc, st) {
  var to = mvq("to") || "atlas", T = mvName(to), S = esc(sc.from), N = esc(sc.name), H = esc(sc.harness), order = ["wait", "fetch", "cut", "done"], at = order.indexOf(st === "part" || st === "off" ? "done" : st);
  var close = '<button class="btn btn-outline"' + act("mv-close") + ">Close</button>";
  if (st === "cancelled") return { title: "The move was cancelled", body: '<p role="status">You cancelled the move at 14:07. Nothing was moved, and ' + N + " runs on " + S + ".</p>", foot: '<span class="grow"></span>' + close };
  if (st === "failed") return { title: N + " did not move", body: '<div class="callout bad" role="alert">' + icon("alert") + "<span><b>The move did not happen.</b> " + T + " went offline at 14:08, before the cut-over. " + N + " still runs on " + S + ", and nothing was changed.</span></div>", foot: '<span class="grow"></span>' + close + '<button class="btn btn-primary"' + act("mv", "mv=&pf=") + ">Check again</button>" };
  var step = function (n, name, say, extra) {
    var kind = n < at || st === "done" || st === "part" || st === "off" ? "done" : n === at ? (st === "wait" ? "waiting" : "working") : "queued";
    return '<div class="mv-b">' + statusIcon(kind) + "<span>" + (kind === "done" ? say[1] : name) + "</span>" + (kind !== "done" && kind !== "queued" ? '<span class="d">' + say[0] + "</span>" : "") + (extra || "") + "</div>";
  };
  var rows = at < 2 ? "" : '<div class="mv-sub">' + sc.issues.map(function (x, n) {
    var fresh = mvFresh(x), bad = st === "part" && n === Math.min(2, sc.issues.length - 1);
    var say = st === "cut" ? (n < 2 ? "Saved 14:09" : "Waiting") : bad ? "Did not move: a merge is in progress in its workspace on " + S + "." :
      fresh ? "Runs on " + T + " from its first run" : x.status === "working" ? "Run 4 started on " + T + ", in the same session" : "Restores on " + T + " at its next run";
    // What the source does with its copy, from the copy's state: none, kept, released or handed over.
    var copy = at < 3 || bad || fresh ? "" : st === "off" ? "Newer work may still be on " + S + ". It keeps its copy until 8 Dec." :
      mvq("copy") === "back" && n === 0 ? "A run of it went back to " + S + ", so the copy there is its workspace again." :
      x.status === "working" ? S + " was told to delete its copy." : S + " keeps its copy until this issue has run on " + T + ", 8 Dec at the latest.";
    return '<div class="mv-r">' + statusIcon(bad ? "failed" : st === "cut" && n >= 2 ? "queued" : "done") + '<a class="key" href="' + href("issue/" + x.key) + '"' + act("mv-close") + ">" + x.key + '</a><span class="muted">' + say + "</span>" + (copy ? '<span class="d">' + copy + "</span>" : "") + "</div>";
  }).join("") + "</div>";
  var body = '<p class="muted">Started by you at 14:06.</p><div class="block">' +
    step(0, "A credential for " + H + " on " + T, [mvWaits(sc) + " " + N + " keeps running on " + S + ".", T + " has a credential for " + H]) +
    step(1, "Repositories on " + T, [T + " is fetching the project’s repositories. " + N + " keeps running on " + S + " until " + T + " is ready.", T + " has the project’s repositories"]) +
    step(2, "Cut-over", [N + " is held while " + (sc.issues.length === 1 ? "its workspace is" : "each workspace is") + " saved on " + S + ".", "Saved and handed over at 14:09"], at === 2 ? rows : "") +
    step(3, N + " runs on " + T, ["", N + " runs on " + T + " since 14:09"], at === 3 ? rows : "") + "</div>" +
    (st === "off" ? '<div class="callout warn">' + icon("alert") + "<span><b>" + S + " was offline, so the move used what was last saved.</b> Not moved: work on " + S + " after 13:58.</span></div>" : "") +
    (at === 3 ? "" : '<p class="muted">You can close this. The move goes on, and ' + (sc.issue ? "the issue shows it." : "the team’s page shows it.") + "</p>");
  var foot = at === 3 ? '<span class="grow"></span>' + close : at === 2 ? '<span class="muted grow" style="font-size:12.5px">It cannot be cancelled now: the cut-over has begun.</span>' + close :
    '<button class="btn btn-ghost"' + act("mv-cancel") + '>Cancel the move</button><span class="grow"></span>' + close;
  return { title: at === 3 ? N + " moved to " + T : "Moving " + N + " to " + T, body: body, foot: foot };
}

Dialogs.move = function (arg) {
  var sc = mvScope(arg), st = mvq("mv");
  var part = !mvMay(sc) ? { body: '<p class="muted">' + mvWho(sc) + "</p>", foot: '<span class="grow"></span><button class="btn btn-outline"' + act("mv-close") + ">Close</button>" } : st ? mvAfter(sc, st) : mvBefore(sc);
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="mv-h"><div class="dlg-h"><h2 id="mv-h">' + (part.title || "Move " + esc(sc.name) + " to another worker") + '</h2><span class="grow"></span><button class="btn btn-ghost btn-icon"' + act("mv-close") + ' aria-label="Close">' + icon("x") + "</button></div>" +
    '<div class="dlg-b mv-body">' + (part.title ? "" : '<p class="muted">Now on ' + esc(sc.from) + (state.q.who === "resp" ? ". You are responsible for " + esc(sc.team.name) : sc.issue && state.q.who === "issue" ? ". You are responsible for " + esc(sc.issue.key) : "") + ".</p>") + part.body + '</div><div class="dlg-f mv-foot">' + part.foot + "</div></div>";
};

// ---- outside the dialog ----
// A banner on the team's page, and on the issue for an issue move, while a move is not finished, or when it left something behind.
function MoveBanner(arg) {
  var st = state.q.mv, sc = mvScope(arg);
  if (!st || st === "done" || st === "cancelled") return "";
  var to = state.q.to || "atlas", T = mvName(to), S = esc(sc.from), N = esc(sc.name), H = esc(sc.harness), n = sc.issues.length;
  var say = {
    wait: ["<b>" + N + " is waiting to move to " + T + ".</b> " + mvWaits(sc, true) + " Until then " + (sc.issue ? "it" : "the team") + " keeps running on " + S + ".", true],
    fetch: ["<b>" + N + " is about to move to " + T + ".</b> " + T + " is fetching the project’s repositories. " + (sc.issue ? "The issue" : "The team") + " keeps running on " + S + " until " + T + " is ready.", true],
    cut: ["<b>" + N + " is moving to " + T + ".</b> It is held for the cut-over" + (n > 1 ? ": 2 of " + n + " issues are saved." : "."), false],
    part: ["<b>" + N + " moved to " + T + " at 14:09, without " + sc.issues[Math.min(2, n - 1)].key + ".</b> A merge is in progress in its workspace on " + S + ".", false],
    off: ["<b>" + N + " moved to " + T + " at 14:09 from what was last saved.</b> " + S + " was offline, and work on it after 13:58 was not moved.", false],
    failed: ["<b>The move of " + N + " to " + T + " did not happen.</b> " + T + " went offline at 14:08. " + N + " still runs on " + S + ".", false],
  }[st];
  if (!say) return "";
  return '<div class="banner mv-ban' + (st === "failed" ? " bad" : st === "part" || st === "off" ? "" : " info") + '" role="status">' + icon("move") + '<span class="grow">' + say[0] + "</span>" +
    (say[1] && mvMay(sc) ? '<button class="btn btn-ghost btn-sm"' + act("toast", "The move was cancelled. Nothing was moved.") + ">Cancel the move</button>" : "") +
    '<button class="btn btn-outline btn-sm"' + act("mv-show", sc.arg) + ">Show</button></div>";
}
(function () {
  var teamR = Screens.team.render, issueR = Screens.issue.render;
  Screens.team.render = function (a) { return MoveBanner(team(a[0]) ? a[0] : "core") + teamR.apply(this, arguments); };
  Screens.issue.render = function (a) { return ((a[0] || "GRM-142") === "GRM-142" && !a[1] ? MoveBanner("GRM-142") : "") + issueR.apply(this, arguments); };
})();

// The team page's actions and the Settings row, for those who may move the team; everyone else reads who can.
function MoveHeadBtn(id) { return mvMay(mvScope(id)) ? '<button class="btn btn-outline"' + act("dialog", "move") + ' data-arg2="' + id + '">' + icon("move", "sm") + "Move</button>" : ""; }
function MoveRowBtn(id) { return mvMay(mvScope(id)) ? '<button class="btn btn-outline btn-sm"' + act("dialog", "move") + ' data-arg2="' + id + '">Move to another worker</button>' : "<span></span>"; }
function MoveRowWho(id) { var sc = mvScope(id); return mvMay(sc) ? "" : " " + mvWho(sc); }
function LastMove(id) {
  if (state.q.last !== "1") return "";
  return '<div class="setrow"><span>Last move</span><button class="btn btn-ghost btn-sm"' + act("mv-last", id) + '>Show</button><span class="d">From tomas-mbp, by Mira Kovač on 1 Dec at 14:09.</span></div>';
}
// An issue moved by itself keeps its own worker until it is moved again or given to another team.
function OwnTarget() {
  if (state.q.own !== "1") return "";
  return '<dt>Stays there</dt><dd class="wrap"><span class="t2 faint" style="font-size:12px">Moved here by you on 1 Dec. Core team runs on mira-mbp. This issue stays on atlas until it is moved again or given to another team.</span></dd>';
}

// ---- the issue while it moves, and what its conversation says afterwards ----
RUNSTATE.moving = { st: "waiting", label: "Moving to atlas", what: "Run 3 stopped at the end of its step and continues there.", btn: null,
  notice: "GRM-142 is moving from mira-mbp to atlas. Run 3 stopped at 14:09 at the end of its step, with the session and the workspace saved. It continues on atlas by itself, and nothing is needed from you.", hint: "Sent now. Rivet reads it when the run continues on atlas." };
Object.defineProperty(RUNSTATE.reseeded, "notice", { get: function () {
  var seed = state.q.seed || "new", head = "This issue moved from mira-mbp to atlas at 13:58. ";
  return seed === "same" ? head + "Rivet continues in the same session." :
    seed === "offline" ? "This issue moved to atlas at 13:58 from what was saved at 13:41, because mira-mbp was offline. Work on mira-mbp after 13:41 is not on atlas. Rivet continues in the same session." :
    head + "Rivet starts a new session there. It starts from the issue, its comments, its deliverables and Rivet’s last messages, not from the whole earlier conversation.";
} });
