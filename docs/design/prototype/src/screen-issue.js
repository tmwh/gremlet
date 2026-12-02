// The issue view: one conversation, the live run inside it, the context pane beside it.
function step(ic, what, arg, dur, cls) {
  return '<div class="step ' + (cls || "") + '">' + icon(ic) + '<span class="trunc"><span class="what">' + esc(what) + '</span> <span class="arg">' + arg + '</span></span><span class="dur num">' + (dur || "") + "</span></div>";
}
function agentMsg(name, role, time, html, extra) {
  return '<div class="msg agent-msg">' + gremlinAv(name, 28) + '<div><div class="by"><b>' + esc(name) + '</b><span class="role">' + esc(role) + "</span><time>" + esc(time) + "</time></div>" +
    '<div class="prose">' + html + "</div>" + (extra || "") + "</div></div>";
}
function personMsg(id, time, html, delivery) {
  var p = person(id);
  return '<div class="msg person-msg">' + personAv(id, 28) + '<div><div class="by"><b>' + esc(p.name) + "</b><time>" + esc(time) + "</time></div>" +
    '<div class="bubble prose">' + html + "</div>" + (delivery ? '<div class="delivery">' + delivery + "</div>" : "") + "</div></div>";
}
function runDiv(n, trigger, when, meta, outcome, live) {
  return '<div class="rundiv" id="run-' + n + '"><b>Run ' + n + "</b><span>started by " + esc(trigger) + '</span><span class="sep"></span><span class="num">' + esc(when) + "</span>" +
    (meta ? '<span class="sep"></span><span class="num">' + esc(meta) + "</span>" : "") +
    (live ? '<span class="badge live"><span class="dot live"></span>Live</span>' : outcome ? '<span class="sep"></span><span>' + outcome + "</span>" : "") + "</div>";
}
function workSum(id, text, who) {
  var open = !!state.open[id];
  return '<button class="work-sum" aria-expanded="' + open + '"' + act("toggle", id) + ">" + icon("right", "chev") + esc(text) + (who ? '<span class="stack" style="margin-left:4px">' + who.map(function (n) { return gremlinAv(n, 16); }).join("") + "</span>" : "") + "</button>";
}
function prCard(compact) {
  return '<div class="card deliv"><span class="ico">' + icon("pr") + '</span><div class="col"><span class="trunc" style="font-weight:600">Pair workers by short-lived code</span>' +
    '<span class="muted trunc" style="font-size:12.5px"><span class="mono">gremlet#31</span> <span class="sep"></span> Draft <span class="sep"></span> <span class="num" style="color:var(--diff-add)">+412</span> <span class="num" style="color:var(--diff-del)">−38</span> <span class="sep"></span> 5 of 5 checks passed</span></div>' +
    (compact ? "" : '<a class="btn btn-outline btn-sm" href="' + href("issue/GRM-142/changes", { scope: "committed" }) + '">Changes</a>') + "</div>";
}

