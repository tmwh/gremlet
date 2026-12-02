// ---- settings and money as the web client builds them: secrets in four scopes, GitHub, model prices, a new budget ----
var SECRETS = {
  member: [["NPM_TOKEN", "12 Nov", "today 09:12"], ["FIGMA_TOKEN", "3 Oct", null]],
  organization: [["SENTRY_AUTH_TOKEN", "20 Nov", "yesterday"], ["DATABASE_URL", "2 Nov", "today 13:58"]],
  project: [["STAGING_API_KEY", "28 Nov", "today 14:02"], ["CRATES_IO_TOKEN", "14 Nov", "Thursday"], ["DATABASE_URL", "30 Nov", "today 14:02", "Used instead of the organization's DATABASE_URL in this project"]],
  issue: [["PAIRING_TEST_CODE", "today 13:40", "today 14:02"]],
};
var SECRET_TEXT = {
  member: ["My secrets", "Given as environment variables only to runs you are responsible for. An issue secret with the same name takes precedence."],
  organization: ["Organization secrets", "Given to runs in this organization as environment variables unless a narrower scope overrides them."],
  project: ["Project secrets", "Given to this project's runs as environment variables unless a member or issue secret overrides them."],
  issue: ["Issue secrets", "Given only to this issue's runs as environment variables. They override secrets with the same name from broader scopes."],
};
function secretList(scope) {
  if (state.q.sec === "empty") return [];
  return SECRETS[scope].filter(function (s) { return !(state.secretGone || {})[scope + "|" + s[0]]; });
}
function secretMay(scope) { return scope === "member" || scope === "issue" || state.q.as !== "member"; }
function SecretsBlock(scope, compact) {
  var tx = SECRET_TEXT[scope], may = secretMay(scope), list = secretList(scope), st = state.q.sec;
  var body;
  if (st === "loading") body = '<p class="sx-note muted" role="status">Loading secret names…</p>';
  else if (st === "error") body = '<div class="sx-note row" role="alert" style="gap:10px;flex-wrap:wrap"><span>Could not load secret names.</span><button class="btn btn-outline btn-sm"' + act("toast", "Loaded") + ">Try again</button></div>";
  else if (!list.length) body = '<p class="sx-note muted">No secrets in this scope.</p>';
  else body = list.map(function (s) {
    return '<div class="sxrow"><span class="col"><code class="mono sx-name">' + s[0] + '</code><span class="muted" style="font-size:12.5px">Updated ' + s[1] + " · " + (s[2] ? "Last used " + s[2] : "Never used") + "</span>" + (s[3] ? '<span class="faint" style="font-size:12px">' + s[3] + "</span>" : "") + "</span>" +
      (may ? '<span class="row" style="gap:6px"><button class="btn btn-outline btn-sm" aria-label="Replace ' + s[0] + '"' + act("open-dlg", "secret-replace|" + scope + "/" + s[0]) + '>Replace</button><button class="btn btn-ghost btn-sm" aria-label="Delete ' + s[0] + '"' + act("open-dlg", "secret-delete|" + scope + "/" + s[0]) + ">Delete</button></span>" : "") + "</div>";
  }).join("");
  return '<div class="block' + (compact ? " sx-compact" : "") + '"><div class="block-h"><h3 class="grow">' + tx[0] + "</h3>" + (may ? '<button class="btn btn-outline btn-sm"' + act("open-dlg", "secret-add|" + scope) + ">" + icon("plus", "sm") + "Add secret</button>" : "") + "</div>" +
    '<p class="sx-lead muted">' + tx[1] + (may ? "" : " Only owners and admins can change these secrets.") + "</p>" + body + "</div>";
}
function secretForm(title, scope, name, button, doAct) {
  var bad = state.q.sx, fixed = !!name;
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="sx-h"><div class="dlg-h"><h2 id="sx-h">' + title + '</h2></div><div class="dlg-b col" style="gap:10px">' +
    '<p class="muted" style="font-size:12.5px">' + SECRET_TEXT[scope][1] + "</p>" +
    '<div class="auth-f"><label for="sx-n">Environment variable name</label><input id="sx-n" class="input mono" autocomplete="off" spellcheck="false"' + (fixed ? ' value="' + esc(name) + '" readonly' : bad === "name" ? ' value="GREMLET_TOKEN" aria-invalid="true"' : bad ? ' value="STRIPE_TEST_KEY"' : ' placeholder="STRIPE_TEST_KEY"') + ">" + (bad === "name" && !fixed ? '<small class="bad">Use an environment variable name other than PATH, HOME, or a name starting with GREMLET_.</small>' : "") + "</div>" +
    '<div class="auth-f"><label for="sx-v">Secret value</label><input id="sx-v" class="input mono" type="password" autocomplete="off"' + (bad === "value" ? ' aria-invalid="true"' : "") + ">" + (bad === "value" ? '<small class="bad">Enter a value between 1 byte and 64 KiB with no null characters.</small>' : "<small>The value is never shown again. Use a scoped, revocable credential.</small>") + "</div>" +
    (bad === "fail" ? '<p class="auth-err" role="alert">' + icon("alert", "sm") + "<span>Could not save the secret. Enter the value again to retry.</span></p>" : "") +
    '</div><div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><span class="grow"></span><button class="btn btn-primary"' + act(doAct, scope + "/" + (name || "")) + ">" + button + "</button></div></div>";
}
Dialogs["secret-add"] = function (arg) { return secretForm("Add secret", SECRETS[arg] ? arg : "member", null, "Save secret", "secret-saved"); };
Dialogs["secret-replace"] = function (arg) { var p = String(arg || "member/NPM_TOKEN").split("/"); return secretForm("Replace " + esc(p[1]), p[0], p[1], "Replace secret", "secret-saved"); };
Dialogs["secret-delete"] = function (arg) {
  var p = String(arg || "member/NPM_TOKEN").split("/");
  return '<div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="sd-h"><div class="dlg-h"><h2 id="sd-h">Delete ' + esc(p[1]) + '</h2></div><div class="dlg-b col" style="gap:10px"><p>New runs will no longer receive <code class="mono">' + esc(p[1]) + "</code> from this scope. A broader secret with the same name may apply instead.</p>" +
    (state.q.sx === "fail" ? '<p class="auth-err" role="alert">' + icon("alert", "sm") + "<span>Could not delete the secret.</span></p>" : "") +
    '</div><div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><span class="grow"></span><button class="btn btn-solid"' + act("secret-deleted", p[0] + "/" + p[1]) + ">Delete secret</button></div></div>";
};
Actions["secret-saved"] = function (a) { state.dialog = null; var n = a.split("/")[1]; toast(n ? n + " replaced. Runs get the new value from their next start." : "Secret saved. Runs get it from their next start."); };
Actions["secret-deleted"] = function (a) { var p = a.split("/"); state.secretGone = state.secretGone || {}; state.secretGone[p[0] + "|" + p[1]] = true; state.dialog = null; toast(p[1] + " deleted."); };
function SecretsSettings() {
  return '<h2 class="h2">Secrets</h2><p class="lead">Values are never shown again. A value a program prints can enter the transcript. Use scoped, revocable credentials.</p>' + SecretsBlock("member") + SecretsBlock("organization") +
    '<p class="faint" style="font-size:12px;max-width:640px">A project has its own in its Settings, and an issue in its Overview. The narrowest one with a name wins: issue, then yours, then the project, then the organization.</p>';
}

