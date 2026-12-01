// Hiring policy, budgets along the tree, hire requests, the import preview, the workspace policy of a project,
// and repository access. Each function here is called from the screen it belongs to.

// ---- repository access ----
function AccessChip(id) {
  var a = access(id);
  if (a === "read") return '<span class="chip line">' + icon("eye", "sm") + "Reads only</span>";
  if (a === "none") return '<span class="chip line">' + icon("lock", "sm") + "No checkout</span>";
  return "";
}
function AccessBlock(id) {
  var t = team(id), pr = DATA.projects[t.project], a = (state.accessSel || {})[id] || access(id);
  if (!pr.repo) return "";
  var changed = a !== access(id);
  return '<div class="block"><div class="block-h"><h3 class="grow">Repository access</h3><span class="faint only-desk" style="font-size:12px">Only a person changes this</span></div>' +
    '<div class="setrow one-col"><span class="row">' + icon("branch") + '<b style="font-weight:600">' + esc(pr.repo) + '</b></span><span class="seg" role="group" aria-label="Access of ' + esc(t.name) + " to " + esc(pr.repo) + '">' + ["write", "read", "none"].map(function (k) { return '<button aria-pressed="' + (a === k) + '"' + act("access-set", id + "|" + k) + ">" + ACCESS[k][0] + "</button>"; }).join("") + '</span><span class="d">' + ACCESS[a][1] + (a === "read" ? " Build and test output goes to its scratch space at <span class=mono>/scratch</span>. It reads a copy pinned to one revision for each run, so it never sees another team’s half-done edits." : a === "write" ? " It has the copy it writes to itself while it works." : "") + "</span></div>" +
    (changed ? '<div class="setrow"><span class="d" style="grid-column:1 / -1">' + icon("clock", "sm") + " Applies from " + esc(t.name) + "’s next run. The run in progress keeps the access it started with.</span></div>" : "") +
    '<div class="setrow"><span>One agent with less</span><span class="muted">' + (a === "write" ? "Snag (QA): read" : "Nobody") + '</span><span class="d">An agent of the roster can have less than its team, never more. ' + (t.harness === "Claude Code" ? "" : esc(t.harness) + " cannot tell which subagent wrote a file, so on this team the narrower access is an instruction, not a lock.") + "</span></div></div>";
}
Actions["access-set"] = function (arg) {
  var p = arg.split("|"); state.accessSel = state.accessSel || {}; state.accessSel[p[0]] = p[1];
  toast(team(p[0]).name + " has " + ACCESS[p[1]][0].toLowerCase() + " access from its next run");
};
function HireAccessRow(pr, T) {
  if (!pr.repo) return "";
  var a = T.access || "write";
  return '<label for="h-access">Repository</label><div><select id="h-access" class="select">' + ["write", "read", "none"].map(function (k) { return "<option" + (k === a ? " selected" : "") + ">" + ACCESS[k][0] + " · " + { write: "commits, pushes, opens pull requests", read: "builds and tests, cannot change it", none: "no checkout" }[k] + "</option>"; }).join("") + '</select><p class="help">' + esc(pr.repo) + ". The template says " + ACCESS[a][0].toLowerCase() + ". Only a person changes it later, and a change applies from the team’s next run.</p></div>";
}
// What a team with read access sees and says when a write is refused. Shown on Management’s issue.
function RefusedWrite() {
  return runDiv(3, "a review request", "13:41", "3m 05s · 37k tokens", status("done", "Finished")) +
    '<div class="work">' + step("file", "read", "crates/gremlet-server/src/pairing.rs", "0.3s") + step("terminal", "bash", "cargo nextest run -p gremlet-server pairing · output in /scratch", "0:51") +
    '<div class="step refused">' + icon("x") + '<span class="trunc"><span class="what">edit</span> <span class="arg">crates/gremlet-server/src/pairing.rs</span></span><span class="dur">refused</span></div><div class="out">Read-only file system: Management has read access to gremlet/gremlet.</div></div>' +
    '<div class="notice">' + icon("eye") + "<span>The edit was refused and nothing changed. Management reads gremlet/gremlet and cannot change it; it was told so at the start of the run, with its scratch path. " + '<a class="link" href="' + href("team/mgmt/settings") + '">Repository access</a></span></div>' +
    agentMsg("Sprocket", "Management lead", "13:44", "<p>I reviewed gremlet#31 at <code>9c41e7a</code>: the 14 tests pass here too. The error text for an expired code has a typo. I cannot change the repository, so I left it as a review comment for Core team instead of fixing it myself.</p>");
}

