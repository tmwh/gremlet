// Usage and budgets, settings, the first-run checklist, the phone's More screen, and the desktop tray.
Screens.usage = {
  title: "Usage and budgets",
  render: function () {
    var teamRow = function (id) {
      var t = team(id), b = t.budget, pct = Math.round((b.used / b.limit) * 100);
      var d = { mgmt: ["412k", 9, "$7.90"], core: ["1.9M", 31, "$38.20"], web: ["1.1M", 22, "$16.40"], core2: ["38k", 1, "$0.60"], launch: ["0.3M", 6, "$5.10"] }[id] || ["0", 0, "$0.00"];
      return '<tr><td class="full"><a class="row" href="' + href("team/" + id + "/settings") + '">' + teamAv(id, 22) + '<b style="font-weight:600">' + esc(t.name) + '</b></a></td><td class="r" data-l="Run time">' + b.used + " h</td><td class=\"r\" data-l=\"Tokens\">" + d[0] + '</td><td class="r" data-l="Runs">' + d[1] + '</td><td class="r" data-l="Cost (est.)">' + d[2] + '</td><td class="full" style="min-width:180px"><span class="col" style="gap:4px"><span class="meter' + (pct >= 100 ? " bad" : pct >= 80 ? " warn" : "") + '"><i style="width:' + Math.min(pct, 100) + '%"></i></span><span class="faint num" style="font-size:12px">' + pct + "% of " + b.limit + " h a week" + (pct >= 80 ? " · you were told at 80%" : "") + "</span></span></td></tr>";
    };
    var rows = Object.keys(DATA.projects).map(function (k) {
      var p = DATA.projects[k];
      return '<tr class="grp"><td class="full" colspan="6"><a class="row" href="' + href("project/" + k) + '">' + icon(p.repo ? "branch" : "folder", "sm") + '<b style="font-weight:600">' + esc(p.name) + '</b><span class="faint num" style="font-weight:400">' + p.budget + " this week</span></a></td></tr>" + projectTree(k).map(function (x) { return teamRow(x[0]); }).join("");
    }).join("");
    var budgets = [
      ["Gremlet HQ", "Estimated cost", "month", "$68.20 of $400", 17, "ok"], ["Gremlet · project", "Run time", "week", "31.9 of 55 h", 58, "ok"], ["Core team · in Gremlet", "Run time", "week", "16.1 of 20 h", 80, "warn"], ["Web team · in Gremlet", "Runs", "day", "40 of 40", 100, "bad"], ["Launch · project", "Run time", "week", "2.1 of 6 h", 35, "ok"],
    ];
    var raised = state.raised;
    return ScenarioBanner() + '<header class="vh"><h1>Usage and budgets</h1><span class="grow"></span><span class="seg"><button aria-pressed="true">This week</button><button aria-pressed="false">This month</button></span></header>' +
      '<div class="page"><div class="page-in stack-v">' +
      '<div class="grid4 keep2"><div class="tile"><span class="cap">Run time</span><span class="big">34.0 h</span></div><div class="tile"><span class="cap">Tokens</span><span class="big">3.7M</span></div><div class="tile"><span class="cap">Runs</span><span class="big">69</span></div><div class="tile"><span class="cap">Cost <span class="badge" title="Subscriptions have no per-token price. This is what the same tokens would cost on the API.">Estimate</span></span><span class="big">$68.20</span></div></div>' +
      UsageUnknown() +
      '<section><div class="sec-h">By project and team</div><div class="block"><table class="tbl cards"><thead><tr><th>Team</th><th class="r">Run time</th><th class="r">Tokens</th><th class="r">Runs</th><th class="r">Cost (est.)</th><th>Budget</th></tr></thead><tbody>' + rows + "</tbody></table></div></section>" +
      '<section><div class="sec-h">Budgets<span class="grow"></span><button class="btn btn-outline btn-sm"' + act("toast", "A budget is a scope, a measure, a period, and a limit") + ">" + icon("plus", "sm") + 'New budget</button></div><div class="block">' + budgets.map(function (b) {
        var hit = b[5] === "bad" && !raised;
        return '<div class="setrow" style="grid-template-columns:minmax(0,1fr) minmax(120px,200px) auto"><span class="col"><b style="font-weight:600">' + b[0] + '</b><span class="muted" style="font-size:12px">' + b[1] + " per " + b[2] + '</span></span><span class="col" style="gap:4px"><span class="meter ' + (hit ? "bad" : b[5] === "bad" ? "" : b[5]) + '"><i style="width:' + (b[5] === "bad" && raised ? 67 : b[4]) + '%"></i></span><span class="faint num" style="font-size:12px">' + (b[5] === "bad" && raised ? "40 of 60" : b[3]) + "</span></span>" +
          (hit ? '<span class="row">' + status("paused", "Paused 2 issues") + '<button class="btn btn-outline btn-sm"' + act("dialog", "raise") + ">Raise</button></span>" : b[5] === "warn" ? status("needs", "80% reached") : status("done", "Within budget")) + "</div>";
      }).join("") + "</div></section>" +
      '<section><div class="sec-h">Your accounts<span class="grow"></span><a class="link" style="font-weight:500" href="' + href("settings/accounts") + '">Order and fallback</a></div><div class="block">' +
      '<div class="setrow" style="grid-template-columns:minmax(0,1fr) minmax(120px,200px) auto"><span class="col"><b style="font-weight:600">Claude Max</b><span class="muted" style="font-size:12px">Claude Code and oh-my-pi · subscription</span></span><span class="col" style="gap:4px"><span class="meter"><i style="width:62%"></i></span><span class="faint num" style="font-size:12px">62% of the 5-hour window · resets 16:40</span></span><span class="faint" style="font-size:12px">seen 14:05</span></div>' +
      '<div class="setrow" style="grid-template-columns:minmax(0,1fr) minmax(120px,200px) auto"><span class="col"><b style="font-weight:600">Anthropic API key</b><span class="muted" style="font-size:12px">Fallback when the subscription is limited · off</span></span><span class="faint" style="font-size:12px">Billed by the provider</span><a class="btn btn-ghost btn-sm" href="' + href("settings/accounts") + '">Change</a></div></div>' +
      '<p class="faint" style="font-size:12px;margin-top:8px">Limits are what the harness last reported. An account used outside Gremlet moves without Gremlet seeing it.</p></section></div></div>';
  },
};
Dialogs.raise = function () {
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="ra-h"><div class="dlg-h"><h2 id="ra-h">Raise the budget of Web team</h2></div><div class="dlg-b"><dl class="facts"><dt>Budget</dt><dd>Runs per day</dd><dt>Used</dt><dd class="num">40 of 40 today</dd><dt>Paused</dt><dd>GRM-138 and GRM-141, since 13:58</dd></dl><div class="form"><label for="ra-n">New limit</label><div class="row"><input id="ra-n" class="input" style="width:90px" value="60"><span class="muted">runs per day</span></div><span class="lab">Applies</span><div class="col"><label class="check"><input type="radio" name="ra" checked><span>From now on</span></label><label class="check"><input type="radio" name="ra"><span>Today only, then back to 40</span></label></div></div><p class="muted" style="font-size:12.5px">Raising the limit resumes the 2 paused issues. Web team cannot raise its own budget; this needs you or another admin.</p></div><div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><button class="btn btn-primary"' + act("do-raise") + ">Raise to 60 and resume</button></div></div>";
};
Actions["do-raise"] = function () { state.raised = true; state.dialog = null; if (state.run === "budget") state.run = "live"; toast("Limit raised. 2 issues resumed."); };
Dialogs.limit = function () {
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="li-h"><div class="dlg-h"><h2 id="li-h">Continue on an API key?</h2></div><div class="dlg-b"><p>Your Claude Max limit resets at 16:40. Until then Core team can continue on your Anthropic API key.</p><dl class="facts"><dt>Costs</dt><dd>Billed by Anthropic per token. Run 3 so far would be about $0.90.</dd><dt>Session</dt><dd>Continues where it stopped.</dd><dt>Afterwards</dt><dd>Back to Claude Max when the window resets.</dd></dl><label class="check"><input type="checkbox"><span>Always fall back to this key when Claude Max is limited</span></label></div><div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Wait until 16:40</button><button class="btn btn-primary"' + act("do-limit") + ">Continue on the API key</button></div></div>";
};
Actions["do-limit"] = function () { state.run = "live"; state.dialog = null; toast("Run 3 resumed on your Anthropic API key"); };

