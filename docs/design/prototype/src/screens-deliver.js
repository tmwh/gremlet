// Deliverables as the platform has them: a card per deliverable with its review, the review itself,
// a document rendered with what changed, the pull request in the Changes strip, and the team's compaction row.
var DLV_STATE = { submitted: ["review", "Waiting for review"], approved: ["done", "Approved"], changes: ["waiting", "Changes requested"], withdrawn: ["canceled", "Withdrawn"] };
var DLV = {
  pr: { kind: "pull_request", icon: "pr", title: "Pair workers by short-lived code", by: "Rivet of Core team submitted it at the end of run 1 · Mon 17:26" },
  doc: { kind: "document", icon: "file", title: "Pairing by code, in the architecture document", by: "Rivet of Core team submitted it at the end of run 2 · Mon 17:43", note: "Section 4.2 now says how long a code lasts and that it works once." },
  branch: { kind: "branch", icon: "branch", title: "Pairing by code", by: "Rivet of Core team submitted it at the end of run 2 · Mon 17:43" },
  link: { kind: "link", icon: "external", title: "Pairing flow, as a board", by: "Rivet of Core team submitted it at the end of run 2 · Mon 17:43" },
};
// The query's variants apply to one card: the document's unless dv=pr.
function dlvMine(id) { return id === "pr" ? state.q.dv === "pr" : state.q.dv !== "pr"; }
function dlvStateOf(id) {
  if (state.dlvDone && state.dlvDone[id]) return state.dlvDone[id];
  if (!dlvMine(id)) return "submitted";
  if (state.q.rev === "moved") return "approved";
  return { approved: "approved", changes: "changes", withdrawn: "withdrawn" }[state.q.dlv] || "submitted";
}
function dlvWord(id) { return DLV_STATE[dlvStateOf(id)][1]; }
function dlvContent(id) { var d = DLV[id]; return dlvMine(id) && (d.kind === "document" || d.kind === "branch") ? state.q.dc || "" : ""; }
function dlvRevMode(id) { return state.dlvRev ? (state.dlvRev.id === id ? state.dlvRev.mode : "") : dlvMine(id) && !(state.dlvDone && state.dlvDone[id]) ? state.q.rev || "" : ""; }
function outLink(what) { return '<button class="link mono"' + act("toast", "Opens " + what + " on GitHub") + ">" + what + "</button>"; }
function dlvRef(id) {
  var d = DLV[id], sha = '<span class="mono">9c41e7a</span>', c = dlvContent(id);
  if (d.kind === "pull_request") return outLink("gremlet#31") + " · Open · at " + sha + " · " + counts(412, 38) + " · 5 of 5 checks passed";
  if (d.kind === "branch") return 'Branch <span class="mono">grm-142-pairing-code</span> in gremlet/gremlet' + (c === "pending" ? "" : " · at " + sha);
  if (d.kind === "document") return '<span class="mono">docs/architecture.md</span> in gremlet/gremlet' + (c === "pending" ? "" : " · at " + sha);
  return '<span class="mono">boards.example.com/pairing-flow</span>';
}
function dlvOpens(id) {
  var d = DLV[id], c = dlvContent(id), b = function (label, to) { return '<a class="btn btn-outline btn-sm" href="' + to + '">' + label + "</a>"; };
  if (d.kind === "link") return '<button class="btn btn-outline btn-sm"' + act("toast", "Opens the link in a new tab") + ">Open the link" + icon("external", "sm") + "</button>";
  if (d.kind === "document") return c === "pending" || c === "binary" ? "" : c === "large" ? b("Changes", chref({ scope: "committed" })) : b("Read", href("issue/GRM-142/doc"));
  return c === "pending" || c === "notpushed" ? "" : b("Changes", chref({ scope: "committed" }));
}
var DLV_CONTENT = {
  pending: function (d) { return ["clock", "", d.kind === "branch" ? "The commit is recorded when this run ends." : "The text arrives when this run ends."]; },
  notpushed: function () { return ["alert", " warn", "<b>Not pushed.</b> The branch was not on the remote when the run ended, so there is nothing to fetch."]; },
  large: function () { return ["file", "", "Larger than 256 KB, so it is not shown here. Its diff is in Changes."]; },
  binary: function () { return ["file", "", "Not a text file, so it is not shown here."]; },
};
// What the card says once someone has reviewed it, or it was withdrawn.
function dlvOutcome(id) {
  var d = DLV[id], st = dlvStateOf(id), moved = dlvMine(id) && state.q.rev === "moved", mine = state.dlvDone && state.dlvDone[id];
  var say = function (ic, html) { return '<div class="callout">' + icon(ic) + "<span>" + html + "</span></div>"; };
  if (st === "approved") return (moved ? '<div class="callout warn">' + icon("alert") + "<span><b>Tomás Herrera approved this a moment ago.</b> Your review was not sent.</span></div>" : "") +
    say("check", "<b>" + (moved ? "Tomás Herrera" : "Mira Kovač") + " approved it at " + (moved ? "14:19" : "14:20") + ".</b>" + (moved || mine ? "" : " “Clear. This is what I wanted section 4.2 to say.”") + (d.kind === "pull_request" ? " Approving merged nothing. Merging is Core team’s step, and it asks first." : ""));
  if (st === "changes") return say("edit", "<b>Mira Kovač asked for changes at 14:20:</b> “Say what the worker shows when its code was already used.” Core team was woken with this comment.");
  if (st === "withdrawn") return say("history", "<b>Core team withdrew it at 14:31.</b> Nothing waits on it.");
  return "";
}
function dlvButtons(id, cls) {
  var off = dlvContent(id) === "pending" ? " disabled" : "";
  return '<button class="btn btn-outline' + (cls || "") + '"' + (off || act("dlv-rev", id + "|changes")) + '>Request changes</button><button class="btn btn-primary' + (cls || "") + '"' + (off || act("dlv-rev", id + "|approve")) + ">Approve</button>";
}
// The review, once a button was pressed: a comment that is optional when approving and required when asking for changes.
function dlvForm(id) {
  var m = dlvRevMode(id);
  if (m !== "approve" && m !== "changes" && m !== "typed" && m !== "sending") return "";
  var ask = m !== "approve", busy = m === "sending", has = m === "typed" || busy;
  return '<div class="col" style="gap:8px"><label class="sr" for="rv-' + id + '">' + (ask ? "What should change?" : "Comment") + '</label><textarea id="rv-' + id + '" class="input" rows="3"' + (busy ? " disabled" : "") + ' placeholder="' + (ask ? "What should change?" : "Add a comment (optional)") + '">' + (has ? "Say what the worker shows when its code was already used." : "") + "</textarea>" +
    '<div class="dlv-f"><span class="muted grow" style="font-size:12.5px;min-width:160px">' + (ask ? "Core team is woken with what you write. It is posted as your comment on this issue." : "Approving merges nothing. A comment is posted on this issue.") + '</span><button class="btn btn-ghost"' + (busy ? " disabled" : act("dlv-rev", id)) + '>Cancel</button><button class="btn btn-primary"' + (busy || (ask && !has) ? " disabled" : act("dlv-send", id + "|" + (ask ? "changes" : "approved"))) + ">" + (busy ? "Sending…" : ask ? "Send" : "Approve") + "</button></div></div>";
}
function DeliverableCard(id) {
  var d = DLV[id], st = dlvStateOf(id), s = DLV_STATE[st], c = dlvContent(id), person = dlvMine(id) && state.q.dlv === "person";
  var cn = c && DLV_CONTENT[c] ? DLV_CONTENT[c](d) : null, form = st === "submitted" ? dlvForm(id) : "";
  return '<div class="dlv" id="dlv-' + id + '"><div class="dlv-h"><span class="ico">' + icon(d.icon) + '</span><div class="col"><span style="font-weight:600">' + esc(d.title) + '</span><span class="dlv-ref">' + dlvRef(id) + "</span></div>" + status(s[0], s[1]) + "</div>" +
    (d.note ? '<p class="muted" style="font-size:13px">' + esc(d.note) + "</p>" : "") +
    (cn ? '<div class="callout' + cn[1] + '">' + icon(cn[0]) + "<span>" + cn[2] + "</span></div>" : "") +
    '<p class="faint" style="font-size:12px">' + (person ? "Mira Kovač added it at 14:05. Nothing waits on it." : d.by) + "</p>" +
    dlvOutcome(id) + form +
    (form ? "" : '<div class="dlv-f">' + dlvOpens(id) + '<span class="grow"></span>' + (st === "submitted" ? (person ? '<button class="btn btn-ghost btn-sm"' + act("toast", "Withdrawn") + ">Withdraw</button>" : "") + dlvButtons(id, " btn-sm") : "") + "</div>") +
    (st === "submitted" && c === "pending" ? '<p class="faint" style="font-size:12px">You can review it when the run ends and the ' + (d.kind === "branch" ? "commit" : "text") + " is here.</p>" : "") + "</div>";
}
Actions["dlv-rev"] = function (arg) { var p = arg.split("|"); state.dlvRev = { id: p[0], mode: p[1] || "none" }; };
Actions["dlv-send"] = function (arg) {
  var p = arg.split("|"); state.dlvDone = state.dlvDone || {}; state.dlvDone[p[0]] = p[1]; state.dlvRev = null;
  toast(p[1] === "approved" ? "Approved. Core team was told." : "Sent. Core team was woken with your comment.");
};
// Send is off until something is typed.
document.addEventListener("input", function (ev) {
  var el = ev.target, r = state.dlvRev;
  if (!/^rv-/.test(el.id || "") || !r || (r.mode !== "changes" && r.mode !== "typed")) return;
  var has = !!el.value.trim(), send = el.parentNode.querySelector(".btn-primary");
  if (send) send.disabled = !has;
});
// The Overview pane lists every deliverable; the document is the second row.
function DlvPaneRow() {
  return '<a class="lrow" style="grid-template-columns:auto minmax(0,1fr) auto;margin-top:8px" href="' + href("issue/GRM-142/doc") + '">' + icon("file") + '<span class="col"><span class="trunc" style="font-weight:500">' + esc(DLV.doc.title) + '</span><span class="t2 trunc"><span class="mono">docs/architecture.md</span> · ' + dlvWord("doc") + "</span></span>" + icon("right", "sm") + "</a>";
}