// ---- hiring policy ----
function polForce(r) { return r.team != null ? [r.team, "team"] : r.project != null ? [r.project, "project"] : [r.org, "org"]; }
function polMode() { return { off: "Only people hire", propose: "Proposes each hire", auto: "Hires inside the limits" }[state.staffMode]; }
function PolicyTable(scope) {
  var cols = scope === "org" ? ["org"] : scope === "project" ? ["org", "project"] : ["org", "project", "team"];
  var head = { org: "Gremlet HQ", project: "Gremlet", team: "Management" };
  var cell = function (r, c) {
    var v = r[c], w = scope === "org" ? 190 : 156;
    if (c !== scope || isMember()) return v == null ? '<span class="faint">as above</span>' : esc(v);
    var above = c === "org" ? "" : "<option>as above</option>";
    if (r.k === "mode") return c === "project" ? '<span class="muted">' + esc(v) + "</span>" : scope === "team" ? esc(polMode() || v) + ' <span class="faint">· set under Staffing, above</span>' : '<select class="select" style="width:' + w + 'px" aria-label="' + esc(r.name) + '"><option>Hires inside the limits</option><option>Proposes each hire · the default</option><option>Only people hire</option></select>';
    if (r.k === "idle") return c === "project" ? '<span class="faint">as above</span>' : '<select class="select" style="width:' + w + 'px" aria-label="' + esc(r.name) + '">' + above + "<option>A day</option><option>An hour</option><option>A week</option></select>";
    if (r.k === "answers") return '<select class="select" style="width:' + w + 'px" aria-label="' + esc(r.name) + '">' + above + "<option>The member responsible for the issue</option><option>Mira Kovač</option><option>Tomás Herrera</option></select>";
    if (r.k === "rate") return '<span class="row" style="gap:6px"><input class="input num" style="width:52px" aria-label="' + esc(r.name) + ", " + head[c] + '" value="' + (v == null ? "" : parseInt(v, 10)) + '" placeholder="–"><select class="select" style="width:auto;min-width:0" aria-label="Period of ' + esc(r.name) + '"><option>a day</option><option>a week</option><option>a month</option></select></span>';
    if (r.k === "carve" && scope === "org") return '<span class="pol-four">' + [["10", "h of run time"], ["", "M tokens"], ["", "runs"], ["60", "$"]].map(function (f) { return '<label><input class="input num" style="width:52px" value="' + f[0] + '" placeholder="–" aria-label="Largest budget for one hire, ' + f[1] + '"><span class="muted">' + f[1] + "</span></label>"; }).join("") + "</span>";
    var looser = state.q.pol === "looser" && r.k === "teams";
    return '<input class="input num" style="width:112px" aria-label="' + esc(r.name) + ", " + head[c] + '" value="' + (looser ? 8 : v == null ? "" : esc(v)) + '" placeholder="as above"' + (looser ? ' aria-invalid="true"' : "") + ">" + (looser ? '<div class="err" role="alert" style="max-width:240px">' + icon("alert", "sm") + "<span>Gremlet HQ says 6. A project can only be narrower: choose 6 or fewer.</span></div>" : "");
  };
  return '<div style="overflow-x:auto"><table class="tbl pol"><thead><tr><th>Limit</th>' + cols.map(function (c) { return "<th" + (c !== scope ? ' class="optc"' : "") + ">" + head[c] + "</th>"; }).join("") + (scope === "org" ? "" : "<th>In force</th>") + "</tr></thead><tbody>" + DATA.policy.map(function (r) {
    var f = polForce(r); if (r.k === "mode" && scope === "team" && polMode()) f = [polMode(), "team"];
    return "<tr><td>" + esc(r.name) + (r.help && scope === "org" ? '<span class="d">' + esc(r.help) + "</span>" : "") + "</td>" + cols.map(function (c) { return "<td" + (c !== scope ? ' class="optc"' : "") + ' data-l="' + head[c] + '">' + cell(r, c) + "</td>"; }).join("") + (scope === "org" ? "" : '<td data-l="In force"><b style="font-weight:600">' + esc(f[0]) + "</b>" + (r.now != null ? ' <span class="faint num">· ' + r.now + " now</span>" : "") + "</td>") + "</tr>";
  }).join("") + "</tbody></table></div>";
}
function NewIssueSay(pk, pick, say) {
  var c = pick === "core" ? coreCause() : null, free = pk === "GRM" && pick !== "mgmt" ? ' <button class="link"' + act("new-team", "mgmt") + ">Management is free.</button>" : "";
  if (c && c.team) return '<div class="callout cant' + (c.person ? " warn" : "") + '" style="margin-left:0">' + icon(c.person ? "alert" : "clock") + "<span><b>Core team cannot start this" + (c.person ? "." : " yet.") + "</b> " + c.say + (c.person ? (mayClear(c) ? "" : " " + c.who + " can clear it.") : " It starts by itself then.") + free + "</span>" + causeBtn(c) + "</div>";
  return '<div class="callout">' + statusIcon(pick === "core" || pick === "core2" ? "working" : pick === "web" ? "waiting" : "idle") + "<span><b>" + say[0] + "</b> " + say[1] + free + "</span></div>";
}
function HiringPolicySettings() {
  return '<h2 class="h2">Hiring policy</h2><p class="lead">What a managing team may hire by itself. A project and a managing team can only be narrower than this, and every hire must pass all three. The check is in the one place a hire is made, so the interface, the API and a team’s own tools meet the same limits.</p>' +
    (isMember() ? '<p class="faint" style="font-size:12.5px">Owners and admins set the hiring policy.</p>' : "") + '<div class="block">' + PolicyTable("org") + "</div>" +
    '<div class="block"><div class="block-h"><h3>Narrower in</h3></div>' +
    '<a class="setrow" href="' + href("project/GRM/settings") + '"><span class="row">' + icon("branch") + '<b style="font-weight:600">Gremlet</b><span class="muted">· project</span></span><span class="row"><span class="chip line">4 teams on demand</span>' + icon("right", "sm") + "</span></a>" +
    '<a class="setrow" href="' + href("team/mgmt/settings") + '"><span class="row">' + teamAv("mgmt", 20) + '<b style="font-weight:600">Management</b><span class="muted">· managing team</span></span><span class="row" style="flex-wrap:wrap;justify-content:flex-end"><span class="chip line">1 level</span><span class="chip line">4 hires a day</span><span class="chip line">8 h a hire</span>' + icon("right", "sm") + "</span></a>" +
    '<a class="setrow" href="' + href("project/LCH/settings") + '"><span class="row">' + icon("folder") + '<b style="font-weight:600">Launch</b><span class="muted">· project</span></span><span class="row"><span class="faint" style="font-size:12px">as Gremlet HQ</span>' + icon("right", "sm") + "</span></a></div>" +
    '<div class="callout">' + icon("shield") + "<span><b>A team cannot change any of this.</b> A managing team can ask for one hire beyond a limit, and a person answers that one request. Raising a limit is done here, by a person.</span></div>";
}
function ProjectHiring(k) {
  var p = DATA.projects[k];
  return '<div class="block"><div class="block-h"><h3 class="grow">Hiring into ' + esc(p.name) + '</h3><a class="link" style="font-size:12.5px" href="' + href("settings/hiring") + '">Hiring policy of Gremlet HQ</a></div>' +
    '<div class="setrow"><span><b style="font-weight:600">Managing teams may hire into this project</b></span>' + sw(true, "Managing teams may hire into " + p.name) + '<span class="d">Off: only people hire here. A managing team that tries is refused and told why.</span></div>' +
    (k === "GRM" ? PolicyTable("project") : '<div class="setrow"><span class="muted">Nothing is narrower here than in Gremlet HQ.</span><button class="btn btn-outline btn-sm"' + act("toast", "Pick the limit to narrow for Launch") + ">Narrow a limit</button></div>") + "</div>";
}