var SETNAV = [["You", [["appearance", "Appearance"], ["notifications", "Notifications"], ["accounts", "Accounts and limits"]]], ["Gremlet HQ", [["members", "Members"], ["templates", "Team templates"], ["hiring", "Hiring policy"], ["approvals", "Approvals"], ["guards", "Run guards"], ["rules", "Rules"], ["connections", "Git and connections"], ["security", "Security"]]]];
// One theme in the gallery. The preview carries data-theme, so it is drawn with that theme's own tokens in the current mode.
function ThemeCard(t) {
  var on = state.theme === t.id;
  return '<button class="thm" role="radio" aria-checked="' + on + '"' + act("set-theme", t.id) + '><span class="thm-pv" data-theme="' + t.id + '" aria-hidden="true">' +
    '<span class="thm-sb"><i></i><i class="on"></i><i></i><i></i></span><span class="thm-main"><span class="thm-t">' + Gremlin.svg(t.name, { size: 20 }) + '<span>Aa</span></span><span class="thm-l"></span><span class="thm-l s"></span>' +
    '<span class="thm-f"><span class="thm-dots"><i style="background:var(--status-working)"></i><i style="background:var(--status-needs-you)"></i><i style="background:var(--status-review)"></i><i style="background:var(--status-done)"></i><i style="background:var(--status-failed)"></i></span><span class="thm-btn">Send</span></span></span></span>' +
    '<span class="thm-n"><b>' + esc(t.name) + "</b>" + (t.tag ? '<span class="badge">' + esc(t.tag) + "</span>" : "") + '<span class="grow"></span>' + (on ? icon("check", "sm") : "") + '</span><span class="thm-d">' + esc(t.note) + "</span></button>";
}
function sw(on, label) { return '<button class="switch" role="switch" aria-checked="' + (on ? "true" : "false") + '" aria-label="' + esc(label) + '"' + act("switch") + "></button>"; }
Actions["hire-from"] = function (id) { state.hireTpl = id; state.hireStep = 1; state.hireParent = null; state.dialog = { name: "hire" }; };
Actions["tpl-sel"] = function (id) { state.tplSel = id; };
Actions["switch"] = function (a, el) { el.setAttribute("aria-checked", el.getAttribute("aria-checked") === "true" ? "false" : "true"); return false; };
Screens.settings = {
  title: "Settings",
  render: function (a) {
    var sec = a[0] || (window.innerWidth <= 760 ? null : "notifications");
    var body = "";
    if (sec === "notifications") {
      var ev = [["Needs you: approvals, questions, secrets", 1, 1], ["A deliverable is ready for your review", 1, 1], ["A run failed on an issue you are responsible for", 1, 1], ["A budget reached 80% or paused work", 1, 1], ["A limit made a team wait", 1, 0], ["An issue you are responsible for finished", 1, 0], ["Someone mentioned you", 1, 1]];
      body = '<h2 class="h2">Notifications</h2><p class="lead">You are interrupted only for decisions. Every notification says what you need to do.</p><div class="block"><table class="tbl matrix"><thead><tr><th>When</th><th>Inbox</th><th>Push</th><th>Email</th></tr></thead><tbody>' + ev.map(function (e) {
        return "<tr><td>" + e[0] + "</td><td>" + sw(e[1], e[0] + ", inbox") + "</td><td>" + sw(e[2], e[0] + ", push") + '</td><td><span class="faint" style="font-size:12px">Later</span></td></tr>';
      }).join("") + '</tbody></table></div><div class="block"><div class="setrow"><span><b style="font-weight:600">Push on this device</b></span><button class="btn btn-outline btn-sm"' + act("toast", "The browser asks for permission next") + '>Turn on</button><span class="d">On an iPhone, add Gremlet to the Home Screen first; then push works from your own instance with no other service.</span></div><div class="setrow"><span>Quiet hours</span><span class="row"><input class="input" style="width:76px" value="22:00" aria-label="From"><span class="muted">to</span><input class="input" style="width:76px" value="08:00" aria-label="To"></span><span class="d">Nothing is pushed in these hours. It still waits in the inbox.</span></div></div>';
    } else if (sec === "accounts") {
      body = '<h2 class="h2">Accounts and limits</h2><p class="lead">Your own subscriptions and keys. Runs you are responsible for use them, in this order. Nobody else\'s work ever does.</p>' +
        '<div class="block"><div class="block-h"><h3 class="grow">Anthropic</h3><span class="faint" style="font-size:12px">Claude Code, oh-my-pi</span></div>' +
        '<div class="setrow" style="grid-template-columns:20px minmax(0,1fr) auto"><span class="pos">1</span><span class="col"><b style="font-weight:600">Claude Max</b><span class="muted" style="font-size:12px">Subscription · signed in on mira-mbp and atlas · 62% of the 5-hour window</span></span><span class="badge warn" title="Used through oh-my-pi on Core team">At own risk on oh-my-pi</span></div>' +
        '<div class="setrow" style="grid-template-columns:20px minmax(0,1fr) auto"><span class="pos">2</span><span class="col"><b style="font-weight:600">Claude Max (second)</b><span class="muted" style="font-size:12px">Subscription · signed in on mira-mbp</span></span><span class="faint" style="font-size:12px">Not used: see below</span></div>' +
        '<div class="setrow"><span><b style="font-weight:600">Route between my Anthropic subscriptions</b></span>' + sw(false, "Route between Anthropic subscriptions") + '<span class="d">Off: only the first one is used. Using several subscriptions of one provider to get past a limit may break that provider\'s terms. Turning this on shows the notice again and is recorded.</span></div>' +
        '<div class="setrow"><span><b style="font-weight:600">Fall back to my Anthropic API key</b></span>' + sw(false, "Fall back to API key") + '<span class="d">Off: when the subscription is limited, work waits for the reset. On: it continues on the key, which costs money.</span></div></div>' +
        '<div class="block"><div class="block-h"><h3 class="grow">OpenAI</h3><span class="faint" style="font-size:12px">Codex CLI</span></div><div class="setrow"><span class="muted">No account yet. Core team 2 needs one on atlas.</span><button class="btn btn-outline btn-sm"' + act("dialog", "signin") + ">Sign in</button></div></div>";
    } else if (sec === "approvals") {
      var gates = [["Merge a pull request", "Asks first"], ["Publish or deploy", "Asks first"], ["Send a message outside Gremlet", "Asks first"], ["Delete something that cannot be restored", "Asks first"], ["Hire a team", "Asks first"], ["Spend above a budget", "Never"], ["Change a rule or a skill", "Asks first", true], ["Write team memory", "Allowed", true]];
      body = '<h2 class="h2">Approvals</h2><p class="lead">Inside its workspace a team works freely. These are the actions that leave it. A team or a project can be stricter.</p><div class="block">' + gates.map(function (g) {
        return '<div class="setrow"><span>' + g[0] + "</span>" + (g[2] ? '<span class="row">' + icon("lock", "sm") + '<span class="muted">' + g[1] + "</span></span>" : '<select class="select" style="width:130px" aria-label="' + g[0] + '"><option>' + g[1] + "</option><option>Allowed</option><option>Asks first</option><option>Never</option></select>") + (g[2] ? '<span class="d">Fixed: an agent never widens its own powers without a person.</span>' : "") + "</div>";
      }).join("") + "</div>";
    } else if (sec === "hiring") {
      body = HiringPolicySettings();
    } else if (sec === "guards") {
      body = RunGuardsSettings();
    } else if (sec === "security") {
      body = '<h2 class="h2">Security</h2><div class="block"><div class="setrow"><span><b style="font-weight:600">Subscription logins through unofficial clients</b></span><select class="select" style="width:130px" aria-label="Unofficial client logins"><option>Allowed</option><option>Forbidden</option></select><span class="d">oh-my-pi is not any provider\'s official client. Allowed: each member decides for their own account, after a warning. Forbidden: such accounts cannot be added, and existing ones are not used for new runs.</span></div><div class="setrow"><span><b style="font-weight:600">Pause all teams</b></span><button class="btn btn-danger btn-sm"' + act("dialog", "stop-all") + '>Pause all</button><span class="d">Stops every run in Gremlet HQ and holds every queue until an admin resumes.</span></div></div>' +
        '<div class="block"><div class="block-h"><h3>Use Gremlet from another client</h3></div><div class="setrow"><span>The Gremlet toolset (MCP)</span><div class="cmd" style="padding:4px 4px 4px 10px"><code>https://gremlet.example.org/mcp</code><button class="btn btn-ghost btn-sm"' + act("toast", "Address copied") + ">" + icon("copy", "sm") + '</button></div><span class="d">Sign in with your account. Everything you can do here is a tool there, with your permissions.</span></div></div>';
    } else if (sec === "templates") {
      var selT = template(state.tplSel || "org");
      var usedAs = selT.children ? ["Management and the 4 teams under it"] : templateUses(selT.name).map(function (id) { return team(id).name + " in " + DATA.projects[team(id).project].name; });
      body = '<h2 class="h2">Team templates</h2><p class="lead">A template is a team without a project, or a tree of them: a managing team with the kinds of team it has under it and how many of each. Hiring puts a template somewhere in the organization. What is hired is a copy.</p><div class="hire-cols tpl-cols"><div class="col" style="gap:6px">' + DATA.templates.map(function (x) {
        return '<button class="pick tight" aria-pressed="' + (selT.id === x.id) + '"' + act("tpl-sel", x.id) + ">" + gremlinAv(x.lead, 28) + '<span class="col"><b style="font-weight:600">' + x.name + (x.children ? "" : " team") + '</b><small class="trunc">' + x.roles + "</small></span>" + (x.children ? '<span class="chip line">Tree</span>' : '<span class="faint" style="font-size:12px">' + (x.builtin ? "Built in" : "Yours") + "</span>") + "</button>";
      }).join("") + '<button class="btn btn-ghost btn-sm" style="align-self:flex-start"' + act("dialog", "import") + ">" + icon("file", "sm") + "Import a template file</button></div>" +
        '<div class="block"><div class="block-h"><h3 class="grow">' + selT.name + (selT.children ? "" : " team") + '</h3><button class="btn btn-ghost btn-sm"' + act("toast", selT.name.toLowerCase().replace(/ /g, "-") + ".gremlet-team.json exported, secrets and memory left out") + '>Export</button><button class="btn btn-primary btn-sm"' + act("hire-from", selT.id) + '>Hire…</button></div><div class="block-b col" style="gap:10px"><p class="muted" style="font-size:12.5px">' + selT.desc + "</p>" + TemplateTree(selT.id) +
        (selT.children ? '<p class="muted" style="font-size:12.5px">Each line under the managing team is another template, taken by reference, with a range: how many teams stand from the start, and how many the managing team may reach by hiring on demand. The ranges can be changed on the managing team after hiring.</p><p class="faint" style="font-size:12px">Trees are composed here from existing templates. An editor for deeper trees comes later.</p>' : "") +
        '<p class="faint" style="font-size:12px">' + (usedAs.length ? "Hired as " + usedAs.join(", ") + "." : "Not hired yet.") + "</p></div></div></div>" +
        '<div class="callout">' + icon("book") + "<span><b>To make a template, save a team as one.</b> Open a team's settings and choose “Save as a template”. A later change to a template does not reach the teams already hired from it.</span></div>";
    } else if (sec === "members") {
      body = '<h2 class="h2">Members</h2><div class="block"><table class="tbl cards"><thead><tr><th>Person</th><th>Role</th><th>Responsible for</th><th></th></tr></thead><tbody>' + Object.keys(DATA.people).map(function (id) {
        var p = person(id);
        return '<tr><td class="full"><span class="row">' + personAv(id, 24) + '<b style="font-weight:600">' + esc(p.name) + '</b><span class="grow only-phone"></span><button class="btn btn-ghost btn-sm btn-icon only-phone" aria-label="More">' + icon("more") + "</button></span></td><td>" + p.role + '</td><td class="muted">' + (id === "wen" ? "No teams" : id === "mira" ? "Management, Core team, Core team 2, Launch team" : "Web team") + '</td><td class="r only-desk"><button class="btn btn-ghost btn-sm btn-icon" aria-label="More">' + icon("more") + "</button></td></tr>";
      }).join("") + '</tbody></table></div><button class="btn btn-outline" style="align-self:flex-start"' + act("toast", "Invitation link copied. It works once and lasts 7 days.") + ">" + icon("plus", "sm") + "Invite a person</button>";
    } else if (sec === "appearance") {
      body = '<h2 class="h2">Appearance</h2><p class="lead">How Gremlet looks to you. Nobody else sees your choice.</p>' +
        '<div class="block"><div class="setrow"><span>Mode</span><span class="seg" role="group" aria-label="Mode">' + [["system", "System"], ["light", "Light"], ["dark", "Dark"]].map(function (m) { return '<button aria-pressed="' + ((state.mode || "system") === m[0]) + '"' + act("set-mode", m[0]) + ">" + m[1] + "</button>"; }).join("") + '</span><span class="d">System follows your device. Every theme has a light and a dark mode.</span></div></div>' +
        '<div class="block"><div class="block-h"><h3>Theme</h3><span class="grow"></span><span class="faint" style="font-size:12px">' + THEMES.length + ' built in</span></div><div class="thm-grid" role="radiogroup" aria-label="Theme">' + THEMES.map(ThemeCard).join("") + "</div></div>" +
        '<p class="faint" style="font-size:12px;max-width:640px">A theme changes colour, type and the shape of corners. Layout, words and what a status means are the same in every theme. Your choice follows you to your other devices.</p>' +
        '<div class="block"><div class="setrow"><span>A different theme on this device</span>' + sw(false, "A different theme on this device") + '<span class="d">Off: every device of yours shows the theme and mode you choose. On: what you pick here stays on this device.</span></div><div class="setrow"><span>Gremlins blink and fidget while they work</span>' + sw(true, "Gremlin motion") + '<span class="d">Off when your system asks for reduced motion.</span></div></div>';
    } else if (sec === "rules") {
      body = '<h2 class="h2">Organization rules</h2><p class="lead">Rules every team can receive. Each says who it is for and how it is loaded.</p><div class="block">' + RULES.filter(function (r) { return r.owner === "Gremlet HQ"; }).map(function (r) {
        return '<button class="rule"' + act("dialog", "rule-view") + ' data-arg2="' + r.key + '"><span class="k">' + r.key + (r.lock ? " " + icon("lock", "sm") : "") + '</span><span class="faint" style="font-size:12px">' + r.src + '</span><span class="d">' + r.desc + '</span><span class="m"><span class="badge">' + r.mode + '</span><span class="chip line">to ' + r.to + "</span></span></button>";
      }).join("") + '</div><div class="block"><div class="block-h"><h3>Disciplines</h3></div><div class="block-b row" style="flex-wrap:wrap">' + ["engineering", "management", "qa", "writing", "research", "design", "operations"].map(function (d) { return '<span class="chip">' + d + "</span>"; }).join("") + '<button class="chip line">' + icon("plus", "sm") + "Add</button></div></div>";
    } else if (sec === "connections") {
      body = '<h2 class="h2">Git and connections</h2><div class="block"><div class="setrow" style="grid-template-columns:20px minmax(0,1fr) auto">' + statusIcon("done") + '<span class="col"><b style="font-weight:600">GitHub App “Gremlet HQ”</b><span class="muted" style="font-size:12px">Installed on gremlet/gremlet · pull requests, checks, reviews</span></span><button class="btn btn-ghost btn-sm"' + act("toast", "Connection works: token minted, repository read") + ">Test</button></div><div class=\"setrow\" style=\"grid-template-columns:20px minmax(0,1fr) auto\">" + statusIcon("todo") + '<span class="col"><b style="font-weight:600">Plain git remote</b><span class="muted" style="font-size:12px">Works with no setup: clone, branch, commit, push. The deliverable is the pushed branch.</span></span><span></span></div></div>';
    }
    var nav = SETNAV.map(function (g) {
      return '<div class="sb-h">' + g[0] + "</div>" + g[1].map(function (x) { return '<a class="nav" href="' + href("settings/" + x[0]) + '"' + (sec === x[0] ? ' aria-current="page"' : "") + ">" + x[1] + "</a>"; }).join("");
    }).join("");
    return ScenarioBanner() + '<header class="vh">' + (sec ? '<a class="btn btn-ghost btn-icon only-phone" href="' + href("settings") + '" aria-label="Back">' + icon("back") + "</a>" : "") + "<h1>Settings</h1></header>" +
      '<div class="settings" data-nav="' + (sec ? "closed" : "open") + '"><nav class="setnav" aria-label="Settings">' + nav + '</nav><div class="page"><div class="page-in stack-v" style="max-width:720px;gap:16px">' + body + "</div></div></div>";
  },
};

