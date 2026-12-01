// The inbox: everything that needs the person. Two panes on a desktop, one list of cards on a phone.
function inboxItems(tab) {
  if (tab === "others") return DATA.inbox.filter(function (n) { return waitsOn(n); });
  if (typeof syncGuards === "function") syncGuards();
  return DATA.inbox.filter(function (n) { return !waitsOn(n) && !n.fyi && (!n.runs || n.runs.indexOf(state.run) >= 0) && ntfListed(n); }).sort(ntfByAge);
}
function InboxRow(n, phone) {
  var alt = NtfRow(n, phone);
  if (alt) return alt;
  var t = team(n.team);
  var done = state.answered[n.id];
  var sel = state.inboxSel === n.id;
  var acts = "", w = waitsOn(n), own = n.kind === "question" || n.kind === "step" || n.kind === "secret";
  if (!done) {
    if (own) {
      acts = '<div class="ask-in">' + askControls(n) + "</div>";
    } else if (w) {
      acts = "";
    } else if (n.kind === "signin") {
      acts = SigninActs();
    } else if (n.kind === "review") {
      acts = '<a class="btn btn-outline" href="' + href("issue/" + n.issue) + '">Read</a><a class="btn btn-outline" href="' + href("issue/" + n.issue) + '">Request changes</a><button class="btn btn-primary"' + act("answer", n.id + "|Approved") + ">Approve</button>";
    } else if (n.kind === "failed") {
      acts = '<a class="btn btn-outline" href="' + href("issue/" + n.issue) + '">Open issue</a><button class="btn btn-primary"' + act("answer", n.id + "|Retried") + ">Retry</button>";
    } else if (state.confirming === n.id) {
      acts = '<button class="btn btn-ghost"' + act("confirm-cancel") + '>Cancel</button><button class="btn btn-solid"' + act("answer", n.id + "|Approved") + ">" + esc(n.confirm) + "</button>";
    } else {
      acts = '<button class="btn btn-outline"' + act("answer", n.id + "|Denied") + '>Deny</button><button class="btn btn-primary"' + act(n.risk ? "confirm" : "answer", n.risk ? n.id : n.id + "|Approved") + ">Approve</button>";
    }
    if (w) acts += askOff(n);
  }
  if (n.kind === "guard" && !done) acts = guardActs(n);
  var facts = n.facts && (phone || n.who) ? '<dl class="facts" style="margin-top:8px">' + (n.kind === "hire" ? n.facts : n.facts.slice(0, 4)).map(function (f) { return "<dt>" + esc(f[0]) + "</dt><dd>" + esc(f[1]) + "</dd>"; }).join("") + "</dl>" : "";
  return '<div class="irow' + (done ? " is-done" : "") + (ntfUnread(n) ? " is-unread" : "") + '" role="listitem"' + (sel ? ' aria-current="true"' : "") + act("inbox-sel", n.id) + ">" +
    teamAv(n.team, phone ? 32 : 28) +
    '<div class="col"><span class="verb trunc">' + esc(t.name) + " " + esc(n.verb) + '</span><h3>' + ntfSr(n) + esc(n.title) + "</h3>" +
    '<span class="ctxline"><span class="mono">' + n.issue + '</span><span class="trunc">' + esc((issueByKey(n.issue) || {}).title || "") + "</span></span>" + (done ? "" : facts) + "</div>" +
    ntfEnd(n) +
    (done ? '<div class="acts"><span class="row muted" style="font-size:12.5px">' + icon("check", "sm") + esc(done) + "</span></div>" : acts ? '<div class="acts">' + acts + "</div>" : "") + "</div>";
}
function InboxDetail() {
  var n = DATA.inbox.filter(function (x) { return x.id === state.inboxSel; })[0] || DATA.inbox[0];
  if (n.kind === "ntf" && !n.issue) return NtfUsageDetail(n);
  var i = issueByKey(n.issue);
  var t = team(n.team);
  var lead = t.lead;
  var say = {
    n1: "Expiry, single use, and case-insensitive codes are in, with 14 tests. All five checks pass on <code>9c41e7a</code>, and Management approved the change. Merging is yours to approve.",
    n2: "Core team is at 80% of its weekly run time and two issues were queued behind GRM-142, so I hired Core team 2 for GRM-144. It runs on atlas for now. Where should the teams I hire on demand run from here on?",
    n3: "Second draft is in. I rewrote the opening around one person running a company of gremlins, and took pricing out until the hosted plan is decided.",
    a1: "atlas-2 is installed and waiting. Pairing starts on the machine, where the code is printed, so this step is yours. Mark it done and I confirm the pairing from here.",
    a2: "The second draft is ready to go up as a draft on the blog once you approve it. Publishing needs a token I do not have.",
    n7: "Two of Web team's issues are stuck: GRM-138 waits on a limit until 14:20 and GRM-139 is blocked. Core team and Core team 2 are both busy. A fourth development team could take them today. That is one more than my range allows, so this is a request for you and not a hire. You said no to a laptop, so this revision puts the team on atlas.",
  }[n.id] || "";
  return '<section class="convo" aria-label="Selected item"><header class="vh"><span class="key">' + n.issue + '</span><h1 class="trunc">' + esc(i ? i.title : "") + '</h1><span class="grow"></span><a class="btn btn-outline btn-sm" href="' + href("issue/" + n.issue) + '">Open issue ' + kbd("⏎") + "</a></header>" +
    '<div class="stream"><div class="stream-in">' +
    '<div class="rundiv"><span>Earlier in this issue</span><span class="sep"></span><a class="link" href="' + href("issue/" + n.issue) + '">show the whole conversation</a></div>' +
    (say ? agentMsg(lead, t.name + " lead", n.ago + " ago", "<p>" + say + "</p>") : "") + (n.kind === "ntf" ? NtfCard(n) : n.hire ? HireCard(hire(n.hire), n) : n.kind === "guard" ? GuardCard(n) : AskCard(n)) + "</div></div></section>";
}
Screens.inbox = {
  title: "Inbox",
  render: function () {
    var tabs = [["needs", "Needs you", inboxItems("needs").filter(function (n) { return !state.answered[n.id] && !ntfSettled(n); }).length], ["others", "Waiting on others", inboxItems("others").length], ["updates", "Updates", 0, ntfUpdatesUnread()]];
    var list;
    if (state.scenario === "loading") {
      list = [0, 1, 2, 3].map(function () { return '<div class="irow"><span class="skel" style="width:28px;height:28px"></span><div class="col" style="gap:7px"><span class="skel" style="width:35%;height:10px"></span><span class="skel" style="width:80%;height:13px"></span><span class="skel" style="width:55%;height:10px"></span></div><span></span></div>'; }).join("");
    } else if (state.scenario === "error") {
      list = '<div class="empty">' + icon("alert") + "<h2>Could not load the inbox</h2><p>The instance at gremlet.example.org did not answer. Your answers are not lost: nothing was sent.</p><button class=\"btn btn-outline\"" + act("set-scenario", "normal") + ">Try again</button></div>";
    } else if (state.inboxTab === "updates") {
      list = NtfUpdates();
    } else {
      var items = state.scenario === "empty" ? [] : inboxItems(state.inboxTab);
      list = items.length ? NtfNew() + items.map(function (n) { return InboxRow(n, window.innerWidth <= 760); }).join("") + NtfMore() :
        '<div class="empty">' + gremlinAv("Gremlet", 56, { mood: "asleep" }) + "<h2>Nothing needs you</h2><p>The gremlins have it. Anything that needs a decision shows up here and on your phone.</p></div>";
    }
    var wide = window.innerWidth > 1100 && state.inboxTab === "needs" && state.scenario === "normal";
    return (typeof ScenarioBanner === "function" ? ScenarioBanner() : "") +
      '<div class="inbox" style="flex:1;min-height:0;display:grid;grid-template-columns:' + (wide ? "minmax(360px, 440px) minmax(0,1fr)" : "minmax(0,1fr)") + '">' +
      '<section class="convo" style="' + (wide ? "border-right:1px solid var(--border)" : "") + '" aria-label="Inbox">' +
      '<header class="vh"><h1>Inbox</h1><span class="grow"></span><button class="btn btn-ghost btn-icon" title="Notification settings"' + act("go", "settings/notifications") + ">" + icon("bell") + '<span class="sr">Notification settings</span></button></header>' +
      '<div class="toolbar"><span class="seg" role="tablist">' + tabs.map(function (t) {
        return '<button role="tab" aria-pressed="' + (state.inboxTab === t[0]) + '"' + act("inbox-tab", t[0]) + ">" + t[1] + (t[2] ? ' <span class="count">' + t[2] + "</span>" : "") + (t[3] ? ' <span class="ntf-dot"></span><span class="sr">has unread</span>' : "") + "</button>";
      }).join("") + "</span></div>" +
      NtfTools() + NtfOffer() + '<div class="page" role="list" data-scroll="inbox">' + list + "</div></section>" + (wide ? InboxDetail() : "") + "</div>";
  },
};
Actions["inbox-tab"] = function (t) { state.inboxTab = t; };
Actions["inbox-sel"] = function (id, el, ev) {
  if (ev.target.closest("button, a, input, .cmd")) return false;
  state.inboxSel = id;
  if (window.innerWidth <= 1100) { var n = DATA.inbox.filter(function (x) { return x.id === id; })[0]; go(n.issue ? "issue/" + n.issue : "usage"); return false; }
};
Actions["set-scenario"] = function (s) { state.scenario = s; };