// ---- budgets along the tree ----
function subUse(id) { return [id].concat(subtree(id)).reduce(function (a, k) { var b = team(k).budget; return [a[0] + b.limit, a[1] + b.used]; }, [0, 0]); }
function hrs(n) { return String(Math.round(n * 10) / 10); }
function BudgetLine(id) {
  var b = team(id).budget, ks = subtree(id), pct = Math.min(100, Math.round((b.used / b.limit) * 100));
  var below = ks.reduce(function (n, k) { return n + team(k).budget.limit; }, 0);
  return '<span class="oc-bud"><span class="meter' + (pct >= 100 ? " bad" : pct >= 80 ? " warn" : "") + '"><i style="width:' + pct + '%"></i></span><span class="num">' + hrs(b.used) + " of " + b.limit + " h" + (team(id).parent ? " carved" : "") + (ks.length ? " · " + below + " h carved below" : "") + "</span></span>";
}
function RollBudget(id) {
  var u = subtree(id).reduce(function (a, k) { var b = team(k).budget; return [a[0] + b.limit, a[1] + b.used]; }, [0, 0]);
  return " · " + hrs(u[1]) + " h used of " + u[0] + " h carved";
}
function BudgetTree(id) {
  var t = team(id), p = DATA.projects[t.project], total = Number(p.budget.split(" of ")[1].replace(" h", ""));
  var own = kids(id).filter(function (k) { return team(k).project === t.project; }), other = kids(id).filter(function (k) { return team(k).project !== t.project; });
  var carved = own.reduce(function (n, k) { return n + team(k).budget.limit; }, 0), usedBelow = own.reduce(function (n, k) { return n + team(k).budget.used; }, 0);
  var left = total - carved - t.budget.used, ceiling = state.budCeil === "own";
  var seg = function (v, col, o) { return '<i style="width:' + (v / total) * 100 + "%;background:var(--" + col + ")" + (o ? ";opacity:" + o : "") + '"></i>'; };
  var row = function (k) {
    var c = team(k), b = c.budget, pct = Math.round((b.used / b.limit) * 100), cross = c.project !== t.project;
    return "<tr><td><a class=row href='" + href("team/" + k) + "'>" + teamAv(k, 20) + '<span class="trunc">' + esc(c.name) + "</span>" + (c.onDemand ? '<span class="chip line">' + icon("bolt", "sm") + "On demand</span>" : "") + '</a></td><td class="r" data-l="Carved">' + b.limit + ' h</td><td><span class="col" style="gap:3px;min-width:84px"><span class="meter' + (pct >= 80 ? " warn" : "") + '"><i style="width:' + pct + '%"></i></span><span class="faint num" style="font-size:12px">' + hrs(b.used) + " h used</span></span></td><td class='muted optc' style='font-size:12.5px'>" + (cross ? "From " + esc(DATA.projects[c.project].name) + "’s budget, its own project" : c.onDemand ? "Returns to " + esc(t.name) + " when it is dismissed" : "") + '</td><td class="r"><button class="btn btn-ghost btn-sm"' + act("toast", "Change what " + c.name + " holds, inside what " + t.name + " has left") + ">Change</button></td></tr>";
  };
  return '<div class="block"><div class="block-h" style="flex-wrap:wrap"><h3 class="grow">Budget under ' + esc(t.name) + '</h3><span class="seg" role="group" aria-label="Ceiling"><button aria-pressed="' + !ceiling + '"' + act("bud-ceil", "project") + ">The project’s budget</button><button aria-pressed=" + '"' + ceiling + '"' + act("bud-ceil", "own") + ">Its own ceiling</button></span></div>" +
    '<div class="block-b col" style="gap:8px"><span>' + (ceiling ? esc(t.name) + " and every team under it share a ceiling of their own, " + '<input class="input num" style="width:64px;display:inline-block" value="48" aria-label="Ceiling in hours"> h a week, inside ' + esc(p.name) + "’s " + total + " h." : esc(t.name) + " staffs inside " + esc(p.name) + "’s budget of <b>" + total + " h</b> of run time a week. Each hire carves a part of it for the new team.") + "</span>" +
    '<span class="sbar" role="img" aria-label="' + carved + " hours carved, " + hrs(t.budget.used) + " used by " + esc(t.name) + ", " + hrs(left) + ' left">' + seg(usedBelow, "chart-1") + seg(carved - usedBelow, "chart-1", 0.35) + seg(t.budget.used, "chart-2") + "</span>" +
    '<span class="leg"><span><i style="background:var(--chart-1)"></i>' + hrs(usedBelow) + ' h used by its teams</span><span><i style="background:var(--chart-1);opacity:.35"></i>' + carved + " h carved to " + own.length + ' teams</span><span><i style="background:var(--chart-2)"></i>' + hrs(t.budget.used) + " h used by " + esc(t.name) + '</span><span><i style="background:var(--secondary)"></i><b style="font-weight:600;color:var(--foreground)">' + hrs(left) + " h left to carve</b></span></span></div>" +
    '<div style="overflow-x:auto"><table class="tbl bud"><thead><tr><th>Team</th><th class="r">Carved</th><th>Used this week</th><th class="optc"></th><th></th></tr></thead><tbody>' + own.concat(other).map(row).join("") + "</tbody></table></div>" +
    '<div class="setrow"><span class="d" style="grid-column:1 / -1">What a team’s children hold never adds up to more than the team holds. ' + esc(t.name) + " can carve and take back budgets below it; it cannot raise its own.</span></div></div>";
}
Actions["bud-ceil"] = function (v) { state.budCeil = v; };