// ---- an empty instance: from nothing to the first working team ----
Screens.welcome = {
  title: "Welcome",
  render: function () {
    var done = state.wstep || 1;
    var steps = [
      ["Create your organization", "Gremlet HQ, with you as its owner.", null],
      ["Add a worker", "A machine your gremlins live in. This computer, a server, or both.", ["Add a worker", "pair"]],
      ["Sign in a harness", "Claude Code, Codex CLI, or oh-my-pi, with your own subscription or an API key.", ["Sign in", "signin"]],
      ["Add a project and pick its staffing", "What the work is about: a repository, or just a folder for documents. Then who works on it: one team, or a managing team with teams under it, from a template.", ["Add a project", "project"]],
      ["Give it its first issue", "One sentence is enough. A managing team gives it to a free team, or hires one.", ["Write it", "new-issue"]],
    ];
    return '<div class="page"><div class="welcome">' + '<div class="row" style="gap:16px">' + gremlinAv("Gremlet", 64, { mood: done >= 4 ? null : "asleep" }) + '<div class="col"><h1 style="font-size:22px">Nobody home yet</h1><p class="lead">Five steps from an empty instance to teams that work while you do something else. About ten minutes.</p></div></div>' +
      '<div class="block">' + steps.map(function (s, n) {
        var isDone = n < done, cur = n === done;
        return '<div class="todo' + (isDone ? " done" : cur ? "" : " locked") + '"><span class="n">' + (isDone ? icon("check", "sm") : n + 1) + "</span><h3>" + s[0] + "</h3>" + (cur && s[2] ? '<span class="row"><button class="btn btn-primary btn-sm"' + act("wstep", s[2][1] || "") + ">" + s[2][0] + "</button></span>" : "<span></span>") + "<p>" + s[1] + "</p></div>";
      }).join("") + "</div>" +
      (done >= 5 ? '<div class="callout">' + icon("st-done") + '<span><b>That is everything.</b> Your team is working. You will hear from it when it needs a decision. <a class="link" href="' + href("inbox") + '">Open the inbox</a></span></div>' : '<p class="faint" style="font-size:12px">You can also set all of this up by asking: connect any MCP client to this instance and say what you want.</p>') + "</div></div>";
  },
};
Actions.wstep = function () { state.wstep = (state.wstep || 1) + 1; toast("Step done"); };