function rs3() { return RUNSTATE[state.run]; }
function issueStream() {
  if (state.agentFilter && typeof AgentSession === "function") return AgentSession(state.agentFilter);
  var h = "";
  h += agentMsg("Sprocket", "Management · created this issue from GRM-120", "Mon 17:18",
    "<p>Pair a worker by a short-lived code. The worker prints a code and a link; a member confirms it in a client and picks the owner and the pool.</p><p>Done when a laptop and the server can both be paired on a fresh instance, with tests. The design is in <code>docs/architecture.md</code>, section 4.2.</p>");
  h += AssignedLine("Assigned to Core team by Management");
  h += runDiv(1, "assignment", "Mon 17:20", "6m 02s · 88k tokens" + compactMeta(), status("waiting", "Waiting on CI for gremlet#31"));
  h += '<div class="work">' + workSum("run1", "Worked for 6m 02s · 31 steps", ["Fizz", "Snag"]) +
    (state.open.run1 ? step("book", "read", "docs/architecture.md", "0.3s") + step("bolt", "Fizz", "Developer · 22 steps", "4m 48s") + CompactStep() + step("bolt", "Snag", "QA · 6 steps", "58s") + step("pr", "deliverable_submit", "gremlet#31", "1.1s") + step("clock", "wait", "CI on gremlet#31", "") : "") + RunChanges(1) + "</div>";
  h += agentMsg("Rivet", "Core team lead", "Mon 17:26", "<p>Pairing works end to end: the worker asks for a code, a member confirms it, and the worker receives its identity. Draft pull request is up. Expiry and single use are not in yet. I am waiting on CI.</p>");
  h += DeliverableCard("pr");
  h += runDiv(2, "a CI result", "Mon 17:41", "2m 10s · 31k tokens", status("done", "Finished"));
  h += '<div class="work">' + workSum("run2", "Worked for 2m 10s · 9 steps") +
    (state.open.run2 ? step("terminal", "bash", "cargo clippy -p gremlet-server", "41s") + editStep("edit", "crates/gremlet-server/src/pairing.rs", stepCount("r2"), "0.8s") + StepDiff("r2") + step("branch", "bash", "git push", "3.2s") : "") + RunChanges(2) + "</div>";
  h += agentMsg("Rivet", "Core team lead", "Mon 17:43", "<p>CI failed on clippy: a needless borrow in <code>pairing.rs</code>. Fixed and pushed. All five checks pass now.</p>");
  h += DeliverableCard(DLV[state.q.kind] && state.q.kind !== "pr" ? state.q.kind : "doc");
  h += personMsg("mira", "14:01", "<p>Codes should expire after 10 minutes and be single use. And show the key fingerprint on the confirm screen, so I can check I am pairing the machine in front of me.</p>");
  var live = state.run === "live" || state.run === "worker-offline" || state.run === "reseeded";
  h += runDiv(3, "your comment", "14:02", live ? "" : typeof runUsage === "function" && runUsage() ? "4m 31s · usage unknown" : "4m 31s · 44k tokens", state.run === "stopped" ? status("paused", "Stopped by you") : state.run === "needs" ? status("needs", "Needs you") : rs3() ? status(rs3().st, rs3().label) : "", live);
  h += agentMsg("Rivet", "Core team lead", "14:02", "<p>On it. Expiry and single use go into this issue. The fingerprint on the confirm screen is client work, so I filed it as <a class=\"link\" href=\"" + href("issue/GRM-143") + "\">GRM-143</a> for after this one.</p>");
  h += '<div class="work">' + workSum("run3", live ? "Working · 14 steps so far" : "Worked for 4m 31s · 16 steps", ["Fizz", "Snag"]);
  if (state.open.run3) {
    h += step("bolt", "thought", "for 8s", "") + step("issues", "issue_create", "GRM-143 · Show the key fingerprint when a worker is confirmed", "0.6s");
    h += '<div class="sub"><div class="sub-h">' + gremlinAv("Fizz", 20) + "<b>Fizz</b><span class=\"muted\">Developer</span><span class=\"grow\"></span>" +
      (live ? '<span class="status st-working">' + icon("st-working") + '<span class="num faint" style="font-size:12px">3m 40s</span></span>' : '<span class="num faint" style="font-size:12px">4m 02s</span>') +
      '<button class="btn btn-ghost btn-sm"' + act("pane", "session") + ">Session</button></div>" +
      '<p class="brief">Brief: add a 10-minute expiry and single use to pairing codes in gremlet-server. Reject a used or expired code with a typed error. Tests for both. Do not change the shape of the confirm response.</p>' +
      '<div class="steps">' +
      step("book", "read", "crates/gremlet-server/src/pairing.rs", "0.4s") +
      editStep("edit", "crates/gremlet-server/src/pairing.rs", stepCount("r3a"), "1.2s") + StepDiff("r3a") +
      editStep("edit", "crates/gremlet-server/tests/pairing.rs", stepCount("r3b"), "0.9s") + StepDiff("r3b") + OtherEdits() +
      (live ? step("st-working", "bash", "cargo nextest run -p gremlet-server pairing", "0:42", "running st-working") : step("terminal", "bash", "cargo nextest run -p gremlet-server pairing · 14 passed", "1m 04s")) +
      "</div></div>";
    h += '<div class="sub"><div class="sub-h">' + gremlinAv("Snag", 20, { mood: live ? "asleep" : null }) + "<b>Snag</b><span class=\"muted\">QA</span><span class=\"grow\"></span><span class=\"faint\" style=\"font-size:12px\">" + (live ? "Starts when Fizz is done" : "Not started") + "</span></div></div>";
  }
  h += RunChanges(3) + "</div>";
  h += personMsg("mira", "14:05", "<p>Accept the code in lower case too.</p>", icon("steer") + "Steer · read after step 12");
  if (state.run === "needs") {
    h += agentMsg("Rivet", "Core team lead", "14:07", "<p>Expiry, single use, and case-insensitive codes are in, with 14 tests. All five checks pass on <code>9c41e7a</code>, and Management approved the change. One thing is yours.</p>");
    h += AskCard(DATA.inbox[0]);
  } else if (state.run === "stopped") {
    h += '<div class="notice">' + icon("st-paused") + "You stopped this run at 14:06. The session and the workspace are saved. Nothing runs on this issue until you resume it.</div>";
  } else if (RUNSTATE[state.run]) {
    h += '<div class="notice">' + icon(STATUS[RUNSTATE[state.run].st][0]) + "<span>" + RUNSTATE[state.run].notice + "</span></div>" + (typeof GuardInStream === "function" ? GuardInStream() : "");
  } else {
    h += agentMsg("Rivet", "Core team lead", "14:05", '<p class="streaming">Noted: codes compare without regard to case. I will pass that to Fizz as soon as the tests finish, and add a test for it</p>');
  }
  state.sent.forEach(function (m) {
    if (m.pending) return;
    h += personMsg("mira", m.time, "<p>" + esc(m.text) + "</p>", m.note ? icon("user") + "Note for people · the team was not woken" : icon(m.mode === "interrupt" ? "bolt" : "steer") + (m.mode === "interrupt" ? "Interrupt · " : m.mode === "queue" ? "Queued · " : m.mode === "trigger" ? "" : "Steer · ") + m.status);
    if (m.reply) h += agentMsg("Rivet", "Core team lead", m.time, "<p>" + esc(m.reply) + "</p>");
  });
  return h;
}