// ---- hire requests ----
var HIRE_STATE = { draft: ["todo", "Draft"], waiting: ["needs", "Waiting for a person"], ready: ["done", "Ready"], denied: ["failed", "Denied"], withdrawn: ["canceled", "Withdrawn"] };
function MadeBy(id) { var h = DATA.hires.filter(function (x) { return x.made === id; })[0]; return h ? HireLink(h.id) + ". " : ""; }
function HireLink(id) { return '<button class="link"' + act("dialog", "hire-request") + ' data-arg2="' + id + '">Hire request ' + id + "</button>"; }
function HireCard(h, n) {
  var m = team(h.team), pr = DATA.projects[h.project], T = template(h.tpl), w = DATA.workers[h.worker], st = HIRE_STATE[h.state];
  var payer = person(issueByKey(h.issue) && issueByKey(h.issue).team === "web" ? "tomas" : "mira");
  var done = n && state.answered[n.id];
  var agents = '<table class="mini"><tbody>' + CREW[h.tpl].map(function (a) { return "<tr><td>" + a[0] + '</td><td class="muted">' + esc(h.harness) + '</td><td class="muted">' + a[1] + " · " + a[2] + "</td></tr>"; }).join("") + "</tbody></table>";
  var facts = [
    ["For", '<a class="link" href="' + href("issue/" + h.issue) + '">' + h.issue + "</a> " + esc((issueByKey(h.issue) || {}).title || "") + ". " + esc(h.why)],
    ["Team", "From the " + T.name + " template, version 2. Reports to " + esc(m.name) + ", works in " + esc(pr.name) + "."],
    ["Agents", agents],
    ["Runs on", esc(h.worker) + " · " + w.kind.toLowerCase() + " · " + w.isolation.toLowerCase() + " · " + (w.cap - w.workspaces) + " of " + w.cap + " slots free. " + esc(h.harness) + " is installed there" + (h.state === "ready" ? " and answered at 13:54." : ".")],
    ["Responsible", esc(person(m.responsible).name) + ", as for " + esc(m.name)],
    ["Pays", esc(payer.name.split(" ")[0]) + ": " + (payer === person("tomas") ? "he" : "she") + " is responsible for " + h.issue + ", where this work comes from. Runs use " + esc(h.worker) + "’s " + (h.harness === "Codex CLI" ? "ChatGPT Pro" : "Claude Max")],
    ["May do", "At most what " + esc(m.name) + " may: free inside its workspace; asks before it merges, publishes, sends, deploys or deletes. It cannot hire: its template lists no teams under it."],
  ];
  if (pr.repo) facts.push(["Repository", ACCESS[T.access][0] + " access to " + esc(pr.repo) + ". On " + esc(h.worker) + " it " + (h.worker === "atlas" ? "takes turns with Core team 2 on the one shared checkout." : "gets a worktree per issue.")]);
  facts.push(["Budget", "Carves <b>" + h.carve + " h</b> a week from what " + esc(m.name) + " has left. It returns when the team is dismissed."]);
  facts.push(["Afterwards", "Dismissed after a day with no open issue. No limit moves."]);
  if (typeof hireFacts === "function") hireFacts(h, facts);
  var limits = h.limits.length ? '<div class="col" style="gap:0"><div class="sec-h" style="margin:0 0 2px">Counts against</div>' + h.limits.map(function (l) { return '<div class="lim' + (l[3] ? " over" : "") + '">' + icon(l[3] ? "alert" : "check", "sm") + "<span>" + esc(l[0]) + (l[2] ? ' <span class="faint">· ' + esc(l[2]) + "</span>" : "") + '</span><b class="num">' + l[1] + "</b></div>"; }).join("") + "</div>" : "";
  var foot = "", note = "";
  if (h.state === "waiting" && n && !done && !isMember() && state.q.who !== "approver") {
    foot = state.confirming === n.id ? '<span class="muted grow" style="font-size:12.5px">The team is hired at once and starts on ' + h.issue + '.</span><button class="btn btn-ghost"' + act("confirm-cancel") + '>Cancel</button><button class="btn btn-solid"' + act("answer", n.id + "|Approved") + ">Hire " + esc(h.name) + "</button>" :
      '<label class="sr" for="reply-' + h.id + '">Reply to ' + esc(m.name) + '</label><input id="reply-' + h.id + '" class="input grow" style="min-width:160px" placeholder="Reply to ' + esc(m.name) + ' (optional)"><button class="btn btn-outline"' + act("answer", n.id + "|Denied") + '>Deny</button><button class="btn btn-primary"' + act("confirm", n.id) + ">Approve</button>";
    note = '<p class="faint" style="font-size:12px">A denial with a reply goes back to ' + esc(m.name) + ", which may send a changed request. Approving twice never hires twice: the request makes one team.</p>";
  } else if (done) note = '<div class="callout">' + icon("check") + "<span><b>" + esc(done) + "</b> " + (done.indexOf("approved") >= 0 ? esc(h.name) + " is being hired. The request is ready once the team exists and " + esc(h.harness) + " answers on " + esc(h.worker) + "." : esc(m.name) + " was told.") + "</span></div>";
  else if (h.state === "draft") note = '<div class="callout">' + icon("edit") + "<span><b>" + esc(h.by) + " is still writing this request.</b> You can read it. There is nothing to answer until it is submitted, and it may change.</span></div>";
  else if (h.state === "ready") note = '<div class="callout">' + icon("check") + "<span><b>Ready.</b> The team exists and its harness answered on " + esc(h.worker) + '. <a class="link" href="' + href("team/" + h.made) + '">Open ' + esc(team(h.made).name) + "</a></span></div>";
  else if (h.state === "denied") note = '<div class="callout">' + icon("x") + "<span><b>" + esc(person(h.who).name) + " denied it</b> and wrote: “" + esc(h.reply) + "” Nothing was hired.</span></div>";
  else if (h.state === "withdrawn") note = '<div class="callout">' + icon("history") + "<span><b>Withdrawn by " + esc(h.by) + ".</b> " + esc(h.why) + " Nothing was hired.</span></div>";
  else if (typeof hireNote === "function") note = hireNote(h);
  return '<div class="ask' + (h.state === "waiting" && !done ? "" : " answered") + '" id="ask-' + (n ? n.id : h.id) + '"><div class="ask-h">' + icon("bolt", "sm") + "Hire request" + '<span class="muted" style="font-weight:400">' + (h.id ? h.id + (h.rev > 1 ? " · revision " + h.rev : "") + " · " : "") + esc(m.name) + '</span><span class="grow"></span>' + status(done ? (done.indexOf("approved") >= 0 ? "working" : "failed") : st[0], done ? (done.indexOf("approved") >= 0 ? "Approved" : "Denied") : st[1]) + '</div><div class="ask-b"><h3>Hire “' + esc(h.name) + "” into " + esc(pr.name) + "</h3>" +
    (h.earlier && !done ? '<p class="muted" style="font-size:12.5px">' + esc(h.earlier) + "</p>" : "") +
    '<dl class="facts">' + facts.map(function (f) { return "<dt>" + f[0] + "</dt><dd>" + f[1] + "</dd>"; }).join("") + "</dl>" + limits + note + (foot ? '<div class="ask-f">' + foot + "</div>" : "") + "</div></div>";
}
function HireRequests(id) {
  var list = DATA.hires.filter(function (h) { return h.team === id; });
  return '<div class="block"><div class="block-h"><h3 class="grow">Hire requests</h3><span class="faint" style="font-size:12px">' + list.length + " this week</span></div>" + list.map(function (h) {
    var st = HIRE_STATE[h.state], n = DATA.inbox.filter(function (x) { return x.hire === h.id; })[0];
    return '<button class="setrow" style="grid-template-columns:minmax(0,1fr);width:100%;text-align:left"' + act("dialog", "hire-request") + ' data-arg2="' + h.id + '"><span class="col" style="gap:2px;min-width:0"><span class="row" style="gap:8px"><b class="trunc grow" style="font-weight:600;min-width:0">' + esc(h.name) + "</b>" + status(n && state.answered[n.id] ? "working" : st[0], n && state.answered[n.id] ? "Answered" : st[1]) + '</span><span class="muted" style="font-size:12.5px">' + esc(DATA.projects[h.project].name) + " · for " + h.issue + " · " + h.ago + '</span><span class="muted trunc" style="font-size:12.5px">' + esc(h.why) + "</span></span></button>";
  }).join("") + '<div class="setrow"><span class="d" style="grid-column:1 / -1">Every hire by ' + esc(team(id).name) + " is a request. Inside the limits it is ready at once and nobody is asked. Beyond a limit, or when " + esc(team(id).name) + " only proposes, it waits for a person.</span></div></div>";
}
Dialogs["hire-request"] = function (arg) {
  var h = hire(arg) || DATA.hires[0], n = DATA.inbox.filter(function (x) { return x.hire === h.id; })[0];
  return '<div class="dialog wide" role="dialog" aria-modal="true" aria-labelledby="hr-h"><div class="dlg-h"><h2 id="hr-h">Hire request ' + h.id + '</h2><span class="grow"></span><button class="btn btn-ghost btn-icon" aria-label="Close"' + act("close-dialog", "force") + ">" + icon("x") + '</button></div><div class="dlg-b">' + HireCard(h, n) + (typeof CapacityAsk === "function" ? CapacityAsk(h) : "") +
    '<div class="col" style="gap:2px"><div class="sec-h" style="margin:0 0 2px">History</div>' + hireHistory(h).map(function (e) { return '<div class="lim">' + icon("clock", "sm") + "<span>" + esc(e[1]) + '</span><span class="faint num">' + e[0] + "</span></div>"; }).join("") + "</div></div></div>";
};
function Authority(id) {
  var t = team(id);
  var may = ["Create issues for them, and give or move an issue among them", "Read and comment on their issues and sessions", "Pause and resume their runs", "Dismiss the ones it hired on demand", "Carve and take back their budgets, inside its own"];
  var not = ["Change what they are allowed to do", "Change their harness", "Change who is responsible for them", "Change who they report to"];
  return '<div class="block"><div class="block-h"><h3>What ' + esc(t.name) + ' may do with the teams under it</h3></div><div class="block-b hire-cols"><div class="col" style="gap:4px">' + may.map(function (x) { return '<span class="lim">' + icon("check", "sm") + "<span>" + x + "</span><span></span></span>"; }).join("") + '</div><div class="col" style="gap:4px">' + not.map(function (x) { return '<span class="lim">' + icon("lock", "sm") + '<span class="muted">' + x + "</span><span></span></span>"; }).join("") + '</div></div><div class="setrow"><span class="d" style="grid-column:1 / -1">The same rule holds for every team under it, in any project: Launch team is in Launch and still answers to ' + esc(t.name) + ". It sees only what " + esc(person(t.responsible).name) + " may see.</span></div></div>";
}
function StaffingMore(id) {
  return BudgetTree(id) + '<div class="block"><div class="block-h"><h3 class="grow">Hiring policy in force</h3><a class="link" style="font-size:12.5px" href="' + href("settings/hiring") + '">Hiring policy of Gremlet HQ</a></div>' + PolicyTable("team") + '<div class="setrow"><span class="d" style="grid-column:1 / -1">A hire must pass every column. This team can only be narrower than its project, and its project narrower than Gremlet HQ.</span></div></div>' + HireRequests(id) + Authority(id);
}

