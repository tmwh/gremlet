// Personal access tokens, consent for a connected app and the device sign-in page (MCP-3, CMD-4, IAM-7).
// All of it is built on the platform (api_token.*, device_request.*, oauth_request.*, oauth_authorization.*). A token or a
// connected app acts as its member and never does more than that member may.

function tkq(k) { return state.tkS && state.tkS[k] !== undefined ? state.tkS[k] : state.q[k] || ""; }
Actions.tk = function (a) { state.tkS = state.tkS || {}; a.split("&").forEach(function (kv) { var p = kv.split("="); state.tkS[p[0]] = p[1] || ""; }); };
Actions["tk-close"] = function () { state.dialog = null; state.tkS = null; };
Actions["tk-made"] = function () { state.tkS = { tok: "" }; state.dialog = { name: "token-made" }; };
Actions["tk-revoked"] = function (a) { state.dialog = null; toast(a + " revoked. It is refused at its next request."); };
// A revoked sign-in leaves the list: the platform lists only the ones that still work. One that had ended before says so.
Actions["tk-app-revoked"] = function (n) {
  var a = tkApps()[+n] || tkApps()[0], ended = tkq("tok") === "ended";
  state.tkGone = state.tkGone || {}; state.tkGone[(state.q.apps || "") + ":" + n] = true; state.dialog = null; state.tkS = null;
  toast(ended ? "That sign-in had already ended." : (a[1] === "builtin" ? "The Gremlet CLI sign-in is" : "“" + a[0] + "” is") + " revoked. It is refused from its next request.");
};
Actions["tk-revoked-all"] = function (a) { state.dialog = null; toast("Tokens and connected apps of " + a + " revoked. Each is refused at its next request."); };

// The scopes as the platform names and describes them, from its one table: the name, its sentence, whether only owners and
// admins hold it, and whether it is elevated, which is a scope that changes what teams may do or where they run.
var TK_SCOPES = [
  ["read", "Every read, within what you may see.", false, false],
  ["issues", "Issues, comments, attachments, deliverables, rules, memory, Drives, holds, stopping runs, notifications, and your own tokens.", false, false],
  ["workers", "Changes where teams run: end a run without its worker, start and cancel a move of a team’s or an issue’s work to another worker (any team’s as an owner or admin, otherwise a team you are responsible for), remove your own workers, and as an owner or admin set pools and fetch a project’s repositories onto a worker.", false, true],
  ["projects.manage", "Create, change, and archive projects, their repositories, and their intake.", true, false],
  ["teams.manage", "Changes what teams may do: create, move, and change teams and agents, their grants, tools, repository access, and responsible member, and make teams from templates.", false, true],
  ["accounts.manage", "Read workers’ harness logins and the organization’s harness keys, never their values.", false, false],
  ["budgets.manage", "Set budgets and model prices.", true, false],
  ["usage.read", "Read budgets, model prices, and what runs used.", false, false],
  ["staffing", "Changes what teams may do: draft and submit hires, which make teams, and dismiss hired teams.", false, true],
];
function tkMember() { return state.q.as === "member"; }
function tkRole() { var r = person(viewer()).role.toLowerCase(); return (r === "member" ? "a " : "an ") + r; }
function tkHolds(s, member) { return !(member === undefined ? tkMember() : member) || !s[2]; }
// Checkboxes for a set of scopes. A scope the role lacks is listed, cannot be ticked, and says why. An elevated one says so.
// o.none: nothing ticked. o.on: the ticked ones by name. o.member: the role, where it is not the viewer's. o.elev: the words
// after "Elevated:". o.act: the action a tick calls.
function tkScopes(ids, idp, o) {
  o = o || {};
  return '<div class="tk-scopes">' + TK_SCOPES.filter(function (s) { return !ids || ids.indexOf(s[0]) >= 0; }).map(function (s) {
    var ok = tkHolds(s, o.member), on = ok && (o.on ? o.on.indexOf(s[0]) >= 0 : !o.none);
    return '<label class="check' + (ok ? "" : " off") + '"><input type="checkbox" id="' + idp + "-" + s[0].replace(".", "-") + '"' + (on ? " checked" : "") + (ok ? "" : " disabled") + (ok && o.act ? act(o.act, s[0]) : "") + '><span class="col"><code class="mono">' + s[0] + '</code><small class="muted">' + (ok ? s[1] : "Your role does not allow this.") + "</small>" + (ok && s[3] && o.elev ? '<small class="tk-elev">Elevated: ' + o.elev + "</small>" : "") + "</span></label>";
  }).join("") + "</div>";
}