// ---- the ask card (ux.md 4.3) ----
// Only the issue's responsible member answers an ask. For everyone else the card is disabled with the reason, and a
// person who may update the issue can take it over.
function waitsOn(n) { return n.who && !state.took[n.id] ? n.who : null; }
function mayUpdateIssue() { return state.q.as !== "member"; }
// A question shows every option the ask carries; the platform allows ten. ?ask=ten gives Management's question that many.
DATA.tenOptions = [["Servers", "atlas · containers · 4 of 8 slots free"], ["Laptops", "tomas-mbp · worktree · only while it is awake"], ["Servers, then laptops", "A laptop is used only when atlas is full"], ["Laptops, then servers", "atlas is used only when no laptop is awake"], ["atlas only", "A hire waits when atlas is full"], ["tomas-mbp only", "Only Tomás's runs can be placed there"], ["mira-mbp only", "Only your runs can be placed there"], ["The pool of the team that asked", "A hire runs where the team it helps runs"], ["A new pool", "I create it and ask you which workers join"], ["Ask me each time", "Every on-demand hire waits for your answer"]];
function askOptions(n) { return n.id === "n2" && state.q.ask === "ten" ? DATA.tenOptions : n.options; }
function askErr(id, text) { return state.askErr === id ? '<div class="err" role="alert">' + icon("alert", "sm") + text + "</div>" : ""; }
// The controls of a question, a manual step and a secret: the same in a conversation and in the inbox.
function askControls(n) {
  var off = waitsOn(n) ? " disabled" : "", t = team(n.team), h = n.prompt ? '<p class="ask-p">' + esc(n.prompt) + "</p>" : "";
  if (n.kind === "question") {
    h += '<div class="col" style="gap:6px">' + askOptions(n).map(function (o, i) {
      return '<button class="opt"' + off + act("answer", n.id + "|" + o[0]) + ">" + (i < 9 ? kbd(i + 1) : '<span class="kbd" style="visibility:hidden">0</span>') + "<span>" + esc(o[0]) + "<small>" + esc(o[1]) + "</small></span></button>";
    }).join("") + "</div>" +
      '<div class="ask-free"><input class="input" aria-label="Your own answer to ' + esc(t.name) + '" placeholder="Or answer in your own words"' + off + '><button class="btn btn-outline"' + off + act("answer-free", n.id) + ">Send</button></div>" + askErr(n.id, "Write an answer, or choose one above.");
  } else if (n.kind === "step") {
    h += (n.command ? '<div class="cmd"><code>' + esc(n.command) + '</code><button class="btn btn-ghost btn-sm"' + act("toast", "Command copied") + ">" + icon("copy", "sm") + "Copy</button></div>" : "") +
      '<div class="ask-free"><input class="input" aria-label="Note for ' + esc(t.name) + ', optional" placeholder="What you did (optional)"' + off + '><button class="btn btn-primary"' + off + act("answer", n.id + "|Done") + ">Done</button></div>";
  } else if (n.kind === "secret") {
    h += '<div class="ask-free"><input class="input mono" type="password" autocomplete="off" aria-label="Value of ' + esc(n.secret) + '" placeholder="Value of ' + esc(n.secret) + '"' + off + '><button class="btn btn-primary"' + off + act("answer-secret", n.id) + ">Save</button></div>" + askErr(n.id, "Enter the value first.") +
      '<p class="help" style="margin:0">Stored as <span class="mono">' + esc(n.secret) + "</span>, a secret of " + n.issue + ", and given to " + esc(t.name) + "'s runs on this issue. The value is never shown again. Anything a program prints enters the transcript, so use a token that is scoped to this work and can be revoked.</p>";
  }
  return h;
}
// Why this person cannot answer, and the one thing they may do about it.
function askOff(n) {
  var w = waitsOn(n); if (!w) return "";
  var first = esc(person(w).name.split(" ")[0]), ask = n.kind !== "failed";
  return '<div class="ask-off"><span class="mayans">' + personAv(w, 18) + "<span>" + (ask ? "Only " + first + " can answer: " + (person(w).they || "he") + " is responsible for this issue." : "Waiting on " + first + ", who is responsible for this issue.") + "</span></span>" +
    (mayUpdateIssue() ? '<button class="btn btn-outline"' + act("take-over", n.id) + '>Take over this issue</button><span class="d">You become responsible for ' + n.issue + ": " + (ask ? "its asks are yours to answer" : "its failed run is yours to retry") + ", and its usage is counted against you.</span>" :
      !ask ? "" : '<span class="d demo-note">For the demo: this is what a member who may not update the issue sees. Someone who may gets “Take over this issue” here.</span>') + "</div>";
}
function AskCard(n) {
  var t = team(n.team);
  var done = state.answered[n.id];
  if (done) return '<div class="ask answered"><div class="ask-h">' + icon("check", "sm") + esc(done) + "</div></div>";
  var off = waitsOn(n), dis = off ? " disabled" : "";
  var body = "<h3>" + esc(n.title) + "</h3>";
  if (n.facts) body += '<dl class="facts">' + n.facts.map(function (f) { return "<dt>" + esc(f[0]) + "</dt><dd>" + esc(f[1]) + "</dd>"; }).join("") + "</dl>";
  var foot = "";
  if (n.kind === "question" || n.kind === "step" || n.kind === "secret") {
    body += askControls(n);
  } else if (n.kind === "review") {
    foot = '<a class="btn btn-outline" href="' + href("issue/" + n.issue) + '">Open draft</a><span class="grow"></span><button class="btn btn-outline"' + dis + act("answer", n.id + "|Changes requested") + '>Request changes</button><button class="btn btn-primary"' + dis + act("answer", n.id + "|Approved") + ">Approve</button>";
  } else if (n.kind === "signin") {
    foot = '<span class="grow"></span>' + SigninActs();
  } else if (n.kind === "failed") {
    foot = off ? "" : '<span class="grow"></span><a class="btn btn-outline" href="' + href("issue/" + n.issue) + '">Open issue</a><button class="btn btn-primary"' + act("answer", n.id + "|Retried") + ">Retry</button>";
  } else if (state.confirming === n.id) {
    foot = '<span class="muted grow" style="font-size:12.5px">This cannot be undone.</span><button class="btn btn-ghost"' + act("confirm-cancel") + '>Cancel</button><button class="btn btn-solid"' + act("answer", n.id + "|Approved") + ">" + esc(n.confirm) + "</button>";
  } else {
    foot = '<span class="grow"></span><button class="btn btn-outline"' + dis + act("answer", n.id + "|Denied") + '>Deny</button><button class="btn btn-primary"' + dis + act(n.risk ? "confirm" : "answer", n.risk ? n.id : n.id + "|Approved") + ">Approve</button>";
  }
  var label = { approval: "Approval", question: "Question", step: "Manual step", secret: "Secret", review: "Review", hire: "Approval", signin: "Sign-in", failed: "Failed run" }[n.kind];
  return '<div class="ask' + (off ? " off" : "") + '" id="ask-' + n.id + '"><div class="ask-h">' + icon("st-needs", "sm") + label + '<span class="muted" style="font-weight:400">' + esc(t.name) + " " + esc(n.verb) + '</span></div><div class="ask-b">' + body + (foot ? '<div class="ask-f">' + foot + "</div>" : "") + askOff(n) + "</div></div>";
}