// ---- the preview of everything a hire or an import creates ----
function CreationPreview(x) {
  var sec = function (title, body, n) { return '<div class="pv-sec"><div class="sec-h" style="margin:0">' + title + (n != null ? '<span class="count">' + n + "</span>" : "") + "</div>" + body + "</div>"; };
  var list = function (rows) { return rows.map(function (r) { return '<div class="lim' + (r[2] ? " over" : "") + '">' + icon(r[2] ? "alert" : r[3] || "check", "sm") + "<span>" + r[0] + '</span><span class="muted" style="text-align:right">' + (r[1] || "") + "</span></div>"; }).join(""); };
  return '<div class="pv">' + (x.versions ? sec("Templates it brings", list(x.versions), x.versions.length) : "") +
    sec("Agents", '<table class="mini"><tbody>' + x.agents.map(function (a) { return "<tr><td>" + a[0] + "</td><td>" + a[1] + '</td><td class="muted">' + a[2] + '</td><td class="muted">' + a[3] + "</td></tr>"; }).join("") + "</tbody></table>", x.agents.length) +
    sec("Where it runs and who pays", list(x.runs)) + sec("What the teams may do", list(x.grants)) + sec("Limits and budgets it sets", list(x.limits)) +
    sec("Secrets it will ask for", x.secrets.length ? list(x.secrets.map(function (s) { return ['<span class="mono">' + s[0] + "</span>", s[1], false, "key"]; })) : '<span class="muted" style="font-size:12.5px">None.</span>', x.secrets.length) +
    sec("Defaults Gremlet applies", x.defaults.length ? list(x.defaults.map(function (d) { return [d[0], d[1], false, "book"]; })) + '<p class="faint" style="font-size:12px">The template did not state these. Nothing else is filled in, and each stays marked as a default on the team.</p>' : '<span class="muted" style="font-size:12.5px">None: the template states every limit, harness, model and permission it needs.</span>', x.defaults.length) + "</div>";
}
function HirePreview(T, pk, boss) {
  var pr = DATA.projects[pk], ids = T.children ? [T.root].concat(T.children.filter(function (c) { return c.min > 0; }).map(function (c) { return c.tpl; })) : [T.id];
  var agents = [];
  ids.forEach(function (id) { CREW[id].forEach(function (a) { agents.push([template(id).name, a[0], "Codex CLI", a[1] + " · " + a[2]]); }); });
  return '<details class="pv-d" open><summary>Everything this creates</summary>' + CreationPreview({
    agents: agents,
    runs: [["atlas, a server, in containers", "5 of 8 slots free"], ["Mira Kovač is responsible", "Usage is counted against her, unless an issue has another responsible member"], ["Codex CLI on atlas", "atlas has no credential for it yet: no login and no organization key", true]],
    grants: ids.map(function (id) { return [template(id).name + (pr.repo ? " · " + ACCESS[template(id).access][0].toLowerCase() + " access to " + esc(pr.repo) : " · works in the project’s Drive"), id === T.root ? "May hire inside the ranges" : "Asks before anything leaves its workspace"]; }),
    limits: [["Budget", "20 h a week" + (boss ? ", carved from " + esc(team(boss).name) : ", inside " + esc(pr.name) + "’s " + pr.budget.split(" of ")[1])]].concat(T.children ? T.children.map(function (c) { return [template(c.tpl).name + " teams", c.min + " at the start, up to " + c.max]; }) : []).concat([["One issue at a time for each team", "From the template"]]),
    secrets: pr.repo && T.id !== "writing" ? [["CARGO_REGISTRY_TOKEN", "Already set in " + esc(pr.name)]] : [],
    defaults: T.builtin ? [] : [["Budget of the Writing team", "The template names none, so the hours above are your choice here"], ["Model of the Editor", "The template names none: the harness’s default"]],
  }) + "</details>";
}
// ---- import a template file ----
Dialogs.import = function () {
  var imp = state.importDone || state.q.imp;
  if (imp) return ImportOther(imp);
  var bad = !!state.importBad;
  var tree = '<div class="tt"><div class="tt-row">' + gremlinAv("Ledger", 28) + '<span class="col"><b style="font-weight:600">Support desk</b><span class="muted trunc" style="font-size:12px">Lead, dispatcher, analyst · a new project, “Support”, with no repository</span></span><span class="chip line">1</span></div><div class="tt-row sub">' + gremlinAv("Docket", 28) + '<span class="col"><b style="font-weight:600">Triage team</b><span class="muted trunc" style="font-size:12px">Lead, two responders · in Support</span></span><span class="chip line">1 at the start · up to 3</span></div><div class="tt-row sub">' + gremlinAv("Rivet", 28) + '<span class="col"><b style="font-weight:600">Development team</b><span class="muted trunc" style="font-size:12px">Lead, engineering manager, developer, QA · in a project you pick</span></span><span class="chip line">0 at the start · up to 1</span></div></div>';
  var body = bad ? '<div class="callout bad">' + icon("alert") + "<span><b>This file cannot be imported.</b> Nothing was created.</span></div>" +
    '<div class="col" style="gap:4px"><div class="lim over">' + icon("alert", "sm") + "<span><b>Two versions of one template.</b> Support desk asks for Development version 3, and its Triage team asks for Development version 2. A tree uses one version of a template.</span><span></span></div>" +
    '<div class="lim over">' + icon("alert", "sm") + "<span><b>A loop.</b> Triage lists Escalation under it, and Escalation lists Triage. A template cannot contain itself.</span><span></span></div></div>" +
    '<p class="muted" style="font-size:12.5px">Fix the file where it was exported and import it again.</p>' :
    '<div class="hire-cols"><div class="col" style="gap:6px"><div class="sec-h" style="margin:0">The tree it describes</div>' + tree + '<p class="muted" style="font-size:12.5px">Importing adds the templates to Gremlet HQ. Nothing is hired until you hire from them, and hiring shows this same list first.</p></div>' +
    CreationPreview({
      versions: [["Support desk", "version 4 · new here"], ["Triage", "version 2 · new here"], ["Development", "version 2 · already here, the same", false, "copy"]],
      agents: [["Support desk", "Team lead", "Claude Code", "Opus 5.5 · high"], ["Support desk", "Dispatcher", "Claude Code", "Sonnet 5.5 · medium"], ["Support desk", "Analyst", "Claude Code", "Sonnet 5.5 · high"], ["Triage", "Team lead", "Claude Code", "Sonnet 5.5 · high"], ["Triage", "Responder ×2", "Claude Code", "not stated"]],
      runs: [["Pool: servers", "atlas · 4 of 8 slots free"], ["Responsible member", "Chosen when you hire"]],
      grants: [["Support desk · may hire Triage and Development inside the ranges", "Automatic inside the limits"], ["Triage · no repository", "Asks before it sends anything outside Gremlet"], ["Development · write access to the repository of its project", "As the template here"]],
      limits: [["Triage teams", "1 at the start, up to 3"], ["Development teams", "0 at the start, up to 1"], ["Budget of Support desk", "10 h a week"], ["Largest budget for one hire", "4 h a week"], ["Idle time before dismissal", "An hour"]],
      secrets: [["HELPDESK_TOKEN", "Asked for at the first hire"], ["STATUS_PAGE_KEY", "Asked for at the first hire"]],
      defaults: [["Model of the two Triage responders", "The harness’s default model"], ["Budget of a Triage team", "None of its own: only what Support desk carves for it"], ["Repository access of Triage", "None: its project has no repository"]],
    }) + "</div>";
  return '<div class="dialog wide" role="dialog" aria-modal="true" aria-labelledby="im-h"><div class="dlg-h"><h2 id="im-h">Import a template</h2><span class="grow"></span><span class="chip line">' + icon("file", "sm") + (bad ? "old-desk.gremlet-template" : "support-desk.gremlet-template") + '</span><button class="btn btn-ghost btn-icon" autofocus aria-label="Close"' + act("close-dialog", "force") + ">" + icon("x") + '</button></div><div class="dlg-b">' + body + '</div><div class="dlg-f" style="flex-wrap:wrap"><button class="btn btn-ghost btn-sm"' + act("import-bad") + ">" + (bad ? "Show a file that imports" : "Show a file that is refused") + '</button><span class="grow"></span><button class="btn btn-ghost"' + act("close-dialog", "force") + ">Cancel</button>" + (bad ? '<button class="btn btn-primary" disabled>Add 2 templates</button>' : '<button class="btn btn-outline"' + act("import-done", "hire") + '>Add and hire…</button><button class="btn btn-primary"' + act("import-done") + ">Add 2 templates</button>") + "</div></div>";
};
Actions["import-bad"] = function () { state.importBad = !state.importBad; };
Actions["import-done"] = function (then) { state.importDone = null; if (then) { state.dialog = { name: "hire" }; toast("Support desk and Triage are in Team templates. Development was already there."); } else state.importDone = "done"; };