// ---- consent for a connected app: /oauth/consent?request=…, or ?error=… when the app cannot be trusted ----
// The platform's answer has the client (what it calls itself, how the platform knows it, the host it is published at or
// returns to), the address the person is sent back to, the organization the call is made in with the role there, and every
// scope marked as asked for, allowed by that role, and elevated. Anyone can register a client under any name with any https
// return address, so the host the person is sent to leads the card and the name is only ever quoted.
function ocApp() {
  var kind = state.q.kind || "published";
  if (kind === "local") return { kind: kind, name: "Quill", back: "127.0.0.1:33418" };
  if (kind === "unverified") return state.q.name === "own" ? { kind: kind, name: "Gremlet Desktop", back: "gremlet-desktop.example.net" } : { kind: kind, name: "Quill", back: "app.quill.example.net" };
  return { kind: kind, name: "Quill", host: "quill.example.com", back: state.q.back === "other" ? "signin.quill-apps.example.net" : "quill.example.com" };
}
function ocOrgs() { return [[DATA.org.name, person(viewer()).role.toLowerCase()], ["Side Yard", "member"]]; }
function ocAt() { return state.q.orgs === "2" ? +tkq("ocorg") || 0 : 0; }
function ocAsked() { return state.q.st === "none" ? ["projects.manage", "budgets.manage"] : state.q.req === "wide" ? ["read", "issues", "teams.manage", "budgets.manage"] : ["read", "issues", "usage.read"]; }
// Ticked from the start: read and issues, when the app asked for them and the role holds them. Every other scope waits for the
// person, as on the device page: a client that names no scope asks for every one, so ticks by role would hand over a role.
function ocTicks() {
  var t = tkq("octicks"), asked = ocAsked(), st = state.q.st, member = ocOrgs()[ocAt()][1] === "member";
  if (t) return t === "-" ? [] : t.split(",");
  if (st === "empty") return [];
  return TK_SCOPES.filter(function (s) { return asked.indexOf(s[0]) >= 0 && tkHolds(s, member) && (s[0] === "read" || s[0] === "issues" || (s[3] && st === "elev")); }).map(function (s) { return s[0]; });
}
Actions["oc-tick"] = function (name) { var t = ocTicks(), i = t.indexOf(name); if (i < 0) t.push(name); else t.splice(i, 1); state.tkS = state.tkS || {}; state.tkS.octicks = t.join(",") || "-"; };
Actions["oc-org"] = function (n) { state.tkS = { ocorg: n }; };
function ConsentPage() {
  var st = state.q.st || "", err = state.q.error, app = ocApp(), back = '<span class="mono">' + esc(app.back) + "</span>";
  // The two pages for an app that cannot be trusted. Neither sends the person anywhere, links to the app, or shows what the
  // address says about the error; the host is shown only when it is a host name, as text.
  if (err === "redirect_mismatch") return AuthPage("This app asked to send you somewhere it did not register", "Nothing was allowed, and you are not sent there.",
    '<p>An app may send people back only to an address it registered. If you did not start this yourself, someone may be using the app’s name: close this page.</p><p class="muted">It asked to send you to <b class="mono">signin.quill-apps.example.net</b>.</p>');
  if (err) return AuthPage("Gremlet does not know this app", "Nothing was allowed, and you are not sent back to it.",
    "<p>The app is not registered here, or Gremlet could not read what it publishes about itself. Start again from the app. If this page comes back, the app’s maker has to fix it.</p>");
  if (st === "loading") return AuthPage("Gremlet", "", authWait("Checking the request"));
  if (st === "gone") return AuthPage("This request is no longer valid", "Go back to the app and start again.");
  if (st === "allowed" || st === "denied") return AuthPage("Sending you to " + back + "…", st === "allowed" ? "You allowed it." : "You denied it. Nothing was allowed.", authWait("One moment"));
  var orgs = ocOrgs(), at = ocAt(), many = state.q.orgs === "2", org = esc(orgs[at][0]), role = orgs[at][1], member = role === "member";
  var asked = ocAsked(), ticks = ocTicks();
  var nothing = !TK_SCOPES.filter(function (s) { return asked.indexOf(s[0]) >= 0 && tkHolds(s, member); }).length, off = nothing || !ticks.length;
  var elev = TK_SCOPES.filter(function (s) { return s[3] && ticks.indexOf(s[0]) >= 0; }).map(function (s) { return s[0]; });
  var calls = "It calls itself “" + esc(app.name) + "”.";
  var to = '<div class="tk-back"><span class="muted">After you answer, you are sent to</span><b class="tk-host mono">' + esc(app.back) + "</b>" + (app.kind === "local" ? '<small class="muted">A program on this computer.</small>' : "") + "</div>";
  var who = app.kind === "published" ? '<div class="tk-who">' + icon("external", "sm") + '<span class="col"><span>' + calls + '</span><small class="muted">Published at ' + app.host + ".</small>" + (app.back !== app.host ? "<small><b>It sends you to another host than the one it is published at.</b></small>" : "") + "</span></div>" :
    '<div class="callout warn">' + icon("alert") + "<span><b>Not verified.</b> " + calls + " The app chose that name itself, and nothing proves who made it, whatever it is called. Allow it only if you started this yourself, just now" + (app.kind === "local" ? "." : ", and " + back + " is where you expect to go.") + "</span></div>";
  var where = !many ? '<p>In <b>' + org + "</b>, where you are " + (member ? "a " : "an ") + role + ".</p>" :
    '<fieldset class="tk-orgs"><legend>Organization</legend>' + orgs.map(function (o, n) {
      return '<label class="check"><input type="radio" name="oc-org" id="oc-org-' + n + '"' + (n === at ? " checked" : "") + act("oc-org", n) + "><span>" + esc(o[0]) + ' <span class="muted">· ' + o[1] + "</span></span></label>";
    }).join("") + '<small class="muted">The app will work in the one you choose and in no other. What it may do is listed for that one.</small></fieldset>';
  var keep = { kind: app.kind };
  ["name", "back", "orgs"].forEach(function (k) { if (state.q[k]) keep[k] = state.q[k]; });
  return AuthPage("Connect an app to Gremlet?", "It asks to use Gremlet’s tools as you.",
    to + who + where +
    '<fieldset><legend>What it may do</legend><small class="muted tk-ask">What the app asked for. Only what is ticked is granted.</small>' + tkScopes(asked, "oc", { member: member, on: ticks, act: "oc-tick", elev: "only for an app you would trust with this." }) +
    (nothing ? authErr("Your role in " + org + " allows nothing of what the app asks for.") : !ticks.length ? '<small class="bad">Tick at least one.</small>' : "") + "</fieldset>" +
    (elev.length ? '<div class="callout warn">' + icon("alert") + "<span><b>The app will hold these elevated scopes, which change what teams may do or where they run: " + elev.join(", ") + ".</b> It can use them as you.</span></div>" : "") +
    '<div class="callout">' + icon("shield") + "<span><b>The app will act as you in " + org + ", within the scopes you choose.</b> It reaches Gremlet’s tools for MCP clients and nothing else. It cannot sign in as you, make tokens or change your password. It keeps this until you revoke it in Settings → Tokens, and asks you to sign in again after 90 days.</span></div>" +
    (st === "fail" ? authErr("Could not allow it. Try again.") : "") +
    '<div class="row tk-go"><a class="btn btn-outline" href="' + href("oauth/consent", Object.assign({ st: "denied" }, keep)) + '">Deny</a><a class="btn btn-primary' + (off ? " disabled" : "") + '"' + (off ? ' aria-disabled="true"' : ' href="' + href("oauth/consent", Object.assign({ st: "allowed" }, keep)) + '"') + ">Allow</a></div>" +
    '<p class="faint tk-either">Either answer sends you to ' + back + ". To go nowhere, close this page.</p>");
}
Screens.oauth = { title: "Connect an app", bare: true, render: function () { return ConsentPage(); } };