// ---- the pull request in the Changes strip: number, state, head and the link, from the issue's deliverables ----
function PrLines() {
  var v = state.q.pr || "", cs = chgState();
  if (v === "none" || cs === "readonly" || cs === "norepo") return "";
  var s = DLV_STATE[dlvStateOf("pr")], mono = function (x) { return '<span class="mono">' + x + "</span>"; };
  var word = v === "merged" ? "Merged" : v === "closed" ? "Closed" : "Open";
  var note = v === "merged" ? "The change is in the base branch." : v === "closed" ? "Closed without merging." :
    v === "behind" ? "This report is at " + mono("4d2e1f0") + ": the newer commits are not pushed." :
    v === "ahead" ? "The pull request has newer commits than this report, which is at " + mono("a81f3c2") + "." : "";
  var line = function (num, w, sha, n, chip) { return '<div class="chg-repo">' + icon("pr", "sm") + outLink(num) + '<b style="font-weight:600">' + w + '</b><span class="muted" style="min-width:0">at ' + mono(sha) + (n ? ". " + n : "") + "</span>" + chip + "</div>"; };
  return line("gremlet#31", word, "9c41e7a", note, v === "merged" || v === "closed" ? "" : '<a class="chip line" href="' + href("issue/GRM-142") + '">' + s[1] + "</a>") + (v === "two" ? line("gremlet#27", "Closed", "51be0d4", "Closed without merging.", "") : "");
}
// A document file in Changes is marked; one that is a deliverable can be read rendered.
function docChip(f) {
  if (!/\.(md|markdown|mdx|txt|rst|adoc)$/.test(f.path) || f === DOC_FILE) return "";
  return '<span class="chip line">Document</span>' + (f.path === "docs/architecture.md" ? '<a class="link" style="font-size:12px;white-space:nowrap" href="' + href("issue/GRM-142/doc") + '">Read rendered</a>' : "");
}