Screens.more = {
  title: "More",
  render: function () {
    var row = function (path, ic, label, sub) { return '<a class="setrow" style="grid-template-columns:20px minmax(0,1fr) 16px" href="' + href(path) + '">' + icon(ic) + '<span class="col"><b style="font-weight:600">' + label + "</b>" + (sub ? '<span class="muted" style="font-size:13px">' + sub + "</span>" : "") + "</span>" + icon("right", "sm") + "</a>"; };
    return '<header class="vh"><h1>More</h1></header><div class="page"><div class="page-in stack-v" style="gap:16px"><div class="row" style="gap:12px">' + personAv("mira", 44) + '<div class="col"><b style="font-weight:600;font-size:16px">Mira Kovač</b><span class="muted">Owner · Gremlet HQ</span></div></div>' +
      '<div class="block">' + row("usage", "gauge", "Usage and budgets", "Core team is at 80% of its week") + row("settings/notifications", "bell", "Notifications", "Push is on for this phone") + row("settings/accounts", "key", "Accounts and limits", "Claude Max · 62% of the window") + row("settings", "gear", "Settings") + "</div>" +
      '<div class="block"><button class="setrow" style="grid-template-columns:20px minmax(0,1fr);width:100%;color:var(--destructive)"' + act("dialog", "stop-all") + ">" + icon("pause") + '<span class="col"><b style="font-weight:600">Pause all teams</b><span class="muted" style="font-size:13px">Stops every run in Gremlet HQ</span></span></button></div></div></div>';
  },
};