// ---- signing the CLI in with a code: /device, or /device?code=K7Q4-MXAB from the link the CLI prints ----
// The platform reads a code for one organization at a time, the one the call is made in. Its answer has who asks, when and from
// which address, when the code stops working, that organization with the person's role in it, and every scope marked as asked
// for, allowed by that role, and elevated. The organizations to choose from are the session's, and choosing another reads the
// code again there. Approving names the organization on the page and the ticked scopes, and nothing else is granted.
function dvOrgs() { return [[DATA.org.name, person(viewer()).role.toLowerCase()], ["Side Yard", "member"]]; }
function dvAt() { return state.q.orgs === "2" ? +tkq("org") || 0 : 0; }
function dvAsked() { return state.q.req === "two" ? ["read", "issues"] : state.q.req === "admin" ? ["projects.manage", "budgets.manage"] : TK_SCOPES.map(function (s) { return s[0]; }); }
// Ticked from the start: read and issues, when the CLI asked for them. Every other scope waits for the person, even when the
// role holds it, because a sign-in can come from someone else's terminal.
function dvTicks() {
  var t = tkq("ticks"), asked = dvAsked(), member = dvOrgs()[dvAt()][1] === "member", st = state.q.st;
  if (t) return t === "-" ? [] : t.split(",");
  if (st === "empty") return [];
  return TK_SCOPES.filter(function (s) { return asked.indexOf(s[0]) >= 0 && tkHolds(s, member) && (s[0] === "read" || s[0] === "issues" || (st === "elev" && s[3] && s[0] !== "staffing")); }).map(function (s) { return s[0]; });
}
Actions["dv-tick"] = function (name) { var t = dvTicks(), i = t.indexOf(name); if (i < 0) t.push(name); else t.splice(i, 1); state.tkS = state.tkS || {}; state.tkS.ticks = t.join(",") || "-"; };
Actions["dv-org"] = function (n) { state.tkS = { org: n }; };
function DevicePage() {
  var st = state.q.st || "", code = state.q.code, orgs = dvOrgs(), at = dvAt(), many = state.q.orgs === "2", org = esc(orgs[at][0]);
  var end = { approved: ["Signed in", "The Gremlet CLI now acts as you in " + org + ". Go back to your terminal. You can close this page."], denied: ["Denied", "Nothing was signed in. You can close this page."], gone: ["This code no longer works", "It ran out or was already answered. A code lasts 10 minutes and works once. To sign in, run the command again in your terminal and use the new code."] }[st];
  if (end) return AuthPage(end[0], end[1]);
  if (!code || st === "wrong" || st === "many") return AuthPage("Sign in the Gremlet CLI", "Type the code your terminal shows.",
    authField("dv-code", "Code from your terminal", "text", st ? "K7Q4-MXAC" : null, st === "wrong" ? { bad: "No sign-in is waiting with this code. Check it in your terminal. A code lasts 10 minutes and works once. If yours ran out, run the command again for a new one." } : null, ' placeholder="ABCD-EFGH" autocomplete="off" autocapitalize="characters" spellcheck="false"' + (st === "wrong" ? ' aria-invalid="true"' : "")) +
    (st === "many" ? authErr("Too many wrong codes. Wait 10 minutes and try again.") : "") +
    '<a class="btn btn-primary auth-go' + (st === "many" ? " disabled" : "") + '"' + (st === "many" ? ' aria-disabled="true"' : ' href="' + href("device", { code: "K7Q4-MXAB" }) + '"') + ">Continue</a>");
  var role = orgs[at][1], member = role === "member", asked = dvAsked(), ticks = dvTicks(), reading = st === "reading";
  var held = TK_SCOPES.filter(function (s) { return asked.indexOf(s[0]) >= 0 && tkHolds(s, member); }).length;
  var elev = TK_SCOPES.filter(function (s) { return s[3] && ticks.indexOf(s[0]) >= 0; }).map(function (s) { return s[0]; });
  var off = reading || !held || !ticks.length, keep = many ? { orgs: "2", org: String(at) } : {};
  var where = !many ? '<p>In <b>' + org + "</b>, where you are " + (member ? "a " : "an ") + role + ".</p>" :
    '<fieldset class="tk-orgs"><legend>Organization</legend>' + orgs.map(function (o, n) {
      return '<label class="check"><input type="radio" name="dv-org" id="dv-org-' + n + '"' + (n === at ? " checked" : "") + act("dv-org", n) + "><span>" + esc(o[0]) + ' <span class="muted">· ' + o[1] + "</span></span></label>";
    }).join("") + '<small class="muted">The CLI will work in the one you choose and in no other. What it may do is listed for that one.</small>' +
    (st === "readfail" ? authErr("Could not check the code in " + esc(orgs[1][0]) + ", so this is still for " + org + ". Choose it again to try once more.") : "") + "</fieldset>";
  return AuthPage("Is this your terminal?", "The Gremlet CLI asks to sign in as you.",
    '<div class="callout warn">' + icon("alert") + '<span><b>Started 2 minutes ago, at 14:04, from <span class="mono">203.0.113.24</span>.</b> Approve only a sign-in you started yourself, just now, on a machine in front of you. Anyone can start one and send you a link with its code, and approving that signs them in as you.</span></div>' +
    '<dl class="facts tk-facts"><dt>Code</dt><dd><b class="mono">' + esc(code) + '</b><br><span class="muted">Your terminal must show this code. It works until 14:14.</span></dd><dt>App</dt><dd>Gremlet CLI <span class="muted">· part of Gremlet</span></dd></dl>' +
    where +
    (reading ? authWait("Checking the code in " + org + "…") :
      '<fieldset><legend>What it may do</legend><small class="muted tk-ask">What the CLI asked for. Only what is ticked is granted.</small>' + tkScopes(asked, "dv", { member: member, on: ticks, act: "dv-tick", elev: "only for a terminal you would trust with this." }) +
      (!held ? authErr("Your role in " + org + " allows nothing of what the Gremlet CLI asks for.") : !ticks.length ? '<small class="bad">Tick at least one.</small>' : "") + "</fieldset>" +
      (elev.length ? '<div class="callout warn">' + icon("alert") + "<span><b>It will hold these elevated scopes, which change what teams may do or where they run: " + elev.join(", ") + ".</b> Anything that holds the sign-in can use them as you.</span></div>" : "")) +
    (held ? '<p class="muted">The CLI will act as you in <b>' + org + "</b>, within what is ticked and never beyond your role there, until you revoke it in Settings → Tokens. It signs in again after 90 days.</p>" : "") +
    (st === "fail" ? authErr("Could not approve it. Try again.") : "") +
    '<div class="row tk-go"><a class="btn btn-outline" href="' + href("device", { st: "denied" }) + '">Deny</a><a class="btn btn-primary' + (off ? " disabled" : "") + '"' + (off ? ' aria-disabled="true"' : ' href="' + href("device", Object.assign({ st: "approved" }, keep)) + '"') + ">Approve</a></div>");
}
Screens.device = { title: "Sign in the Gremlet CLI", bare: true, render: function () { return DevicePage(); } };