// ---- a document deliverable: rendered, what changed, and its source ----
var DOC_FILE = { path: "docs/architecture.md", kind: "changed", add: 12, del: 2, hunks: [
  ["@@ -214,12 +214,18 @@ ### 4.1 Workers", [" ## 4.2 Pairing a worker", " ", "-A worker joins an organization by a one-time code. The worker asks the platform for a", "+A worker joins an organization by a short-lived code. The worker asks the platform for a", " code and prints it with a link; a member confirms the code in a client and picks the", " owner and the pool.", " ", " 1. `gremlet-worker pair` asks for a code and prints it.", " 2. A member opens the link, or enters the code under Workers.", "-3. The member confirms.", "+3. The member checks the key fingerprint and confirms.", " 4. The worker receives its identity and connects.", " ", "+### Expiry and single use", "+", "+A code is good for ten minutes and for one confirmation. A used or expired code is", "+refused with a typed error, and the worker asks for a new one.", "+", "-A code stays valid until it is used. Unused codes are removed by hand.", " The worker keeps its identity in its own key store, never in a file in the checkout."]]] };
function DocRendered(marks) {
  var chg = function (was, now) { return marks ? "<del>" + was + "</del> <ins>" + now + "</ins>" : now; }, add = marks ? ' class="blk-add"' : "";
  return '<div class="prose">' +
    "<h2>4.2 Pairing a worker</h2>" +
    "<p>A worker joins an organization by a " + chg("one-time", "short-lived") + " code. The worker asks the platform for a code and prints it with a link; a member confirms the code in a client and picks the owner and the pool.</p>" +
    "<ol><li><code>gremlet-worker pair</code> asks for a code and prints it.</li><li>A member opens the link, or enters the code under Workers.</li><li>The member " + (marks ? "<ins>checks the key fingerprint and</ins> " : "checks the key fingerprint and ") + "confirms.</li><li>The worker receives its identity and connects.</li></ol>" +
    '<div class="doc-img">' + icon("file", "sm") + "<span>Image: pairing-flow.png, not shown</span></div>" +
    "<h3" + add + ">Expiry and single use</h3>" +
    "<p" + add + ">A code is good for ten minutes and for one confirmation. A used or expired code is refused with a typed error, and the worker asks for a new one.</p>" +
    (marks ? '<p class="blk-del">A code stays valid until it is used. Unused codes are removed by hand.</p>' : "") +
    (state.q.docs === "markup" ? "<p><code>&lt;details&gt;&lt;summary&gt;Why ten minutes&lt;/summary&gt;</code> Long enough to walk to the machine, short enough that a code on a screen share is useless. <code>&lt;/details&gt;</code></p>" : "") +
    "<p>The worker keeps its identity in its own key store, never in a file in the checkout.</p></div>";
}
function DocPlain(marks) {
  var L = [[" ", "4.2 Pairing a worker"], [" ", ""], ["-", "A worker joins an organization by a one-time code."], ["+", "A worker joins an organization by a short-lived code."], [" ", "The worker asks the platform for a code and prints it with a link."], [" ", ""], ["+", "A code is good for ten minutes and for one confirmation."], ["-", "A code stays valid until it is used."]];
  return '<div class="doc-plain">' + L.filter(function (l) { return marks || l[0] !== "-"; }).map(function (l) { return "<div" + (marks && l[0] === "+" ? ' class="blk-add"' : marks && l[0] === "-" ? ' class="blk-del"' : "") + ">" + (esc(l[1]) || "&nbsp;") + "</div>"; }).join("") + "</div>";
}
function dref(extra) {
  var q = {};
  ["docs", "doc", "dlv", "rev", "as"].forEach(function (k) { if (state.q[k]) q[k] = state.q[k]; });
  Object.keys(extra || {}).forEach(function (k) { if (extra[k]) q[k] = extra[k]; else delete q[k]; });
  return href("issue/GRM-142/doc", q);
}
Actions["doc-view"] = function (k) { location.hash = dref({ doc: k }); return false; };
function IssueDocument(i) {
  var v = state.q.docs || "", view = state.q.doc || "", st = dlvStateOf("doc"), s = DLV_STATE[st];
  var noText = v === "pending" || v === "large" || v === "binary" || v === "loading" || v === "error", noDiff = noText || v === "new";
  if (noText || (noDiff && view === "changed")) view = "";
  var say = function (ic, title, text, more) { return '<div class="empty">' + icon(ic) + "<h2>" + title + "</h2><p>" + text + "</p>" + (more || "") + "</div>"; };
  var head = '<header class="vh"><a class="btn btn-ghost btn-icon" href="' + href("issue/GRM-142") + '" aria-label="Back to the conversation">' + icon("back") + '</a><div class="vh-t"><span class="key">' + i.key + '</span><h1 class="trunc">docs/architecture.md</h1></div><span class="grow"></span><a class="chip only-desk" href="' + href("issue/GRM-142") + '">Conversation</a></header>';
  var form = st === "submitted" ? dlvForm("doc") : "", can = st === "submitted" && !form && !noText;
  var seg = '<span class="seg" role="group" aria-label="How to read it">' + [["", "Document"], ["changed", "What changed"], ["source", "Source"]].map(function (x) { var off = x[0] && (x[0] === "changed" ? noDiff : noText); return '<button aria-pressed="' + (view === x[0]) + '"' + (off ? " disabled" : act("doc-view", x[0])) + ">" + x[1] + "</button>"; }).join("") + "</span>";
  var strip = '<div class="chg-strip doc-strip"><div class="chg-repo">' + icon("file", "sm") + '<b style="font-weight:600">' + esc(DLV.doc.title) + "</b>" + status(s[0], s[1]) + '</div><div class="chg-rep"><span class="muted">In gremlet/gremlet' + (v === "pending" ? "" : ', at <span class="mono">9c41e7a</span>') + ". Rivet of Core team submitted it at the end of run 2." +
    (v === "later" ? ' This is the text as submitted. A later run changed the file: <a class="link" href="' + chref({ scope: "uncommitted" }) + '">see Changes</a>.' : "") + (v === "markup" ? " Some markup in this file is shown as text." : "") + '</span></div><div class="chg-rep">' + seg + '<span class="grow"></span>' + (can ? '<span class="row only-desk" style="gap:8px">' + dlvButtons("doc", " btn-sm") + "</span>" : "") + "</div></div>";
  var body;
  if (v === "loading") body = '<div class="skel" style="height:28px;width:60%"></div><div class="skel" style="height:120px"></div><div class="skel" style="height:80px"></div>';
  else if (v === "error") body = say("alert", "The document could not be loaded", "The conversation is not affected.", '<button class="btn btn-outline btn-sm"' + act("toast", "Loading again") + ">Try again</button>");
  else if (v === "pending") body = say("clock", "The text is not here yet", "It arrives when run 3 ends. Until then each edit is in the conversation as it is made.");
  else if (v === "large") body = say("file", "Too large to show here", "docs/architecture.md is larger than 256 KB. Its diff is in Changes.", '<a class="btn btn-outline btn-sm" href="' + chref({ scope: "committed" }) + '">Open changes</a>');
  else if (v === "binary") body = say("file", "Not a text file", "It has no text to render.");
  else if (view === "source") body = FileDiff(DOC_FILE, 0, "doc");
  else if (view === "changed" && v === "same") body = '<div class="callout">' + icon("check") + "<span>The text is the same as before.</span></div>" + DocRendered(false);
  else if (view === "changed") body = '<p class="muted" style="font-size:12.5px">' + (v === "plain" ? "2 lines added and 2 removed since the text it replaces." : "2 paragraphs changed, 2 added and 1 removed since the text it replaces. Added text is underlined and has a bar at its side; removed text is struck through.") + "</p>" + (v === "plain" ? DocPlain(true) : DocRendered(true));
  else body = (v === "new" ? '<div class="callout">' + icon("file") + "<span><b>New document.</b> There is no earlier text to compare.</span></div>" : "") + (v === "plain" ? DocPlain(false) : DocRendered(false));
  return head + strip + '<div class="doc-wrap"><div class="doc-page">' + (st !== "submitted" ? dlvOutcome("doc") : "") + (form ? '<div class="dlv">' + form + "</div>" : "") + body + "</div></div>" +
    (can ? '<div class="doc-bar">' + dlvButtons("doc") + "</div>" : "");
}