var RUNSTATE = {
  "worker-offline": { st: "offline", label: "Worker offline", what: "mira-mbp has not answered since 14:03. The run continues if it comes back.", btn: ["Move issue", "move"],
    notice: "mira-mbp went offline at 14:03. Nothing is lost: the worker keeps its events and sends them when it reconnects. On a personal worker a run waits as long as it takes.", hint: "Sent now. Rivet reads it when the worker is back." },
  limit: { st: "waiting", label: "Waiting on a limit", what: "mira-mbp's Claude Max 5-hour window resets at 16:40 (seen 14:06).", btn: null,
    notice: "Run 3 ended at 14:06 because mira-mbp's Claude Max limit was reached. It resumes by itself at 16:40. Until then Core team starts nothing that needs this login, and nobody is asked.", hint: "Sent now. Rivet reads it when the run resumes at 16:40." },
  budget: { st: "paused", label: "Paused by budget", what: "Core team used 20 of 20 hours of run time this week.", btn: ["Raise the limit", "raise"],
    notice: "Run 3 was stopped at 14:06: Core team reached its weekly run-time budget (20 h). The session and the workspace are saved. Raising the limit resumes it.", hint: "Sent now. Rivet reads it when the budget allows a run." },
  "team-paused": { st: "paused", label: "Cannot start", what: "Core team is paused. You paused it at 14:06, and nothing starts until someone resumes it.", act: "resume-team", arg: "core", btn: ["Resume Core team"],
    notice: "Core team was paused at 14:06. Nothing new starts on GRM-142 until someone resumes the team.", hint: "Sent now. Rivet reads it when the team resumes." },
  model: { st: "paused", label: "Cannot start", what: "Claude Max on mira-mbp does not offer Opus 5.5. Nothing starts until the model changes.", act: "toast", arg: "Opening the roster", btn: ["Change the model"],
    notice: "Run 3 would have used Opus 5.5, and mira-mbp's Claude Max does not offer it. Nothing falls back to another model.", hint: "Sent now. Rivet reads it when the model changes." },
  reseeded: { st: "working", label: "Working", what: "Fizz is running cargo nextest", btn: null,
    notice: "This issue moved to atlas at 13:58. oh-my-pi could not resume the session there, so Rivet continues in a new session that starts from a summary of this conversation, not from its earlier memory.", hint: "Rivet reads this after the current step." },
};
function Dock() {
  var t = team("core");
  var bar = "";
  var rs = RUNSTATE[state.run];
  if (rs) bar = '<div class="runbar">' + status(rs.st, rs.label) + '<span class="what trunc grow">' + rs.what + "</span>" + (rs.btn && (!coreCause() || mayClear(coreCause())) ? (rs.act ? '<button class="btn btn-outline btn-sm"' + act(rs.act, rs.arg || "") + ">" + rs.btn[0] + "</button>" : '<button class="btn btn-outline btn-sm"' + act("dialog", rs.btn[1]) + (rs.btn[2] ? ' data-arg2="' + rs.btn[2] + '"' : "") + ">" + rs.btn[0] + "</button>") : "") + "</div>";
  if (state.run === "live") {
    bar = '<div class="runbar">' + status("working", "Working") + '<span class="num muted">4m 12s</span><span class="sep"></span><span class="what trunc grow">Fizz is running <span class="mono">cargo nextest</span></span>' +
      '<button class="btn btn-ghost btn-sm"' + act("stop-run") + ">" + icon("stop", "sm") + "Stop</button></div>";
  } else if (state.run === "stopped") {
    bar = '<div class="runbar">' + status("paused", "Stopped by you") + '<span class="what grow">Held until you resume</span><button class="btn btn-outline btn-sm"' + act("resume-run") + ">" + icon("play", "sm") + "Resume</button></div>";
  } else if (state.run === "needs") {
    bar = state.answered.n1 ? '<div class="runbar">' + status("working", "Working") + '<span class="what grow">Rivet picked up your answer</span></div>' :
      '<div class="needbar">' + status("needs", "Needs you") + '<span class="grow trunc">Approve the merge of gremlet#31 into master</span><a class="btn btn-outline btn-sm" href="#ask-n1"' + act("scroll-ask") + ">Show</a></div>";
  }
  var modes = { steer: ["Steer", "Rivet reads this after the current step."], interrupt: ["Interrupt", "Stops the current step now, then Rivet reads this."], queue: ["Queue", "Rivet reads this when this run ends."], trigger: ["Send", "Starts a run on this issue."] };
  var mode = state.run === "live" || state.run === "reseeded" ? state.delivery : "trigger";
  var m = state.note ? ["Add note", "People on this issue see it. The team is not woken."] : rs && state.run !== "reseeded" ? ["Send", rs.hint] : modes[mode];
  var ph = state.note ? "Write a note for people on this issue" : state.run === "live" ? "Steer Core team on GRM-142" : "Message Core team about GRM-142";
  return '<div class="dock"><div class="dock-in">' + bar + PendingStrip() +
    '<div class="composer"><label class="sr" for="composer">Message</label><textarea id="composer" rows="1" placeholder="' + ph + '">' + esc(state.draft || "") + "</textarea>" +
    '<div class="comp-f"><button class="btn btn-ghost btn-sm btn-icon" title="Attach a file">' + icon("attach") + '<span class="sr">Attach a file</span></button><div class="ctx">' +
    '<button class="chip line"' + act("menu", "to") + ">" + (state.note ? icon("user", "sm") + "Note for people" : gremlinAv(t.lead, 16) + "Core team") + "</button>" +
    '<button class="chip line only-desk"' + act("menu", "model") + ">" + esc(t.harness) + ' <span class="sep"></span> Opus 5.5 <span class="sep"></span> high</button>' +
    '<button class="chip line only-desk"' + act("menu", "worker") + '><span class="dot" style="color:var(--status-done)"></span>' + runWorker() + "</button></div>" +
    '<span class="split"><button class="btn btn-primary btn-sm"' + act("send") + ">" + (mode === "interrupt" && !state.note ? icon("bolt", "sm") : "") + m[0] + ' <span class="only-desk" style="opacity:.6;font-weight:400">⏎</span></button>' +
    (state.run === "live" && !state.note ? '<button class="btn btn-primary btn-sm" aria-haspopup="menu" title="How this message is delivered"' + act("menu", "delivery") + ">" + icon("down", "sm") + '<span class="sr">Delivery</span></button>' : "") + "</span></div></div>" +
    '<div class="hint only-desk">' + m[1] + (state.run === "live" && !state.note && mode === "steer" ? " " + kbd("⌘") + kbd("⇧") + kbd("⏎") + " interrupts instead." : "") + "</div></div></div>";
}