// ---- Settings → Tokens ----
var TK_VALUE = "gremlet_pat_ExampleOnly0000000000000000000000000000k3Qd";
function tkTokens() {
  return [["build server", "k3Qd", "CLI and REST", tkMember() ? "read, issues" : "read, issues, usage.read", "Created 12 Nov · expires in 12 days · last used today 14:02"],
    ["notebook on the tablet", "9fTx", "MCP clients", "read", "Created 30 Nov · expires in 29 days · never used"],
    ["old laptop", "Zp41", "MCP clients · CLI and REST", "read, issues", "Created 2 Sep · expired 3 days ago", "Expired"],
    ["CI on the old runner", "Ty7w", "CLI and REST", "read", "Created 20 Oct · revoked 2 days ago by you", "Revoked"]];
}
// The sign-ins as oauth_authorization.list answers them, for the organization the person is in, newest first. A row here is:
// the client's name, its kind (builtin, metadata_document, registered), its host, where its tokens may be used, the scopes,
// when it was approved, when it was last used ("" for never) and when it ends. Sign-ins that ended or were revoked are not in
// the answer, and nothing in it tells two sign-ins of one client apart but those three times.
var TK_API = "CLI, REST and the change stream", TK_MCP = "MCP clients";
function tkApps() {
  var cli = ["Gremlet CLI", "builtin", "", TK_API, "read, issues", "1 Dec, 09:12", "2 minutes ago", "1 Mar 2027"];
  if (state.q.apps === "hard") return [
    ["Gremlet CLI", "builtin", "", TK_API, "read, issues", "2 Dec, 08:30", "", "2 Mar 2027"],
    cli,
    ["Gremlet CLI", "registered", "gremlet-cli.example.net", TK_MCP, "read, issues", "30 Nov, 22:14", "30 Nov, 22:15", "28 Feb 2027"],
    ["Notes and outlines for every project of the studio, with a weekly digest and a planning board for all", "registered", "an-unusually-long-subdomain.notes-and-outlines.example.org", TK_MCP, "read, issues, usage.read", "24 Nov, 11:20", "yesterday 18:02", "22 Feb 2027"],
    ["https://old-tool.example.com/oauth/client.json", "registered", "old-tool.example.com", TK_MCP, "read", "9 Sep, 14:00", "10 Sep, 09:31", "8 Dec 2026"]];
  return [cli,
    ["Quill", "metadata_document", "quill.example.com", TK_MCP, "read, issues, usage.read", "28 Nov, 10:02", "today 13:40", "26 Feb 2027"],
    ["Tidepool", "registered", "tidepool-notes.example.net", TK_MCP, "read", "19 Nov, 17:45", "20 Nov, 08:03", "17 Feb 2027"]];
}
// Only the platform's own client is named without quotation marks. Any other name is what the client calls itself.
function tkAppName(a) { return a[1] === "builtin" ? esc(a[0]) : "“" + esc(a[0]) + "”"; }
function tkAppRow(a, n) {
  return '<div class="sxrow"><span class="col"><span class="row" style="gap:8px;flex-wrap:wrap"><b class="sx-name">' + tkAppName(a) + "</b>" + (a[1] === "builtin" ? '<span class="muted" style="font-size:12.5px">part of Gremlet</span>' : '<span class="mono muted tk-rowhost">' + esc(a[2]) + "</span>") + (a[1] === "registered" ? '<span class="chip line">' + icon("alert", "sm") + "Not verified</span>" : "") + '</span><span class="muted" style="font-size:12.5px">' + a[3] + " · " + a[4] + '</span><span class="faint" style="font-size:12px">Ends ' + a[7] + " · Signed in " + a[5] + " · " + (a[6] ? "Last used " + a[6] : "Not used yet") + "</span></span>" +
    '<button class="btn btn-outline btn-sm tk-btn" aria-label="Revoke ' + tkAppName(a) + ", signed in " + a[5] + '"' + act("dialog", "app-revoke") + ' data-arg2="' + n + '">Revoke</button></div>';
}
function TokensSettings() {
  var st = state.q.tok || "";
  var ap = state.q.apps || "", gone = state.tkGone || {};
  function wait(what) { return '<p class="sx-note muted" role="status">Loading your ' + what + "…</p>"; }
  function bad(what) { return '<div class="sx-note row" role="alert" style="gap:10px;flex-wrap:wrap"><span>' + (what === "sign-ins" ? "Could not load this list." : "Could not load your " + what + ".") + '</span><button class="btn btn-outline btn-sm"' + act("toast", "Loaded") + ">Try again</button></div>"; }
  var toks = st === "loading" ? wait("tokens") : st === "error" ? bad("tokens") : st === "none" ? '<p class="sx-note muted">No tokens. Make one for a machine without a browser, or for an MCP client that cannot sign in through one.</p>' : tkTokens().map(function (t) {
    return '<div class="sxrow' + (t[5] ? " tk-dead" : "") + '"><span class="col"><span class="row" style="gap:8px;flex-wrap:wrap"><b class="sx-name">' + esc(t[0]) + '</b><code class="mono muted">…' + t[1] + '</code></span><span class="muted" style="font-size:12.5px">' + t[2] + " · " + t[3] + '</span><span class="faint" style="font-size:12px">' + t[4] + "</span></span>" +
      (t[5] ? '<span class="muted" style="font-size:12.5px">' + t[5] + "</span>" : '<button class="btn btn-outline btn-sm tk-btn"' + act("dialog", "token-revoke") + ' data-arg2="' + esc(t[0]) + '">Revoke</button>') + "</div>";
  }).join("");
  var rows = tkApps().map(function (a, n) { return gone[ap + ":" + n] ? "" : tkAppRow(a, n); }).join("");
  var apps = ap === "loading" ? wait("sign-ins") : ap === "error" ? bad("sign-ins") : ap === "none" || !rows ? '<p class="sx-note muted">Nothing is connected. An MCP client or the CLI appears here after you approve it.</p>' :
    rows + (ap === "more" ? '<div class="sx-note tk-more"><button class="btn btn-outline btn-sm tk-btn"' + act("toast", "The next 50 are added under these") + ">Show more</button></div>" : "");
  return '<h2 class="h2">Tokens</h2><p class="lead">Ways to use Gremlet as you from outside this app. None of them can do more than you can.</p>' +
    '<div class="block"><div class="block-h"><h3>Personal access tokens</h3><span class="grow"></span><button class="btn btn-outline btn-sm"' + act("dialog", "token-new") + ">" + icon("plus", "sm") + "New token</button></div>" + toks + "</div>" +
    '<div class="block"><div class="block-h"><h3>Connected apps and CLI sign-ins</h3></div><p class="sx-note muted tk-lead">What you allowed to act as you in ' + esc(DATA.org.name) + ". Revoke one and it is refused at its next request." + (state.q.orgs === "2" ? " What you approved for Side Yard is listed when you are in Side Yard." : "") + "</p>" + apps + "</div>";
}

