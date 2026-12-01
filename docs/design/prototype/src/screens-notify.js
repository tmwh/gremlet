// Notifications as the platform has them: a card per notification with its read state, the cards that are not
// questions from a team, Updates, turning push on, and the notification settings.
var NTF_WORD = { ask: "Question", approval: "Approval", review_requested: "Review", run_failed: "Run failed", run_needs_you: "Needs you", assignment_refused: "Could not start", budget_exhausted: "Budget used up", hold: "Held", review_decided: "Reviewed", mention: "Mention", budget_threshold: "Budget" };
// What the platform sends for a card drawn before it had notifications: the kind, its one line, and the excerpt.
var NTF_SENT = {
  n1: ["approval", "Approve or deny: Merge gremlet#31 into master", "Merge gremlet#31 into master: +412 −38 in 9 files, 5 of 5 checks passed."],
  n2: ["ask", "Answer: Which pool should the teams I hire on demand run on?", "Core team is at 80% of its weekly run time and two issues were queued behind GRM-142, so I hired Core team 2 for GRM-144."],
  n3: ["review_requested", "Review: Launch post, second draft", "I rewrote the opening around one person running a company of gremlins, and took pricing out until the hosted plan is decided."],
  n7: ["approval", "Approve or deny: Hire Development 4 into Gremlet", "A 4th development team under Management, one more than its range allows."],
  n9: ["hold", "Held: 5 runs in a row changed nothing", ""],
  a1: ["ask", "Do a step: Pair atlas-2 from the machine itself", "atlas-2 has the worker installed and is not paired. Only someone at that machine can run this and read the code it prints."],
  a2: ["ask", "Provide a secret: A token to publish the post to the blog", "The blog takes posts through its API. A token that may create drafts is enough."],
  a3: ["approval", "Approve or deny: Wick tried to fetch a page from docs.rs", "WebFetch https://docs.rs/portable-pty/latest/portable_pty/"],
};
var NTF_UNREAD = { n1: 1, a3: 1, r1: 1, m1: 1, m2: 1 };
// Cards the platform raises that no team asked for: a run that ended needing a person, a failed run, a run a worker
// refused to start, and a budget that is used up. They are drawn as the platform sends them.
DATA.inbox.push(
  { id: "r1", kind: "ntf", nk: "run_needs_you", team: "core2", issue: "GRM-144", ago: "9m", sent: "A run needs you: portable-pty needs a newer Rust than the workspace pins", excerpt: "portable-pty needs a newer Rust than the workspace pins. I stopped before changing the toolchain file, because every team builds with it." },
  { id: "r2", kind: "ntf", nk: "run_failed", team: "web", issue: "GRM-138", ago: "31m", sent: "A run failed: Codex CLI exited with code 1 after 14s", excerpt: "error: stream disconnected before completion: the session file could not be read" },
  { id: "r3", kind: "ntf", nk: "assignment_refused", team: "web", issue: "GRM-140", ago: "1h", sent: "A worker refused to start the run: atlas is draining and takes no new runs" },
  { id: "r4", kind: "ntf", nk: "budget_exhausted", team: "web", issue: "", ago: "2h", sent: "Raise the budget of Web team: its runs limit is used up", excerpt: "Used 40 of 40 runs." }
);
// Updates: what tells the member something, and cards that needed them and are settled.
var NTF_UPDATES = [
  { id: "m1", nk: "mention", team: "web", issue: "GRM-141", ago: "1h", sent: "Mentioned: Mira, the bar turns amber at 80%. Is that the threshold you meant?" },
  { id: "m2", nk: "review_decided", team: "launch", issue: "LCH-12", ago: "2h", sent: "Changes requested: Launch post, first draft", excerpt: "The opening explains the product before it says why anyone would want it. Lead with the person." },
  { id: "m3", nk: "review_decided", team: "web", issue: "GRM-141", ago: "3h", sent: "Approved: Budget bar on the team page", excerpt: "Looks right at 320 px now." },
  { id: "m4", nk: "budget_threshold", team: "core", issue: "", ago: "4h", sent: "Budget of Core team at 80% of its run-time limit", excerpt: "Used 16 h of 20 h." },
  { id: "m5", nk: "ask", team: "mgmt", issue: "GRM-120", ago: "5h", settled: "11:02", sent: "Answer: Should the launch teams run on the server?" },
  { id: "m6", nk: "approval", team: "core", issue: "GRM-137", ago: "1d", settled: "yesterday at 18:40", sent: "Approve or deny: Merge gremlet#28 into master" },
];
function ntfKind(n) { return n.nk || (NTF_SENT[n.id] || [])[0] || ""; }
// With ntf=plain the list holds only what the platform has a kind for, drawn from the notification alone.
function ntfListed(n) { return state.q.ntf !== "plain" || !!ntfKind(n); }
function ntfSettled(n) { return state.q.ntf === "settled" && n.id === "n2"; }
function ntfUnread(n) {
  var s = state.ntfRead || {};
  if (n.id in s) return !s[n.id];
  if ((state.q.upd === "allread" || state.q.upd === "caughtup") && n.id.charAt(0) === "m") return false;
  return !!NTF_UNREAD[n.id];
}
function ntfMinutes(n) { var a = String(n.ago || ""), v = parseInt(a, 10) || 0; return a === "now" ? 0 : a.indexOf("d") > 0 ? v * 1440 : a.indexOf("h") > 0 ? v * 60 : v; }
function ntfByAge(a, b) { return ntfMinutes(a) - ntfMinutes(b); }
function ntfSr(n) { return ntfUnread(n) ? '<span class="sr">Unread. </span>' : ""; }
// The end of a row: its time, and the button that marks it read or unread.
function ntfEnd(n) {
  var un = ntfUnread(n), label = un ? "Mark as read" : "Mark as unread";
  return '<span class="ntf-end"><time>' + esc(n.ago) + '</time><button class="btn btn-ghost btn-icon btn-sm ntf-mark" title="' + label + '"' + act("ntf-mark", n.id) + ">" + (un ? icon("check", "sm") : '<span class="ntf-dot hollow"></span>') + '<span class="sr">' + label + "</span></button></span>";
}
Actions["ntf-mark"] = function (id) { var all = DATA.inbox.concat(NTF_UPDATES), n = all.filter(function (x) { return x.id === id; })[0]; state.ntfRead = state.ntfRead || {}; if (n) state.ntfRead[id] = ntfUnread(n); };
Actions["ntf-all"] = function () { state.ntfRead = state.ntfRead || {}; var k = 0; NTF_UPDATES.forEach(function (u) { if (ntfUnread(u)) k++; state.ntfRead[u.id] = true; }); toast(k + " marked as read."); };
Actions["ntf-only"] = function () { state.ntfOnly = !ntfOnly(); };
Actions["ntf-offer-off"] = function () { state.ntfOfferOff = true; };
function ntfOnly() { return state.ntfOnly != null ? state.ntfOnly : state.q.upd === "unread" || state.q.upd === "caughtup"; }
function ntfUpdatesUnread() { return state.q.upd !== "empty" && NTF_UPDATES.some(ntfUnread); }
function ntfCtx(n) {
  var i = n.issue ? issueByKey(n.issue) : null;
  return '<span class="ctxline">' + (n.issue ? '<span class="mono">' + n.issue + '</span><span class="trunc">' + esc((i || {}).title || "") + "</span>" : "<span>Usage and budgets</span>") + "</span>";
}
function ntfAv(n, phone) { return n.issue ? teamAv(n.team, phone ? 32 : 28) : '<span class="ntf-ic">' + icon("gauge") + "</span>"; }
// A row drawn from the notification alone. InboxRow uses it for the cards above, for a settled card, and for every card with ntf=plain.
function NtfRow(n, phone) {
  var plain = state.q.ntf === "plain", settled = ntfSettled(n);
  if (n.kind !== "ntf" && !plain && !settled) return "";
  var k = ntfKind(n), s = NTF_SENT[n.id] || [], rich = n.kind !== "ntf" && !plain, x = settled ? "" : n.excerpt || (plain ? s[2] : "") || "";
  var acts = settled || state.answered[n.id] ? "" : k === "budget_exhausted" ? '<a class="btn btn-outline" href="' + href("usage") + '">Open usage</a><button class="btn btn-primary"' + act("dialog", "raise") + ">Raise the limit</button>" : '<a class="btn btn-outline" href="' + href("issue/" + n.issue) + '">Open the issue</a>';
  return '<div class="irow' + (ntfUnread(n) ? " is-unread" : "") + (settled ? " is-settled" : "") + '" role="listitem"' + (state.inboxSel === n.id ? ' aria-current="true"' : "") + act("inbox-sel", n.id) + ">" + ntfAv(n, phone) +
    '<div class="col"><span class="verb trunc">' + (rich ? esc(team(n.team).name) + " " + esc(n.verb) : NTF_WORD[k]) + "</span><h3>" + ntfSr(n) + esc(rich ? n.title : n.sent || s[1] || n.title) + "</h3>" + ntfCtx(n) +
    (settled ? '<p class="ntf-x">Settled at 14:09. It no longer needs you.</p>' : x ? '<p class="ntf-x">' + esc(x) + "</p>" : "") + "</div>" + ntfEnd(n) + (acts ? '<div class="acts">' + acts + "</div>" : "") + "</div>";
}
// Beside the list on a wide window: what such a card says, in its issue.
function NtfCard(n) {
  return '<div class="callout ' + (n.nk === "run_failed" || n.nk === "assignment_refused" ? "bad" : "warn") + '">' + icon("alert") + "<span><b>" + esc(n.sent) + "</b>" + (n.excerpt ? "<br>" + esc(n.excerpt) : "") + "</span></div>";
}
function NtfUsageDetail(n) {
  return '<section class="convo" aria-label="Selected item"><header class="vh"><h1 class="trunc">Usage and budgets</h1><span class="grow"></span><a class="btn btn-outline btn-sm" href="' + href("usage") + '">Open usage ' + kbd("⏎") + '</a></header><div class="stream"><div class="stream-in">' + NtfCard(n) +
    '<p class="muted" style="font-size:12.5px">Web team is paused until its limit is raised or the day ends. Its 2 issues wait and nothing is lost.</p><div class="row"><button class="btn btn-primary btn-sm"' + act("dialog", "raise") + ">Raise the limit</button></div></div></div></section>";
}
function NtfUpdateRow(u) {
  var phone = window.innerWidth <= 760, to = u.issue ? href("issue/" + u.issue) : href("usage");
  return '<div class="irow' + (ntfUnread(u) ? " is-unread" : "") + (u.settled ? " is-settled" : "") + '" role="listitem">' + ntfAv(u, phone) +
    '<div class="col"><span class="verb trunc">' + NTF_WORD[u.nk] + (u.settled ? " · settled " + u.settled : "") + '</span><h3><a href="' + to + '">' + ntfSr(u) + esc(u.sent) + "</a></h3>" + ntfCtx(u) + (u.excerpt ? '<p class="ntf-x">' + esc(u.excerpt) + "</p>" : "") + "</div>" + ntfEnd(u) + "</div>";
}
function NtfUpdates() {
  var v = state.q.upd || "", only = ntfOnly();
  if (v === "empty") return '<div class="empty">' + icon("check") + "<h2>Nothing new</h2><p>Nothing has happened that you have not seen.</p></div>";
  var rows = v === "caughtup" && only ? [] : NTF_UPDATES.filter(function (u) { return !only || ntfUnread(u); });
  if (!rows.length) return '<div class="empty">' + icon("check") + "<h2>Nothing unread</h2><p>Everything here has been seen.</p><button class=\"btn btn-outline btn-sm\"" + act("ntf-only") + ">Show all</button></div>";
  // Rows drawn before the platform had notifications, which no kind carries yet.
  var older = only || state.q.ntf === "plain" ? [] : DATA.updates.filter(function (u) { return u.id !== "u2"; }).map(function (u) {
    return [ntfMinutes(u), '<div class="irow" role="listitem">' + teamAv(u.team, 28) + '<div class="col"><span><b style="font-weight:600">' + esc(team(u.team).name) + "</b> " + esc(u.text) + '</span><span class="ctxline"><span class="trunc">' + esc(u.sub) + "</span></span></div><time>" + u.ago + "</time></div>"];
  });
  return rows.map(function (u) { return [ntfMinutes(u), NtfUpdateRow(u)]; }).concat(older).sort(function (a, b) { return a[0] - b[0]; }).map(function (x) { return x[1]; }).join("");
}
// Under the tabs, on Updates: unread only, and mark all as read.
function NtfTools() {
  if (state.inboxTab !== "updates" || state.scenario !== "normal" || state.q.upd === "empty") return "";
  var only = ntfOnly();
  return '<div class="ntf-tools"><button class="ntf-only" role="switch" aria-checked="' + only + '"' + act("ntf-only") + '><span class="switch" aria-hidden="true" aria-checked="' + only + '"></span>Unread only</button><span class="grow"></span>' +
    (ntfUpdatesUnread() ? '<button class="btn btn-ghost btn-sm"' + act("ntf-all") + ">Mark all as read</button>" : "") + "</div>";
}
// Above the list, while this browser gets no push.
function NtfOffer() {
  var p = state.q.push;
  if ((p !== "offer" && p !== "iphone") || state.ntfOfferOff || state.scenario !== "normal") return "";
  return '<div class="banner info ntf-offer">' + icon("bell") + '<span class="grow">' + (p === "iphone" ? "To get what needs you on this iPhone, add Gremlet to the Home Screen: Share, then Add to Home Screen. Then turn push on there." : "Get what needs you on this device.") + '</span><span class="row" style="gap:8px"><button class="btn btn-ghost btn-sm"' + act("ntf-offer-off") + ">Not now</button>" +
    (p === "iphone" ? "" : '<button class="btn btn-outline btn-sm"' + act("toast", "The browser asks for permission next") + ">Turn on push</button>") + "</span></div>";
}
function NtfNew() {
  return state.q.ntf === "new" ? '<div class="ntf-new"><button class="chip"' + act("toast", "Scrolls to the new card") + '>1 new</button><span class="sr" role="status">1 new in Needs you</span></div>' : "";
}
function NtfMore() {
  var v = state.q.ntf;
  if (v === "more") return '<div class="ntf-more"><button class="btn btn-outline btn-sm"' + act("toast", "Loads the cards before these") + ">Show earlier</button></div>";
  if (v === "loadingmore") return [0, 1, 2].map(function () { return '<div class="irow"><span class="skel" style="width:28px;height:28px"></span><div class="col" style="gap:7px"><span class="skel" style="width:35%;height:10px"></span><span class="skel" style="width:80%;height:13px"></span></div><span></span></div>'; }).join("");
  return "";
}