// ---- workspace policy of a project ----
var WS_FIELD = { mode: "Checkouts", disk: "Disk budget", root: "Where", paths: "Paths" };
function wsBar(w) {
  var total = w.budget;
  return '<span class="sbar" role="img" aria-label="' + w.used + " of " + w.budget + ' GB used">' + w.parts.map(function (p) { return '<i style="width:' + (p[1] / total) * 100 + "%;background:var(--" + p[2] + ')"></i>'; }).join("") + '</span><span class="leg">' + w.parts.map(function (p) { return '<span><i style="background:var(--' + p[2] + ')"></i>' + esc(p[0]) + ' <span class="num">' + p[1] + " GB</span></span>"; }).join("") + "</span>";
}
function WorkerWs(k, name) {
  var w = DATA.workspace[k].workers[name], wk = DATA.workers[name], full = state.run === "disk" && name === "atlas";
  var waiting = state.run === "checkout" && name === "atlas" ? [["core", "GRM-142", "12 min"]] : [];
  var used = full ? 119.2 : w.used;
  return '<div class="block"><div class="block-h">' + icon(wk.kind === "Server" ? "server" : "laptop") + '<h3><a href="' + href("worker/" + name) + '">' + esc(name) + '</a></h3><span class="chip line">' + esc(w.mode) + '</span><span class="grow"></span><span class="num' + (full ? "" : " muted") + '" style="font-size:12.5px' + (full ? ";color:var(--status-failed);font-weight:600" : "") + '">' + used + " of " + w.budget + " GB</span></div>" +
    '<div class="block-b col" style="gap:8px"><span class="muted" style="font-size:12.5px">' + esc(w.has) + "</span>" + wsBar(w) +
    (full ? '<div class="callout bad">' + icon("alert") + "<span><b>No room for another workspace.</b> GRM-142 is held until space is freed. Kept build output is the largest part that can go. " + '<button class="link"' + act("dialog", "disk") + ">Free space</button></span></div>" : "") + "</div>" +
    (w.lease ? '<div class="setrow" style="grid-template-columns:16px minmax(0,1fr) auto">' + icon("key") + '<span class="col"><span><b style="font-weight:600">' + esc(team(w.lease.team).name) + "</b> holds the checkout for " + '<a class="link" href="' + href("issue/" + w.lease.issue) + '">' + w.lease.issue + '</a> <span class="muted">· since ' + w.lease.since + " · " + w.lease.holds + '</span></span><span class="muted" style="font-size:12.5px">' + (waiting.length ? "Next: " + waiting.map(function (q) { return esc(team(q[0]).name) + " for " + q[1] + ", waiting " + q[2]; }).join("; ") + "." : "Nobody is waiting for it.") + "</span></span>" + (waiting.length ? status("queued", "1 waiting") : "<span></span>") + "</div>" : "") +
    (w.readers ? '<div class="setrow" style="grid-template-columns:16px minmax(0,1fr)">' + icon("eye") + '<span class="muted" style="font-size:12.5px">' + esc(w.readers) + "</span></div>" : "") +
    w.rows.map(function (r) { return '<a class="setrow ws-row" style="grid-template-columns:16px minmax(0,1fr) auto" href="' + href("issue/" + r[0]) + '">' + statusIcon(r[2]) + '<span class="trunc"><span class="mono muted">' + r[0] + "</span> " + esc(team(r[1]).name) + '</span><span class="muted" style="font-size:12.5px">' + esc(r[3]) + "</span></a>"; }).join("") + "</div>";
}
function wsResolve(k, tid, wid) {
  var p = DATA.workspace[k], t = team(tid), wo = p.overrides.filter(function (o) { return o.on === "worker" && o.id === wid; })[0], to = p.overrides.filter(function (o) { return o.on === "team" && o.id === tid; })[0];
  var pick = function (key, base) { var a = wo && wo.set.filter(function (s) { return s[0] === key; })[0], b = to && to.set.filter(function (s) { return s[0] === key; })[0]; return b ? [b[1], t.name] : a ? [a[1], wid] : [base, DATA.projects[k].name]; };
  var acc = access(tid);
  var rows = [["Checkouts", pick("mode", "A worktree per issue")], ["Fetched", ["Without file contents of old history", DATA.projects[k].name]], ["Paths", pick("paths", "The whole tree")], ["Disk budget", pick("disk", p.disk + " GB")], ["Most workspaces", [String(p.max), DATA.projects[k].name]]];
  return '<dl class="facts">' + rows.map(function (r) { return "<dt>" + r[0] + "</dt><dd>" + esc(r[1][0]) + ' <span class="chip line" style="height:18px;font-size:11px">' + esc(r[1][1]) + "</span></dd>"; }).join("") + "<dt>This team</dt><dd>" + (acc === "read" ? "Reads only, so it does not use the checkout at all: it gets a read-only copy at the revision it reviews." : acc === "none" ? "Has no checkout." : "Writes" + (rows[0][1][0].indexOf("hared") > 0 || rows[0][1][0].indexOf("xisting") > 0 ? ", so it holds the one checkout while its run or a background command lives, and the next writing team waits." : " in a directory of its own.")) + "</dd></dl>";
}
function ProjectWorkspace(k) {
  var p = DATA.projects[k], ws = DATA.workspace[k];
  if (!p.repo || !ws) return '<div class="page"><div class="page-in"><div class="empty">' + Gremlin.svg("Folder", { size: 56 }) + "<h2>" + esc(p.name) + " has no repository</h2><p>Its files live in the project’s Drive, which every workspace mounts. There is nothing to clone and no checkout to share.</p></div></div></div>";
  var mode = state.wsMode || ws.mode, fetch = state.wsFetch || ws.fetch, cur = WS_MODES.filter(function (m) { return m[0] === mode; })[0];
  var tid = state.wsTeam || "web", wid = state.wsWorker || "atlas";
  var opt = function (list, v) { return list.map(function (o) { return '<option value="' + o[0] + '"' + (o[0] === v ? " selected" : "") + ">" + esc(o[1]) + "</option>"; }).join(""); };
  return '<div class="page"><div class="page-in stack-v" style="max-width:860px;gap:16px"><p class="lead">How ' + esc(p.repo) + " reaches a worker: how many checkouts exist, how much is fetched, and how much disk they may use. A worker or a team can differ where it must.</p>" +
    '<div class="block"><div class="block-h"><h3>Checkouts</h3></div><div class="mode-grid">' + WS_MODES.map(function (m) { return '<button class="pick mode" aria-pressed="' + (mode === m[0]) + '"' + act("ws-mode", m[0]) + '><b style="font-weight:600">' + m[1] + (m[0] === "worktree" ? ' <span class="badge">Default</span>' : "") + "</b><small>" + m[2] + "</small></button>"; }).join("") + '</div><div class="setrow"><span class="d" style="grid-column:1 / -1">' + cur[3] + (mode === "shared" || mode === "existing" ? " A team holds the checkout while its run or a background command of its run lives. When it lets go, its work is saved, the tree is cleaned, and the next team starts on its own branch with its own saved work." : "") + "</span></div>" +
    (mode === "shared" || mode === "existing" ? '<div class="setrow"><span>Build output between teams</span><span class="seg"><button aria-pressed="true">Keep</button><button aria-pressed="false">Clean</button></span><span class="d">Kept: the next team builds faster and is told what was left. Cleaned: every team starts from a tree with nothing ignored in it.</span></div>' : "") + "</div>" +
    '<div class="block"><div class="block-h">' + icon("branch") + '<h3 class="grow">' + esc(p.repo) + '</h3><span class="faint only-desk" style="font-size:12px">' + esc(ws.sizes) + '</span></div><div class="setrow one-col"><span>What is fetched</span><span class="seg seg-stack" role="group" aria-label="What is fetched">' + [["full", "Everything"], ["blobless", "History without old file contents"]].map(function (f) { return '<button aria-pressed="' + (fetch === f[0]) + '"' + act("ws-fetch", f[0]) + ">" + f[1] + "</button>"; }).join("") + '<button aria-pressed="false" disabled title="Later">Recent history only</button></span><span class="d">' + (fetch === "full" ? "Every commit and every file of every commit. The slowest to fetch and the largest on disk." : "Every commit, so log, blame and merges work, and a file’s old contents only when something asks for them. The default.") + " Recent history only breaks merges on long-lived branches; it comes later and is never a default.</span></div>" +
    '<div class="setrow one-col"><span>Paths</span><span class="row" style="flex-wrap:wrap"><span class="chip">The whole tree</span><button class="chip line"' + act("toast", "Name a directory, for example crates/") + ">" + icon("plus", "sm") + 'Add a path</button></span><span class="d">With paths, a workspace holds only those directories, and large files are fetched only inside them. A team template can name paths of its own; a team gets the project’s paths plus its own.</span></div></div>' +
    '<div class="block"><div class="block-h"><h3>Limits on each worker</h3></div><div class="setrow"><span>Most workspaces of this project</span><input class="input num" style="width:72px" value="' + ws.max + '" aria-label="Most workspaces"><span class="d">At the limit, the waiting issue that was used longest ago is parked: its work is saved, its directory is removed, and it comes back at its next run. A running workspace is never touched.</span></div>' +
    '<div class="setrow"><span>Disk budget</span><span class="row"><input class="input num" style="width:72px" value="' + ws.disk + '" aria-label="Disk budget in GB"><span class="muted">GB</span></span><span class="d">Counts the repository’s copy, workspaces, kept build output and saved work. When it is full and nothing can be freed, a run is held and says so, with what holds the space.</span></div>' +
    '<div class="setrow"><span>When an issue closes</span><select class="select" style="width:200px" aria-label="When an issue closes"><option>Remove its workspace</option><option>Keep the last 2 warm</option></select></div>' +
    '<div class="setrow"><span>Copies for teams that only read</span><input class="input num" style="width:72px" value="' + ws.readers + '" aria-label="Reader copies"><span class="d">Teams with read access share one read-only copy for each revision being read. Past this number a reading run waits for a copy.</span></div>' +
    '<div class="setrow"><span>Wait for a worker that has the repository</span><span class="row"><input class="input num" style="width:72px" value="10" aria-label="Minutes"><span class="muted">min</span></span><span class="d">After that a worker without it is used, and the issue shows how long the fetch will take. The last full fetch took 17 min 40 s, on atlas.</span></div></div>' +
    '<div class="block"><div class="block-h"><h3 class="grow">Where it differs</h3><button class="btn btn-outline btn-sm"' + act("toast", "Pick a worker, then the settings that differ there") + '>For a worker</button><button class="btn btn-outline btn-sm"' + act("toast", "Pick a team, then the settings that differ for it") + ">For a team</button></div>" +
    ws.overrides.map(function (o) { return '<div class="setrow" style="grid-template-columns:minmax(0,1fr) auto"><span class="col" style="gap:4px"><span class="row">' + (o.on === "worker" ? icon(DATA.workers[o.id].kind === "Server" ? "server" : "laptop") + '<b style="font-weight:600">' + esc(o.id) + "</b>" : teamAv(o.id, 20) + '<b style="font-weight:600">' + esc(team(o.id).name) + "</b>") + '<span class="muted">· ' + (o.on === "worker" ? "worker" : "team") + '</span></span><span class="row" style="flex-wrap:wrap">' + o.set.map(function (s) { return '<span class="chip">' + WS_FIELD[s[0]] + ": " + esc(s[1]) + "</span>"; }).join("") + '</span></span><span class="faint only-desk" style="font-size:12px">Set by ' + esc(o.by) + "</span></div>"; }).join("") +
    '<div class="setrow"><span class="d" style="grid-column:1 / -1">The most specific setting wins: a team’s over a worker’s, a worker’s over the project’s.</span></div>' +
    '<div class="block-b col" style="gap:10px;border-top:1px solid var(--border)"><span class="row" style="flex-wrap:wrap"><b style="font-weight:600">What applies to</b><select id="ws-team" class="select" style="width:150px" aria-label="Team">' + opt(projectTeams(k).map(function (id) { return [id, team(id).name]; }), tid) + '</select><span class="muted">on</span><select id="ws-worker" class="select" style="width:140px" aria-label="Worker">' + opt(Object.keys(ws.workers).map(function (n) { return [n, n]; }), wid) + "</select></span>" + wsResolve(k, tid, wid) + "</div></div>" +
    '<section class="col" style="gap:12px"><div class="sec-h" style="margin:0">On the workers now</div>' + Object.keys(ws.workers).map(function (n) { return WorkerWs(k, n); }).join("") + "</section></div></div>";
}
Actions["ws-mode"] = function (m) { state.wsMode = m; toast("Applies to workspaces made from now on. Existing ones stay as they are until their issue closes."); };
Actions["ws-fetch"] = function (f) { state.wsFetch = f; };
document.addEventListener("change", function (ev) {
  if (ev.target.id === "ws-team") { state.wsTeam = ev.target.value; render(); }
  if (ev.target.id === "ws-worker") { state.wsWorker = ev.target.value; render(); }
});
function WorkerRepos(w) {
  var ws = DATA.workspace.GRM.workers[w.name];
  if (!ws) return "";
  return '<section class="col" style="gap:8px"><div class="row"><div class="sec-h grow" style="margin:0">Repositories and disk</div><a class="link" style="font-size:12.5px" href="' + href("project/GRM/workspace") + '">Workspace settings of Gremlet</a></div>' + WorkerWs("GRM", w.name) + "</section>";
}