function PaneOverview() {
  var checks = [["Rust (fmt, clippy, tests)", "4m 12s"], ["Dependencies", "38s"], ["Protocol (buf)", "21s"], ["Generated files", "44s"], ["Web (biome, tsc, vitest, build)", "2m 03s"]];
  var acct = team("core").account;
  // "This run" follows the run: the worker it is on now, and what pays for it there.
  var rw = runWorker(), rk = keyFor("oh-my-pi", "Anthropic"), onKey = rw === "atlas" && keySet(rk);
  var paid = rw === "atlas" ? (onKey ? "<span>Organization · Anthropic API key</span>" : "<span>None · oh-my-pi needs an organization key in a container</span>") :
    state.run === "provider" ? "<span>None · mira-mbp’s oh-my-pi login is xAI, and this team’s models are Anthropic’s</span>" :
    "<span>" + acct.worker + " · " + acct.label + '</span><span class="badge warn" title="oh-my-pi is not Anthropic\'s official client">At own risk</span>';
  return '<div class="sec"><dl class="props">' +
    "<dt>Status</dt><dd><button class=\"prop-btn\">" + (state.run === "needs" && !state.answered.n1 ? status("needs", "Needs you") : state.run === "stopped" ? status("paused", "Stopped") : rs3() && rs3().head ? status(rs3().head[0], rs3().head[1]) : status("working", "In progress")) + "</button></dd>" +
    '<dt>Team</dt><dd><span class="col how-col"><a class="prop-btn" href="' + href("team/core") + '">' + teamAv("core", 18) + '<span class="trunc">Core team</span></a><span class="faint how">' + "Assigned by Management" + "</span></span></dd>" +
    '<dt>Priority</dt><dd><button class="prop-btn">' + icon("chart", "sm") + "High</button></dd>" +
    '<dt>Project</dt><dd><button class="prop-btn">' + icon("branch", "sm") + "Gremlet</button></dd>" +
    '<dt>Labels</dt><dd><span class="chip">feature</span><span class="chip">worker</span></dd>' +
    '<dt>Parent</dt><dd><a class="prop-btn" href="' + href("issue/GRM-120") + '"><span class="mono muted">GRM-120</span><span class="trunc">Pair laptops and a server</span></a></dd>' +
    '<dt>Responsible</dt><dd>' + (state.run === "deactivated" || state.run === "deactivating" ? '<button class="prop-btn" title="Choose who is responsible for this issue">' + personAv("tomas", 18) + '<span class="trunc">Tomás Herrera</span><span class="chip line">Deactivated</span></button>' : '<button class="prop-btn" title="Usage on this issue is counted against this person">' + personAv("mira", 18) + '<span class="trunc">Mira Kovač</span></button>') + "</dd>" +
    "</dl></div>" +
    '<div class="sec"><div class="sec-h">Deliverables<span class="count">2</span></div>' +
    '<div class="lrow" style="grid-template-columns:auto minmax(0,1fr) auto">' + icon("pr") + '<span class="col"><span class="trunc" style="font-weight:500">Pair workers by short-lived code</span><span class="t2 trunc"><span class="mono">gremlet#31</span> · Open · ' + dlvWord("pr") + ' · <span style="color:var(--diff-add)">+412</span> <span style="color:var(--diff-del)">−38</span></span></span>' + icon("external", "sm") + "</div>" +
    '<div class="checks" style="margin-top:6px">' + checks.map(function (c) { return '<div class="check">' + statusIcon("done") + '<span class="trunc">' + c[0] + '</span><span class="res num">' + c[1] + "</span></div>"; }).join("") + "</div>" +
    '<p class="faint" style="font-size:12px;margin-top:6px">Passed at <span class="mono">9c41e7a</span>. New commits from this run will run them again.</p>' + DlvPaneRow() + "</div>" +
    '<div class="sec"><div class="sec-h">Runs<span class="count">3</span></div>' +
    '<a class="lrow" href="#run-3"' + act("scroll-run", "3") + ">" + statusIcon(state.run === "live" ? "working" : state.run === "needs" ? "needs" : "paused") + '<span class="col"><span>Run 3 <span class="muted">· your comment</span></span></span><span class="t2 num">' + (state.run === "live" ? "4m 12s · 41k" : typeof runUsage === "function" && runUsage() ? "4m 31s · " + runUsage() : "4m 31s · 44k") + "</span></a>" +
    '<a class="lrow" href="#run-2"' + act("scroll-run", "2") + ">" + statusIcon("done") + '<span class="col"><span>Run 2 <span class="muted">· CI result</span></span></span><span class="t2 num">2m 10s · 31k</span></a>' +
    '<a class="lrow" href="#run-1"' + act("scroll-run", "1") + ">" + statusIcon("waiting") + '<span class="col"><span>Run 1 <span class="muted">· assignment</span></span>' + (compactSeen() ? '<span class="t2">1 compaction</span>' : "") + '</span><span class="t2 num">6m 02s · 88k</span></a></div>' +
    '<div class="sec"><div class="sec-h">This run</div><dl class="props">' +
    '<dt>Worker</dt><dd><a class="prop-btn" href="' + href("worker/" + rw) + '">' + icon(rw === "atlas" ? "server" : "laptop", "sm") + rw + '<span class="dot" style="color:var(--status-done)"></span></a></dd>' + (typeof OwnTarget === "function" ? OwnTarget() : "") +
    '<dt>Account</dt><dd class="wrap">' + paid + "</dd>" +
    (rw === "atlas" ? (onKey ? '<dt>Limit</dt><dd class="wrap"><span class="t2 faint" style="font-size:12px">' + rk.limit + "</span></dd>" : "") : state.run === "provider" ? "" :
    '<dt>Limit</dt><dd><span class="col grow" style="gap:4px"><span class="meter"><i style="width:' + acct.used + '%"></i></span><span class="t2 faint" style="font-size:12px">' + acct.used + "% of the " + acct.window + " · resets " + acct.resets + "</span></span></dd>") +
    "</dl></div>" + (typeof IssueSecrets === "function" ? IssueSecrets() : "");
}