// ---- what the desktop app adds: the tray ----
Screens.desktop = {
  title: "Desktop app",
  bare: true,
  render: function () {
    var n = DATA.inbox.filter(function (x) { return !x.who && !x.fyi; }).slice(0, 3);
    var adds = [
      ["laptop", "This computer is a worker", "Signing in pairs it. Teams can run here with no terminal and no second install."],
      ["bell", "Native notifications with actions", "Approve, answer or open from the notification. Irreversible actions still ask once more in the app."],
      ["pause", "It keeps working when the window is closed", "Closing the window leaves Gremlet in the menu bar. Quitting says what will wait."],
      ["edit", "New issue from anywhere", "A global shortcut opens a small composer over whatever you are doing."],
      ["external", "Links open in the app", "gremlet:// links and pull request links you choose open the right issue."],
      ["terminal", "A real terminal for sign-in", "Harness sign-in runs in a native terminal pane on this computer, so its browser step opens here."],
    ];
    return '<div class="tray-stage"><div class="menubar"><span class="grow" style="display:flex;gap:14px;color:var(--foreground)"><b style="font-weight:600">Gremlet</b><span class="muted">File</span><span class="muted">Edit</span><span class="muted">View</span><span class="muted">Go</span><span class="muted">Window</span></span><span>' + icon("wifi", "sm") + '</span><span class="row" style="gap:4px;color:var(--foreground)">' + Gremlin.svg("Gremlet", { size: 18, hue: "lime" }) + '<b style="font-weight:600">4</b></span><span>Tue 14:06</span></div>' +
      '<div class="desk"><div class="desk-l"><a class="btn btn-ghost btn-sm" style="align-self:flex-start;margin-left:-8px" href="' + href("inbox") + '">' + icon("back", "sm") + 'Back to the app</a><h1 style="font-size:20px">What the desktop app adds</h1><p class="lead">The same interface as the web, in a native window, plus what only a program on your computer can do. Nothing here is required: every one of these has a web or CLI equivalent.</p>' +
      '<div class="block">' + adds.map(function (a) { return '<div class="setrow" style="grid-template-columns:20px minmax(0,1fr)">' + icon(a[0]) + '<span class="col"><b style="font-weight:600">' + a[1] + '</b><span class="muted" style="font-size:12.5px">' + a[2] + "</span></span></div>"; }).join("") + "</div>" +
      '<div class="note-os" role="group" aria-label="A native notification"><div class="row" style="gap:10px;align-items:flex-start">' + Gremlin.svg("Rivet", { size: 34, hue: DATA.hues.Rivet }) + '<span class="col grow"><b style="font-weight:600">Core team asks to merge gremlet#31</b><span class="muted" style="font-size:12.5px">GRM-142 · 6 checks passed · reviewed by Tomás. Merging into master cannot be undone.</span></span><span class="faint" style="font-size:11.5px">now</span></div><div class="row" style="justify-content:flex-end"><button class="btn btn-ghost btn-sm"' + act("go", "issue/GRM-142") + '>Open</button><button class="btn btn-outline btn-sm"' + act("go", "inbox") + ">Review and merge</button></div></div></div>" +
      '<div class="tray" role="menu" aria-label="Gremlet tray menu"><div class="mi" style="grid-template-columns:28px minmax(0,1fr) auto">' + Gremlin.svg("Gremlet", { size: 28, hue: "lime" }) + '<span><b>Gremlet HQ</b><small>gremlet.example.org · connected</small></span><span class="status st-done">' + icon("st-done") + "</span></div><hr>" +
      '<div class="gh">Needs you · 4</div>' + n.map(function (x) { return '<a class="mi" style="grid-template-columns:20px minmax(0,1fr)" href="' + href("inbox") + '">' + teamAv(x.team, 20) + '<span class="trunc"><b>' + esc(x.title) + "</b><small>" + esc(team(x.team).name) + " · " + x.issue + "</small></span></a>"; }).join("") +
      '<a class="mi" style="grid-template-columns:20px minmax(0,1fr)" href="' + href("inbox") + '"><span></span><span class="muted">1 more in the inbox</span></a>' +
      '<hr><div class="gh">This computer</div><div class="mi" style="grid-template-columns:16px minmax(0,1fr) auto">' + icon("laptop") + "<span><b>mira-mbp</b><small>Worker online · 2 of 3 workspaces · Core team on GRM-142</small></span>" + '<span class="status st-working">' + icon("st-working") + "</span></div>" +
      '<button class="mi"' + act("toast", "The worker takes no new runs. The current ones finish.") + ">" + icon("pause") + "<span><b>Pause this worker</b><small>No new runs here; current ones finish</small></span><span></span></button>" +
      '<div class="mi" style="grid-template-columns:16px minmax(0,1fr) auto">' + icon("clock") + "<span><b>Keep awake while teams work</b><small>Until the last run here ends</small></span>" + sw(true, "Keep awake while teams work") + "</div>" +
      '<hr><button class="mi"' + act("dialog", "new-issue") + ">" + icon("edit") + "<span><b>New issue</b></span>" + '<span class="row" style="gap:3px">' + kbd("⌥") + kbd("Space") + '</span></button><a class="mi" href="' + href("inbox") + '">' + icon("external") + "<span><b>Open Gremlet</b></span><span></span></a>" +
      '<button class="mi"' + act("dialog", "quit") + ">" + icon("x") + "<span><b>Quit</b><small>2 runs on this computer will wait</small></span><span></span></button></div></div></div>";
  },
};
Dialogs.quit = function () {
  return '<div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="q-h"><div class="dlg-h"><h2 id="q-h">Quit Gremlet?</h2></div><div class="dlg-b"><p>2 runs are working on this computer. If you quit, they wait and continue when Gremlet starts again. Nothing is lost.</p><p class="muted" style="font-size:12.5px">Closing the window does not stop them: Gremlet keeps working from the menu bar.</p></div><div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Keep running</button><button class="btn btn-solid"' + act("close-dialog", "force") + ">Quit and let them wait</button></div></div>";
};