// ---- Settings → GitHub ----
function GitHubSettings() {
  var st = state.q.gh || "", may = state.q.as !== "member";
  var note = {
    created: ["done", "The GitHub App was created. Install it on the repositories your teams work on."],
    connected: ["done", "The installation is connected to this organization."],
    requested: ["clock", "The installation was requested. An owner of the GitHub organization approves it on GitHub."],
    error: ["bad", "GitHub setup did not finish. Start again; the instance's log says why."],
    other: ["bad", "Another organization of this instance already connected this installation."],
    account: ["bad", "Your GitHub account cannot see this installation of the App. Install it again from an account that can."],
    link: ["bad", "This link was used before, has expired, or was not issued by this instance. Start again from this page."],
    exists: ["bad", "This instance already has a GitHub App. Delete the one GitHub just created."],
    noinst: ["bad", "GitHub did not say which installation it made. Install the App again."],
    refused: ["bad", "GitHub refused a step of the setup. Start again; the instance's log says why."],
    nostart: ["bad", "The installation could not be started."],
  }[st];
  var top = note ? '<div class="callout' + (note[0] === "bad" ? " bad" : "") + '" role="' + (note[0] === "bad" ? "alert" : "status") + '">' + icon(note[0] === "bad" ? "alert" : note[0] === "clock" ? "clock" : "st-done") + "<span>" + note[1] + "</span></div>" : "";
  var lead = '<h2 class="h2">GitHub</h2><p class="lead">One GitHub App serves the whole instance. Teams clone and push through short-lived tokens the platform mints for each run; no token is stored.</p>';
  var remote = '<div class="block"><div class="setrow" style="grid-template-columns:20px minmax(0,1fr)">' + icon("terminal") + '<span class="col"><b style="font-weight:600">Another git remote</b><span class="muted" style="font-size:12.5px">Works with no setup: clone, branch, commit, push. The deliverable is the pushed branch.</span></span></div></div>';
  if (st === "unconfigured") return lead + '<div class="block"><p class="sx-note muted">This instance is not configured for GitHub.</p></div>' + remote;
  if (st === "address") return lead + '<div class="block"><p class="sx-note muted">The instance needs its public address (GREMLET_PUBLIC_URL) before GitHub can send the browser back to it.</p></div>' + remote;
  if (st === "none") return lead + '<div class="block"><div class="block-h"><h3>The App</h3></div><p class="sx-lead muted">This instance has no GitHub App yet. Create it, then install it.</p>' +
    (may ? '<div class="gh-form"><div class="auth-f"><label for="gh-org">GitHub organization that owns the App</label><input id="gh-org" class="input" placeholder="gremlet"><small>Leave empty for your own account</small></div><button class="btn btn-primary"' + act("go", "settings/github?gh=created") + ">" + icon("external", "sm") + "Create the GitHub App</button></div>" : "") +
    (may ? "" : '<p class="sx-note muted">An owner or admin who administers the instance creates its GitHub App.</p>') + "</div>" + remote;
  var fresh = st === "created" || st === "requested" || st === "error" || st === "link";
  var inst = fresh ? [] : [["gremlet", "selected repositories", "12 Nov", "Connected"], ["mira-kovac", "all repositories", "20 Nov", st === "suspended" ? "Suspended" : "Connected"]];
  return lead + top +
    '<div class="block"><div class="block-h"><h3>The App</h3></div><div class="setrow" style="grid-template-columns:20px minmax(0,1fr)">' + statusIcon("done") + '<span class="col"><b style="font-weight:600">App <span class="mono">gremlet-hq</span> on gremlet</b><span class="muted" style="font-size:12.5px">Pull requests, checks and reviews on the repositories it is installed on.</span></span></div></div>' +
    '<div class="block"><div class="block-h"><h3 class="grow">Installations</h3>' + (may ? '<button class="btn btn-outline btn-sm"' + act("go", "settings/github?gh=connected") + ">" + icon("external", "sm") + "Install on GitHub</button>" : "") + "</div>" +
    (inst.length ? inst.map(function (i) {
      var bad = i[3] === "Suspended";
      return '<div class="sxrow">' + '<span class="col"><b style="font-weight:600">' + i[0] + '</b><span class="muted" style="font-size:12.5px">' + i[1] + " · connected " + i[2] + (bad ? " · suspended on GitHub: teams cannot clone or push there until it is resumed" : "") + "</span></span>" + status(bad ? "paused" : "done", i[3]) + "</div>";
    }).join("") : '<p class="sx-note muted">This organization has not connected an installation yet.</p>') + "</div>" + remote;
}