// ---- Settings: push on this device, the member's devices, what is pushed ----
var PUSH_STATE = {
  off: ["Off", "What needs you waits in the inbox.", "Turn on", ""],
  asking: ["Asking", "Answer the browser’s question.", "", ""],
  on: ["On", "On since 28 Nov. This device is “Chrome on mira-mbp”.", "Turn off", ""],
  blocked: ["Blocked", "The browser blocks notifications for gremlet.example.org. Allow them in the browser’s settings for this site, then turn push on here.", "", "warn"],
  unsupported: ["Not available", "This browser cannot receive push.", "", ""],
  iphone: ["Not available yet", "On an iPhone, add Gremlet to the Home Screen first: Share, then Add to Home Screen. Open it from there and turn push on.", "", ""],
  failed: ["Off", "Push could not be turned on: the browser’s push service did not answer.", "Try again", "bad"],
  ended: ["Off", "Push stopped on this device: the browser ended its subscription. Turn it on again.", "Turn on", "warn"],
};
var PUSH_RULES = [
  ["Asks you to act", [["ask", "A question, a secret or a step by hand"], ["approval", "An approval"], ["review_requested", "A deliverable to review"], ["run_failed", "A run failed"], ["run_needs_you", "A run ended needing you"], ["assignment_refused", "A worker refused to start a run"], ["budget_exhausted", "A budget is used up"], ["hold", "An issue is held"]], 1],
  ["Tells you something", [["mention", "Someone mentioned you"], ["review_decided", "Someone reviewed a deliverable on your issue"], ["budget_threshold", "A budget reached a threshold"]], 0],
];
function NotificationSettings() {
  var p = PUSH_STATE[state.q.push] ? state.q.push : "on", P = PUSH_STATE[p], dv = state.q.dev || "", changed = state.q.rules === "changed", mine = p === "on";
  var say = P[3] ? '<div class="callout ' + P[3] + '" style="grid-column:1 / -1;flex:1 1 100%;order:9">' + icon("alert") + "<span>" + P[1] + "</span></div>" : '<span class="d">' + P[1] + "</span>";
  var push = '<div class="block"><div class="setrow"><span class="row" style="gap:8px;flex-wrap:wrap"><b style="font-weight:600">Push on this device</b><span class="chip line">' + P[0] + "</span></span>" + (P[2] ? '<button class="btn btn-outline btn-sm"' + act("toast", P[2] === "Turn off" ? "Push is off on this device" : "The browser asks for permission next") + ">" + P[2] + "</button>" : "<span></span>") + say + "</div>" +
    (p === "off" || p === "failed" || p === "ended" ? '<div class="setrow"><label for="push-name">Name of this device</label><input id="push-name" class="input" style="width:190px" value="Chrome on mira-mbp"><span class="d">So you can tell your devices apart. It is set when push is turned on.</span></div>' : "") + "</div>";
  var dev = function (name, here, added, last, bad) {
    return '<div class="setrow"><span class="row" style="gap:8px;flex-wrap:wrap"><b style="font-weight:600">' + name + "</b>" + (here ? '<span class="chip line">This device</span>' : "") + '</span><button class="btn btn-ghost btn-sm"' + act("toast", "Removed. " + name + " stops getting pushes.") + '>Remove</button><span class="d">Added ' + added + ". " + last + "</span>" +
      (bad ? '<div class="callout warn" style="grid-column:1 / -1;flex:1 1 100%;order:9">' + icon("alert") + "<span>3 pushes in a row did not reach it. Gremlet waits longer before each try, and removes the device if its push service says it is gone.</span></div>" : "") + "</div>";
  };
  var devices = '<div class="block"><div class="block-h"><h3>Your devices</h3></div>' + (dv === "none" ? '<div class="setrow"><span class="muted">No device gets pushes yet.</span></div>' :
      (mine ? dev("Chrome on mira-mbp", true, "28 Nov", "Last push reached it at 14:02.") : "") + dev("Mira’s iPhone", false, "29 Nov", "Last push reached it at 13:48.") + (dv === "failing" ? dev("Firefox on the office desktop", false, "12 Nov", "Last push reached it on 26 Nov.", true) : "")) + "</div>";
  var off = { run_failed: changed }, on = { mention: changed };
  var rules = '<div class="block"><div class="block-h"><h3>What is pushed</h3></div><div class="setrow"><span class="d">Everything is in your inbox either way. These choose what also reaches your devices.</span></div>' + PUSH_RULES.map(function (g) {
    return '<div class="ntf-grp">' + g[0] + "</div>" + g[1].map(function (r) { return '<div class="setrow"><span>' + r[1] + "</span>" + sw((g[2] && !off[r[0]]) || on[r[0]], r[1] + ", push") + "</div>"; }).join("");
  }).join("") + '<div class="setrow"><span class="muted">' + (changed ? "You changed these." : "These are the defaults.") + "</span>" + (changed ? '<button class="btn btn-ghost btn-sm"' + act("toast", "Back to the defaults") + ">Back to the defaults</button>" : "<span></span>") + "</div></div>";
  var sample = '<div class="block"><div class="block-h"><h3>What a push shows</h3></div><div class="block-b col" style="gap:10px"><div class="push-sample">' + gremlinAv("Gremlet", 36) + '<div class="col"><span class="row" style="gap:6px"><b style="font-weight:600">Approve or deny: Merge gremlet#31 into master</b></span><span class="muted">GRM-142</span></div><time class="faint">now</time></div>' +
    '<p class="muted" style="font-size:12.5px">A push shows the title and the issue. The text of a question, an error or a comment stays on your instance until you open it. A newer push on the same issue takes the older one’s place, and tapping one opens the issue at the card.</p></div></div>';
  return '<h2 class="h2">Notifications</h2><p class="lead">You are interrupted only for decisions. Every notification says what you need to do.</p>' + push + devices + rules + sample + '<p class="faint" style="font-size:12.5px">E-mail comes later.</p>';
}