Dialogs["token-new"] = function () {
  var bad = tkq("tok");
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="tn-h"><div class="dlg-h"><h2 id="tn-h">New token</h2></div><div class="dlg-b col" style="gap:12px">' +
    '<p class="muted" style="font-size:12.5px">A token is for a machine without a browser, or for an MCP client that cannot sign in through one. It acts as you.</p>' +
    '<div class="auth-f"><label for="tn-name">Name</label><input id="tn-name" class="input" maxlength="100"' + (bad && bad !== "name" ? ' value="build server"' : ' placeholder="build server"') + (bad === "name" ? ' aria-invalid="true"' : "") + ">" + (bad === "name" ? '<small class="bad">Give it a name.</small>' : "<small>So you know later what uses it.</small>") + "</div>" +
    '<fieldset class="tk-set"><legend>Where it is used</legend><label class="check"><input type="checkbox" id="tn-mcp"><span class="col"><b>MCP clients</b><small class="muted">The Gremlet tools at /mcp.</small></span></label><label class="check"><input type="checkbox" id="tn-api"' + (bad && bad !== "where" && bad !== "name" ? " checked" : "") + '><span class="col"><b>The CLI and REST</b><small class="muted">The gremlet command and the API.</small></span></label>' + (bad === "where" ? '<small class="bad">Choose where it is used.</small>' : "") + "</fieldset>" +
    '<fieldset class="tk-set"><legend>What it may do</legend>' + tkScopes(TK_SCOPES.filter(function (s) { return tkHolds(s); }).map(function (s) { return s[0]; }), "tn", { none: true, elev: "only for a token you would trust with this." }) + (bad === "scope" ? '<small class="bad">Tick at least one thing it may do.</small>' : "") + "</fieldset>" +
    '<div class="auth-f"><label for="tn-exp">Expires in</label><select id="tn-exp" class="select"><option>7 days</option><option selected>30 days</option><option>90 days</option><option>365 days</option></select><small>A token always expires. Make a new one then.</small></div>' +
    (bad === "fail" ? '<p class="auth-err" role="alert">' + icon("alert", "sm") + "<span>Could not create the token. Try again.</span></p>" : "") +
    '</div><div class="dlg-f"><button class="btn btn-ghost"' + act("tk-close") + '>Cancel</button><span class="grow"></span><button class="btn btn-primary"' + act("tk-made") + ">Create token</button></div></div>";
};
Dialogs["token-made"] = function () {
  var st = tkq("tok");
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="tm-h"><div class="dlg-h"><h2 id="tm-h">Copy the token now</h2></div><div class="dlg-b col" style="gap:12px">' +
    '<div class="callout warn">' + icon("alert") + "<span><b>This is the only time the token is shown.</b> Gremlet keeps its last four characters and nothing else.</span></div>" +
    '<code class="mono tk-val" id="tm-val">' + TK_VALUE + "</code>" +
    (st === "copied" ? '<p class="muted" role="status">Copied.</p>' : st === "copy-fail" ? '<p class="auth-err" role="alert">' + icon("alert", "sm") + "<span>Could not copy the token. Select it and copy it by hand.</span></p>" : "") +
    '</div><div class="dlg-f"><button class="btn btn-outline"' + act("tk", "tok=copied") + ">" + icon("copy", "sm") + 'Copy</button><span class="grow"></span><button class="btn btn-primary"' + act("tk-close") + ">Done</button></div></div>";
};
function tkConfirm(id, title, say, button, name, done, failed) {
  return '<div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="' + id + '"><div class="dlg-h"><h2 id="' + id + '">' + title + '</h2></div><div class="dlg-b col" style="gap:10px"><p>' + say + "</p>" +
    (tkq("tok") === "fail" ? '<p class="auth-err" role="alert">' + icon("alert", "sm") + "<span>" + (failed || "Could not do it. Try again.") + "</span></p>" : "") +
    '</div><div class="dlg-f"><button class="btn btn-ghost"' + act("tk-close") + '>Cancel</button><span class="grow"></span><button class="btn btn-solid"' + act(done || "tk-revoked", name) + ">" + button + "</button></div></div>";
}
Dialogs["token-revoke"] = function (arg) { var n = esc(arg || "build server"); return tkConfirm("tr-h", "Revoke “" + n + "”?", "Whatever uses this token is refused at its next request. It cannot be undone; make a new token instead.", "Revoke token", n, null, "The token could not be revoked. Try again."); };
// One sign-in, named by its number in the list (or by the client's name). The platform's client is the CLI, and its sign-ins
// differ only by when they were made, so the question says when. For an app it repeats the host and the mark of its row.
Dialogs["app-revoke"] = function (arg) {
  var list = tkApps(), n = /^[0-9]+$/.test(arg || "") ? +arg : Math.max(0, list.map(function (a) { return a[0]; }).indexOf(arg || "Quill"));
  var a = list[n] || list[0], cli = a[1] === "builtin";
  return tkConfirm("ar-h", cli ? "Revoke this Gremlet CLI sign-in?" : "Revoke " + tkAppName(a) + "?",
    (cli ? "" : '<span class="mono tk-rowhost">' + esc(a[2]) + "</span>" + (a[1] === "registered" ? " · Not verified" : "") + "<br>") + "Signed in " + a[5] + (a[6] ? ", last used " + a[6] : ", not used yet") + ".</p><p>" +
    (cli ? 'The terminal that holds it is refused from its next request. To use it again, run <code class="mono">gremlet login</code> there.' : "The app is refused from its next request and has to ask you again.") + " Your tokens and your other sign-ins stay.",
    "Revoke", n, "tk-app-revoked", "The sign-in could not be revoked. Try again.");
};
// Owners and admins revoke one person's tokens, connected apps and CLI sign-ins in this organization. Browser sessions stay.
Dialogs["end-access"] = function (arg) {
  var p = person(DATA.people[arg] ? arg : "wen"), n = esc(p.name), org = esc(DATA.org.name);
  return tkConfirm("ea-h", "Revoke the tokens and connected apps of " + n + "?", "Every personal access token, connected app and CLI sign-in of " + n + " in " + org + " is refused at its next request. It does not sign " + n + " out of a browser, and the role and the work stay.", "Revoke", n, "tk-revoked-all");
};
function EndAccessBtn(id) { return person(id).role === "Owner" && person(viewer()).role !== "Owner" ? "" : '<button class="btn btn-ghost btn-sm tk-end"' + act("dialog", "end-access") + ' data-arg2="' + id + '">Revoke tokens and connected apps</button>'; }
function TokensLink() { return '<a class="btn btn-outline btn-sm" href="' + href("settings/tokens") + '">Tokens</a>'; }