// ---- a run that waits for the checkout, and a run held by a full disk ----
RUNSTATE.checkout = { st: "queued", label: "Waiting for the checkout", what: "Core team 2 holds the checkout on atlas for GRM-144. Core team is next.", btn: ["See the queue", "checkout"],
  notice: "Run 3 ended at 14:06 when this issue moved to atlas, and run 4 is queued. atlas keeps one checkout of gremlet/gremlet that one writing team uses at a time. Core team 2 holds it for GRM-144 and lets go when its run and its background commands end. Core team is next; nothing is lost while it waits.", hint: "Sent now. Rivet reads it when Core team gets the checkout." };
RUNSTATE.disk = { st: "paused", label: "Held: no disk space", what: "atlas has 0.8 GB left of the 120 GB Gremlet may use there.", btn: ["Free space", "disk"],
  notice: "Run 3 ended at 14:06 when this issue moved to atlas, and run 4 is held. atlas has no room for its workspace: Gremlet uses 119.2 of its 120 GB there, and nothing that is safe to remove is left. The run starts by itself when space is freed.", hint: "Sent now. Rivet reads it when the run can start." };
Dialogs.checkout = function () {
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="co-h"><div class="dlg-h"><h2 id="co-h">The checkout of gremlet/gremlet on atlas</h2></div><div class="dlg-b"><p class="muted">atlas keeps one checkout of this repository. One writing team uses it at a time.</p>' +
    '<div class="block"><div class="setrow" style="grid-template-columns:28px minmax(0,1fr) auto">' + teamAv("core2", 28) + '<span class="col"><b style="font-weight:600">Core team 2 holds it</b><span class="muted" style="font-size:12.5px">For GRM-144, since 13:54. Its run is live, and <span class="mono">cargo watch</span> runs in the background.</span></span>' + status("working", "Working") + '</div><div class="setrow" style="grid-template-columns:28px minmax(0,1fr) auto">' + teamAv("core", 28) + '<span class="col"><b style="font-weight:600">Core team is next</b><span class="muted" style="font-size:12.5px">For GRM-142, waiting 12 minutes.</span></span>' + status("queued", "Waiting") + "</div></div>" +
    '<dl class="facts"><dt>It lets go</dt><dd>When its run ends or waits for a person, a timer, CI or another team, and no background command of the run is alive.</dd><dt>Then</dt><dd>Its work is saved, the tree is cleaned, and Core team starts on its own branch with the work it had saved. Build output is kept, and Core team is told what was left.</dd><dt>Readers</dt><dd>Management reads a copy of its own and does not wait.</dd></dl></div>' +
    '<div class="dlg-f"><a class="btn btn-ghost" href="' + href("project/GRM/workspace") + '"' + act("close-dialog", "force") + '>Workspace settings</a><span class="grow"></span><button class="btn btn-outline"' + act("dialog", "move") + ' data-arg2="core">Move Core team to another worker</button><button class="btn btn-primary"' + act("close-dialog", "force") + ">Close</button></div></div>";
};
Dialogs.disk = function () {
  var rows = [["Build output kept for the next team", "24.8 GB", "Remove", "The next build on atlas starts cold."], ["Saved work of 2 parked issues", "1.1 GB", "", "Needed to bring GRM-141 and GRM-145 back."], ["The shared checkout", "38.5 GB", "", "In use by Core team 2."], ["Other projects on atlas", "47.4 GB", "", "Launch and two archived projects."]];
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="dk-h"><div class="dlg-h"><h2 id="dk-h">What holds the space on atlas</h2></div><div class="dlg-b"><p class="muted">Gremlet may use 120 GB on atlas and uses 119.2 GB. GRM-142 needs about 6 GB for its workspace.</p><div class="block">' + rows.map(function (r) { return '<div class="setrow"><span class="col"><b style="font-weight:600">' + r[0] + '</b><span class="muted" style="font-size:12.5px">' + r[3] + '</span></span><span class="row"><span class="num muted">' + r[1] + "</span>" + (r[2] ? '<button class="btn btn-outline btn-sm"' + act("disk-free") + ">" + r[2] + "</button>" : "") + "</span></div>"; }).join("") + '</div><p class="faint" style="font-size:12px">A running workspace is never removed to make room.</p></div><div class="dlg-f"><a class="btn btn-ghost" href="' + href("project/GRM/workspace") + '"' + act("close-dialog", "force") + '>Raise the disk budget</a><span class="grow"></span><button class="btn btn-primary"' + act("close-dialog", "force") + ">Close</button></div></div>";
};
Actions["disk-free"] = function () { state.run = "live"; state.dialog = null; state.stick = true; toast("24.8 GB freed on atlas. Run 4 started."); };