// ---- Usage: by model, and what the models cost ----
var PRICES = [["Anthropic", "Opus 5.5", "4.00", "20.00", "0.20", "2026-11-01"], ["Anthropic", "Sonnet 5.5", "2.00", "10.00", "0.10", "2026-11-01"], ["OpenAI", "GPT-6.2 Sol", "2.00", "10.00", "0.10", "2026-11-14"], ["OpenAI", "GPT-6.1 Terra", "1.00", "5.00", null, "2026-11-14"]];
function pricesSet() { return state.q.price !== "none"; }
function UsageByModel() {
  var rows = [["Opus 5.5", "18.2 h", "2.1M", 31, "$41.80"], ["Sonnet 5.5", "9.6 h", "0.9M", 24, "$14.90"], ["GPT-6.2 Sol", "6.2 h", "0.7M", 14, "$11.50"]];
  if (state.q.used === "none") return '<section><div class="sec-h">By model</div><div class="block"><p class="sx-note muted">Nothing has been used in this period.</p></div></section>';
  return '<section><div class="sec-h">By model</div><div class="block"><table class="tbl cards"><thead><tr><th>Model</th><th class="r">Run time</th><th class="r">Tokens</th><th class="r">Runs</th><th class="r">Cost (est.)</th></tr></thead><tbody>' + rows.map(function (r) {
    return '<tr><td class="full"><b style="font-weight:600">' + r[0] + '</b></td><td class="r" data-l="Run time">' + r[1] + '</td><td class="r" data-l="Tokens">' + r[2] + '</td><td class="r" data-l="Runs">' + r[3] + '</td><td class="r" data-l="Cost (est.)">' + (pricesSet() ? r[4] : "–") + "</td></tr>";
  }).join("") + "</tbody></table></div></section>";
}
function UsageUnpriced() {
  if (state.q.unpriced !== "1" && pricesSet()) return "";
  return '<div class="callout">' + icon("alert") + "<span><b>" + (pricesSet() ? "4" : "69") + " usage reports have no price, so their cost is not counted.</b> Set the price of their model below.</span></div>";
}
function PricesBlock() {
  var may = state.q.as !== "member", none = !pricesSet();
  var form = !may ? '<p class="sx-note faint" style="font-size:12px">An owner or an admin sets prices.</p>' :
    '<div class="price-form"><div class="auth-f"><label for="pr-p">Provider</label><input id="pr-p" class="input" placeholder="Anthropic"></div><div class="auth-f"><label for="pr-m">Model</label><input id="pr-m" class="input" placeholder="Opus 5.5"></div>' +
    '<div class="auth-f"><label for="pr-i">Input, $ per million tokens</label><input id="pr-i" class="input" inputmode="decimal"></div><div class="auth-f"><label for="pr-o">Output, $ per million tokens</label><input id="pr-o" class="input" inputmode="decimal"></div>' +
    '<div class="auth-f"><label for="pr-c">Cached input (optional)</label><input id="pr-c" class="input" inputmode="decimal"></div><button class="btn btn-primary"' + act("toast", "Price set. It counts from now; earlier usage keeps the price it had.") + ">Set price</button></div>";
  return '<section id="prices"><div class="sec-h">Model prices</div><div class="block">' +
    (none ? '<p class="sx-note muted">No prices are set. Money budgets work only after prices are set: usage with no price counts nothing toward them, and no default prices ship with Gremlet.</p>' :
      '<table class="tbl cards"><thead><tr><th>Model</th><th class="r">Input</th><th class="r">Output</th><th class="r">Cached input</th><th class="r">From</th></tr></thead><tbody>' + PRICES.map(function (p) {
        return '<tr><td class="full"><span class="col"><b style="font-weight:600">' + p[1] + '</b><span class="muted" style="font-size:12.5px">' + p[0] + '</span></span></td><td class="r" data-l="Input">$' + p[2] + '</td><td class="r" data-l="Output">$' + p[3] + '</td><td class="r" data-l="Cached input">' + (p[4] ? "$" + p[4] : "–") + '</td><td class="r" data-l="From">' + p[5] + "</td></tr>";
      }).join("") + "</tbody></table>") + form + "</div>" +
    '<p class="faint" style="font-size:12px;margin-top:8px;max-width:640px">Dollars per million tokens. A price counts from the day it is set; setting a model again starts a new price and keeps the old one for earlier usage.</p></section>';
}
Dialogs["new-budget"] = function () {
  var sc = state.nbScope || state.q.nbs || "team", ms = state.nbMeasure || state.q.nbm || "run_seconds";
  var sel = function (id, label, opts, cur, actName) { return '<div class="auth-f"><label for="' + id + '">' + label + '</label><select id="' + id + '" class="select"' + (actName ? ' data-change="' + actName + '"' : "") + ">" + opts.map(function (o) { return '<option value="' + o[0] + '"' + (o[0] === cur ? " selected" : "") + ">" + o[1] + "</option>"; }).join("") + "</select></div>"; };
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="nb-h"><div class="dlg-h"><h2 id="nb-h">New budget</h2></div><div class="dlg-b col" style="gap:10px">' +
    sel("nb-s", "Applies to", [["organization", "The organization"], ["project", "A project"], ["team", "A team"]], sc, "nb-scope") +
    (sc === "organization" ? "" : sel("nb-w", sc === "project" ? "Project" : "Team", [["", "Choose…"]].concat(sc === "project" ? Object.keys(DATA.projects).map(function (k) { return [k, DATA.projects[k].name]; }) : Object.keys(DATA.teams).map(function (k) { return [k, team(k).name]; })), "")) +
    sel("nb-m", "Measure", [["run_seconds", "Run time (hours)"], ["tokens", "Tokens"], ["runs", "Runs"], ["cost", "Cost (US dollars)"]], ms, "nb-measure") +
    sel("nb-p", "Period", [["day", "Day"], ["week", "Week"], ["month", "Month"], ["total", "Total"]], "week") +
    '<div class="auth-f"><label for="nb-l">Limit</label><input id="nb-l" class="input" inputmode="decimal"></div>' +
    (ms === "cost" && !pricesSet() ? '<div class="callout warn">' + icon("alert") + "<span>A money budget counts only usage that has a price. No prices are set yet, so it would count nothing until they are.</span></div>" : "") +
    '<p class="faint" style="font-size:12px">' + (sc === "team" ? "A team's budget covers the team and the teams below it. " : "") + "Budgets nest: a team's fits inside its project's, and a project's inside the organization's. Reaching any of them pauses that scope. People are told at 50% and 80%.</p>" +
    '</div><div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><span class="grow"></span><button class="btn btn-primary"' + act("nb-done") + ">New budget</button></div></div>";
};
Actions["nb-done"] = function () { state.dialog = null; state.nbScope = null; state.nbMeasure = null; toast("Budget set. It counts from the start of its period."); };
document.addEventListener("change", function (ev) {
  var el = ev.target, a = el.getAttribute && el.getAttribute("data-change");
  if (a === "nb-scope") { state.nbScope = el.value; render(); }
  if (a === "nb-measure") { state.nbMeasure = el.value; render(); }
});
function IssueSecrets() {
  var list = secretList("issue");
  return '<div class="sec"><div class="sec-h">Issue secrets<span class="count">' + list.length + '</span><span class="grow"></span><button class="btn btn-ghost btn-sm"' + act("open-dlg", "secret-add|issue") + ">" + icon("plus", "sm") + "Add</button></div>" +
    list.map(function (s) { return '<div class="lrow" style="grid-template-columns:minmax(0,1fr) auto"><span class="col"><code class="mono sx-name">' + s[0] + '</code><span class="t2 faint" style="font-size:12px">' + (s[2] ? "Last used " + s[2] : "Never used") + '</span></span><span class="row" style="gap:2px"><button class="btn btn-ghost btn-sm" aria-label="Replace ' + s[0] + '"' + act("open-dlg", "secret-replace|issue/" + s[0]) + '>Replace</button><button class="btn btn-ghost btn-sm" aria-label="Delete ' + s[0] + '"' + act("open-dlg", "secret-delete|issue/" + s[0]) + ">Delete</button></span></div>"; }).join("") +
    (list.length ? "" : '<p class="muted" style="font-size:12.5px">No secrets in this scope.</p>') +
    '<p class="faint" style="font-size:12px;margin-top:6px">Given only to this issue\'s runs as environment variables. They override secrets with the same name from broader scopes.</p></div>';
}