Screens.issue = {
  title: function (args) { var i = issueByKey(args[0]); return (i ? i.key + " " + i.title : "Issue"); },
  render: function (args) {
    var i = issueByKey(args[0]) || DATA.issues[0];
    if (typeof IssueOther === "function" && i.key !== "GRM-142") return IssueOther(i);
    if (args[1] === "changes") return IssueChanges(i);
    if (args[1] === "doc") return IssueDocument(i);
    var paneTabs = [["overview", "Overview"], ["session", "Session"], ["changes", "Changes"], ["terminal", "Terminal"], ["context", "Context"]];
    var panes = { overview: PaneOverview, session: typeof PaneSession === "function" ? PaneSession : PaneOverview, changes: typeof PaneChanges === "function" ? PaneChanges : PaneOverview, context: typeof PaneContext === "function" ? PaneContext : PaneOverview, terminal: typeof PaneTerminal === "function" ? PaneTerminal : PaneOverview };
    var st = state.run === "needs" && !state.answered.n1 ? status("needs", "Needs you") : state.run === "stopped" ? status("paused", "Stopped") : rs3() && rs3().head ? status(rs3().head[0], rs3().head[1]) : status("working", "In progress");
    return (typeof ScenarioBanner === "function" ? ScenarioBanner() : "") +
      '<div class="issue" data-pane="' + (state.paneOpen ? "open" : "closed") + '" data-sheet="' + (state.sheet ? "open" : "closed") + '">' +
      '<section class="convo" aria-label="Conversation">' +
      '<header class="vh"><a class="btn btn-ghost btn-icon only-phone" href="' + href("issues") + '" aria-label="Back">' + icon("back") + '</a><div class="vh-t"><span class="key">' + i.key + '</span><h1 class="trunc">' + esc(i.title) + '</h1></div><span class="only-desk">' + st + '</span><span class="grow"></span>' + ViewSwitch("convo") +
      '<a class="chip only-desk" href="' + href("team/core") + '">' + teamAv("core", 16) + "Core team</a>" +
      '<button class="btn btn-ghost btn-icon" title="More"' + act("menu", "issue") + ">" + icon("more") + '<span class="sr">More actions</span></button>' +
      '<button class="btn btn-ghost btn-icon only-desk" title="Toggle the context pane" aria-pressed="' + state.paneOpen + '"' + act("toggle-pane") + ">" + icon("pane") + '<span class="sr">Context pane</span></button>' +
      '<button class="btn btn-ghost btn-icon only-phone" title="Details"' + act("sheet") + ">" + icon("pane") + '<span class="sr">Details</span></button></header>' +
      '<div class="stream" data-scroll="stream" data-stick tabindex="0"><div class="stream-in">' + issueStream() + "</div></div>" + Dock() + "</section>" +
      '<aside class="pane" aria-label="Issue context"><div class="pane-tabs"><div class="tabs" role="tablist">' + paneTabs.map(function (p) {
        return '<button class="tab" role="tab" aria-selected="' + (state.pane === p[0]) + '"' + act("pane", p[0]) + ">" + p[1] + "</button>";
      }).join("") + '</div><button class="btn btn-ghost btn-icon only-phone"' + act("sheet") + ' aria-label="Close">' + icon("x") + "</button></div>" +
      '<div class="pane-body" data-scroll="pane">' + panes[state.pane]() + "</div></aside></div>";
  },
};