// ---- a team's setting: the size at which the harness compacts a session ----
function CompactRow(id) {
  var t = team(id), v = state.q.cmp || "", none = v === "none";
  var ctl = none || isMember() ? '<span class="muted">' + (none ? "Not available" : v === "set" ? "120,000 tokens" : "The harness’s own") + "</span>" :
    '<span class="row" style="gap:6px"><input class="input num" style="width:104px" aria-label="Compact the context at, in tokens" placeholder="its own" value="' + (v === "set" ? "120,000" : v === "range" ? "5,000" : "") + '"' + (v === "range" ? ' aria-invalid="true"' : "") + '><span class="muted">tokens</span></span>';
  return '<div class="setrow"><span>Compact the context at</span>' + ctl + (v === "range" ? '<div class="err" role="alert" style="grid-column:1 / -1;flex:1 1 100%">' + icon("alert", "sm") + "<span>Between 10,000 and 10,000,000 tokens, or empty for the harness’s own.</span></div>" : "") +
    '<span class="d">' + (none ? esc(t.harness) + " has no threshold to set, so it compacts when it decides to." : "When a session’s context reaches this size, " + esc(t.harness) + " compacts it, and Gremlet checks the standing context and delivers it again if it is gone. Empty leaves the size to the harness. A change applies from the next run.") + "</span></div>";
}