Actions.toggle = function (id) { state.open[id] = !state.open[id]; };
Actions.pane = function (p) { state.pane = p; state.paneOpen = true; if (window.innerWidth <= 760) state.sheet = true; };
Actions["toggle-pane"] = function () { state.paneOpen = !state.paneOpen; };
Actions.sheet = function () { state.sheet = !state.sheet; };
Actions["scroll-run"] = function (n, el, ev) { ev.preventDefault(); var t = document.getElementById("run-" + n); if (t) t.scrollIntoView({ block: "start" }); return false; };
Actions["scroll-ask"] = function (a, el, ev) { ev.preventDefault(); var t = document.querySelector(".stream .ask"); if (t) t.scrollIntoView({ block: "center" }); return false; };
Actions["stop-run"] = function () { state.run = "stopped"; state.stick = true; toast("Run stopped. The session and workspace are saved."); };
Actions["resume-run"] = function () { state.run = "live"; state.stick = true; };
Actions.confirm = function (id) { state.confirming = id; };
Actions["confirm-cancel"] = function () { state.confirming = null; };
Actions.answer = function (arg) {
  var p = arg.split("|"); var n = DATA.inbox.filter(function (x) { return x.id === p[0]; })[0];
  var text = (n.kind === "question" ? "You chose “" + p[1] + "”" : p[1] === "Done" ? "You marked this done" : p[1] === "Retried" ? "You started the run again" : "You " + p[1].toLowerCase().replace("approved", "approved this").replace("denied", "denied this")) + " · just now";
  state.answered[p[0]] = text; state.confirming = null; state.askErr = null;
  var undoable = !n.risk || p[1] === "Denied";
  toast(n.kind === "question" ? "Answer sent to " + team(n.team).name : (p[1] === "Done" ? "Marked done" : p[1]) + ". " + team(n.team).name + " picks it up.", undoable ? function () { delete state.answered[p[0]]; } : null);
};
// A free answer is always offered, with or without options.
Actions["answer-free"] = function (id, el) {
  var v = (el.parentNode.querySelector("input").value || "").trim(), n = DATA.inbox.filter(function (x) { return x.id === id; })[0];
  if (!v) { state.askErr = id; return; }
  state.askErr = null; state.answered[id] = "You answered “" + (v.length > 60 ? v.slice(0, 57) + "…" : v) + "” · just now";
  toast("Answer sent to " + team(n.team).name, function () { delete state.answered[id]; });
};
// A secret is stored and never shown again, so saving it has no undo.
Actions["answer-secret"] = function (id, el) {
  var v = el.parentNode.querySelector("input").value, n = DATA.inbox.filter(function (x) { return x.id === id; })[0];
  if (!v) { state.askErr = id; return; }
  state.askErr = null; state.answered[id] = "You saved " + n.secret + " · just now";
  toast("Saved. " + team(n.team).name + " picks it up.");
};
Actions["take-over"] = function (id) {
  var n = DATA.inbox.filter(function (x) { return x.id === id; })[0];
  state.took[id] = true;
  toast("You are responsible for " + n.issue + " now. It is under Needs you.", function () { delete state.took[id]; });
};
Actions.send = function () {
  var ta = document.getElementById("composer"); var text = ta ? ta.value.trim() : "";
  if (!text) { if (ta) ta.focus(); return false; }
  var mode = state.note ? "note" : state.run === "live" ? state.delivery : "trigger";
  var m = { text: text, time: "14:06", mode: mode, note: state.note, pending: !state.note && state.run === "live", status: mode === "steer" ? "waiting for the current step" : mode === "interrupt" ? "stopping the current step" : mode === "queue" ? "read when this run ends" : "starting a run" };
  state.sent.push(m); state.draft = ""; state.stick = true;
  if (!state.note && mode !== "queue") m.t = setTimeout(function () {
    m.pending = false;
    m.status = mode === "interrupt" ? "step stopped, read at once" : mode === "trigger" ? "run 4 started" : "read after step 14";
    m.reply = "Got it. I will work that in.";
    if (mode === "trigger") state.run = "live";
    state.stick = true; render();
  }, mode === "steer" ? 2600 : 1300);
};
function PendingStrip() {
  var list = state.sent.filter(function (m) { return m.pending; });
  if (!list.length) return "";
  return '<div class="pending" role="list" aria-label="Messages not delivered yet">' + list.map(function (m) {
    var n = state.sent.indexOf(m);
    return '<div class="pend" role="listitem">' + icon(m.mode === "interrupt" ? "bolt" : m.mode === "queue" ? "clock" : "steer", "sm") + '<span class="trunc grow">' + esc(m.text) + '</span><span class="faint only-desk" style="font-size:12px;white-space:nowrap">' + (m.mode === "queue" ? "Queued · read when this run ends" : m.mode === "interrupt" ? "Interrupt · stopping the step" : "Steer · read after the current step") + "</span>" +
      (m.mode === "interrupt" ? "" : '<button class="btn btn-ghost btn-sm"' + act("pend-now", n) + ' title="Stop the current step and deliver this now">Send now</button>') +
      '<button class="btn btn-ghost btn-sm"' + act("pend-edit", n) + '>Edit</button><button class="btn btn-ghost btn-sm btn-icon"' + act("pend-cancel", n) + ' title="Cancel this message">' + icon("x", "sm") + '<span class="sr">Cancel this message</span></button></div>';
  }).join("") + "</div>";
}
Actions["pend-now"] = function (n) { var m = state.sent[n]; if (!m) return; clearTimeout(m.t); m.mode = "interrupt"; m.pending = false; m.status = "step stopped, read at once"; m.reply = "Got it. I will work that in."; state.stick = true; };
Actions["pend-edit"] = function (n) { var m = state.sent[n]; if (!m) return; clearTimeout(m.t); state.sent.splice(n, 1); state.draft = m.text; toast("Back in the box. Rivet has not read it."); };
Actions["pend-cancel"] = function (n) { var m = state.sent[n]; if (!m) return; clearTimeout(m.t); state.sent.splice(n, 1); toast("Message cancelled. Rivet never saw it."); };
Actions.menu = function (which, el) {
  var items = {
    delivery: [
      { act: "set-delivery", arg: "steer", icon: "steer", label: "Steer", sub: "Read after the current step", kbd: kbd("⏎") },
      { act: "set-delivery", arg: "interrupt", icon: "bolt", label: "Interrupt", sub: "Stop the current step now", kbd: kbd("⌘") + kbd("⇧") + kbd("⏎") },
      { act: "set-delivery", arg: "queue", icon: "clock", label: "Queue", sub: "Read when this run ends" },
      "-",
      { act: "dialog", arg: "new-issue", icon: "plus", label: "New issue for Core team", sub: "Goes to its queue instead of this run" },
    ],
    to: [
      { act: "set-note", arg: "0", icon: "teams", label: "Core team", sub: "Rivet reads it and acts on it" },
      { act: "set-note", arg: "1", icon: "user", label: "Note for people", sub: "Does not wake the team" },
    ],
    model: [
      { act: "toast", arg: "Model for this issue set to Opus 5.5, high", icon: "check", label: "Opus 5.5 · high", sub: "The team's default" },
      { act: "toast", arg: "This issue now runs on Sonnet 5.5 from the next run", label: "Sonnet 5.5 · high", sub: "For this issue only, from the next run" },
      "-",
      { act: "go", arg: "team/core/roster", icon: "teams", label: "Edit the roster", sub: "Models of the lead and each subagent" },
    ],
    worker: [
      { act: "go", arg: "worker/mira-mbp", icon: "laptop", label: "mira-mbp", sub: "Online · 2 of 3 workspaces · your laptop" },
      "-",
      { act: "dialog", arg: "move", icon: "move", label: "Move this issue to another worker", sub: "Session and workspace follow" },
    ],
    issue: [
      { act: "toast", arg: "Link copied", icon: "copy", label: "Copy link" },
      { act: "pane", arg: "context", icon: "book", label: "What this team was told", sub: "The context of this run" },
      { act: "dialog", arg: "move", icon: "move", label: "Move to another worker" },
      { act: "toast", arg: "You are now responsible for this issue", icon: "user", label: "Take over as responsible", sub: "Usage is counted against you" },
      "-",
      { act: "stop-run", icon: "pause", label: "Pause this issue", sub: "Stops the run and holds the issue" },
      { act: "dialog", arg: "end-run", icon: "x", label: "End the run now", sub: "Without waiting for its worker" },
    ],
    org: [
      { act: "go", arg: "settings", icon: "gear", label: "Organization settings" },
      { act: "go", arg: "settings/members", icon: "user", label: "Members" },
      "-",
      { act: "dialog", arg: "stop-all", icon: "pause", label: "Pause all teams", sub: "Stops every run in Gremlet HQ" },
      "-",
      { act: "go", arg: "sign-in", icon: "arrow", label: "Sign out", sub: "Mira Kovač" },
    ],
  }[which];
  if (typeof moreMenus === "function" && !items) items = moreMenus(which, el);
  openMenu(el, items || []);
  return false;
};
Actions["set-delivery"] = function (m) { state.delivery = m; };
Actions["set-note"] = function (v) { state.note = v === "1"; };
document.addEventListener("input", function (ev) { if (ev.target.id === "composer") state.draft = ev.target.value; });
document.addEventListener("keydown", function (ev) {
  if (ev.target.id === "composer" && ev.key === "Enter" && !ev.shiftKey && !ev.isComposing) {
    ev.preventDefault();
    if ((ev.metaKey || ev.ctrlKey)) state.delivery = "interrupt";
    if (Actions.send() !== false) render();
  } else if (ev.target.id === "composer" && ev.key === "Enter" && ev.shiftKey && (ev.metaKey || ev.ctrlKey)) {
    ev.preventDefault(); state.delivery = "interrupt"; if (Actions.send() !== false) render();
  }
});
