// Projects: the overview, the project page (teams, issues, context, settings), adding a project.
// A project is the container: its teams live inside it and work only there.
function projIcon(p, size) { return icon(p.repo ? "branch" : "folder", size); }
Screens.projects = {
  title: "Projects",
  render: function () {
    var head = ScenarioBanner() + '<header class="vh"><h1>Projects</h1><span class="grow"></span><button class="btn btn-primary"' + act("dialog", "project") + ">" + icon("plus", "sm") + "Add a project</button></header>";
    if (state.scenario === "empty") {
      return head + '<div class="empty">' + gremlinAv("Gremlet", 56, { mood: "asleep" }) + "<h2>No projects yet</h2><p>A project is what the work is about: a repository or a folder of documents, with its setup, its secrets, and its rules. Teams are hired into a project and work only there.</p><button class=\"btn btn-primary\"" + act("dialog", "project") + ">Add a project</button></div>";
    }
    var secs = Object.keys(DATA.projects).map(function (k) {
      var p = DATA.projects[k], ids = projectTeams(k);
      return '<section><div class="proj-sec-h"><a class="row" style="gap:8px;min-width:0" href="' + href("project/" + k) + '">' + projIcon(p) + '<h2 class="h2">' + esc(p.name) + '</h2><span class="key">' + k + '</span></a><span class="muted trunc only-desk">' + (p.repo ? esc(p.repo) : "No repository") + '</span><span class="grow"></span><a class="btn btn-ghost btn-sm" href="' + href("project/" + k + "/issues") + '">' + p.open + ' open issues</a><button class="btn btn-outline btn-sm"' + act("dialog", "hire") + ' data-arg2="' + k + '">' + icon("plus", "sm") + "Hire a team</button></div>" +
        (ids.length ? '<div class="grid3">' + ids.map(TeamCard).join("") + "</div>" : '<div class="callout">' + icon("st-idle") + "<span><b>No teams yet.</b> Issues in this project wait until a team is hired into it.</span></div>") + "</section>";
    }).join("");
    return head + '<div class="page"><div class="page-in stack-v"><p class="lead">A project is what the work is about. Teams are hired into a project and work only there; a team is a lead and its subagents on one harness, working on one issue at a time.</p>' + secs + "</div></div>";
  },
};
Screens.teams = Screens.projects;

var PROJECT_TABS = [["teams", "Teams"], ["issues", "Issues"], ["context", "Context"], ["settings", "Settings"]];
Screens.project = {
  title: function (a) { return DATA.projects[a[0]] ? DATA.projects[a[0]].name : "Project"; },
  render: function (a) {
    var k = DATA.projects[a[0]] ? a[0] : "GRM", p = DATA.projects[k], tab = a[1] || "teams", ids = projectTeams(k);
    var allPaused = ids.length && ids.every(function (id) { return state.paused[id]; });
    var body = { teams: ProjectTeams, issues: ProjectIssues, context: ProjectContext, settings: ProjectSettings }[tab](k);
    return ScenarioBanner() + '<div class="hero"><span class="proj-tile">' + projIcon(p) + '</span><div class="col"><h1>' + esc(p.name) + ' <span class="key" style="font-size:12px;font-weight:500">' + k + '</span></h1><span class="row muted" style="flex-wrap:wrap;gap:6px"><span>' + (p.repo ? esc(p.repo) : "No repository") + '</span><span class="sep"></span><span>' + ids.length + (ids.length === 1 ? " team" : " teams") + '</span><span class="sep"></span><span>' + p.open + ' open issues</span><span class="sep only-desk"></span><span class="only-desk">Pool: ' + p.pool + "</span></span></div>" +
      '<div class="acts">' + (allPaused ? '<button class="btn btn-outline"' + act("resume-project", k) + ">" + icon("play", "sm") + "Resume project</button>" : '<button class="btn btn-outline"' + act("pause-project", k) + ">" + icon("pause", "sm") + "Pause project</button>") + '<button class="btn btn-primary"' + act("dialog", "hire") + ' data-arg2="' + k + '">' + icon("plus", "sm") + "Hire a team</button></div></div>" +
      '<div class="subtabs tabs" role="tablist">' + PROJECT_TABS.map(function (x) { return '<a class="tab" role="tab" aria-selected="' + (tab === x[0]) + '" href="' + href("project/" + k + "/" + x[0]) + '">' + x[1] + "</a>"; }).join("") + "</div>" + body;
  },
};
Actions["pause-project"] = function (k) {
  var ids = projectTeams(k).filter(function (id) { return !state.paused[id]; });
  ids.forEach(function (id) { state.paused[id] = true; });
  if (k === "GRM") state.run = "stopped";
  toast("Every team in " + DATA.projects[k].name + " is paused. Sessions are saved.", function () { ids.forEach(function (id) { delete state.paused[id]; }); if (k === "GRM") state.run = "live"; });
};
Actions["resume-project"] = function (k) { projectTeams(k).forEach(function (id) { delete state.paused[id]; }); if (k === "GRM") state.run = "live"; toast(DATA.projects[k].name + " resumed"); };

function ProjectTeams(k) {
  var p = DATA.projects[k], ids = projectTeams(k);
  return '<div class="page"><div class="page-in"><p class="lead" style="margin-bottom:16px">' + (p.repo ? "Teams hired into " + esc(p.name) + ". Each works in its own checkout of " + esc(p.repo) + " and takes only this project\'s issues." : "Teams hired into " + esc(p.name) + ". They work in the project\'s Drive and take only this project\'s issues.") + '</p><div class="grid3">' + ids.map(TeamCard).join("") +
    '<button class="block hire-card"' + act("dialog", "hire") + ' data-arg2="' + k + '"><span class="person" style="--s:44px">' + icon("plus") + '</span><b style="font-weight:600">Hire a team</b><span class="muted" style="font-size:12.5px">From a template: ' + DATA.templates.map(function (x) { return x.name; }).join(", ") + ". More capacity is more teams.</span></button></div></div></div>";
}
function ProjectIssues(k) {
  var f = state.q.team, ids = projectTeams(k);
  var items = DATA.issues.filter(function (i) { return i.project === k && (!f || i.team === f); });
  var chip = function (label, on, q) { return '<a class="chip' + (on ? "" : " line") + '" href="' + href("project/" + k + "/issues", q) + '">' + label + "</a>"; };
  return '<div class="toolbar">' + chip("All", !f, {}) + ids.map(function (id) { return chip(teamAv(id, 14) + esc(team(id).name), f === id, { team: id }); }).join("") + '<span class="grow"></span><a class="btn btn-ghost btn-sm only-desk" href="' + href("issues", { project: k, view: "board" }) + '">' + icon("board", "sm") + 'Board</a><button class="btn btn-outline btn-sm"' + act("dialog", "new-issue") + ' data-arg2="' + k + '">' + icon("plus", "sm") + "New issue</button></div>" +
    (items.length ? IssueGroups(items) : '<div class="empty">' + gremlinAv("Gremlet", 56, { mood: "asleep" }) + "<h2>No issues here</h2><p>Nothing in " + esc(DATA.projects[k].name) + " matches this filter.</p></div>");
}
var PROJECT_RULES = {
  GRM: [["AGENTS.md", "The repository\'s own instruction file, read as one rule.", "engineering", "always"], [".gremlet/rules/rust-style.md", "Error handling, naming, and what clippy must pass.", "paths crates/**", "trigger"], [".gremlet/rules/review.md", "What a reviewer checks before approving a pull request.", "roles qa, eng-manager", "always"], [".gremlet/rules/release-notes.md", "How to write a changelog entry.", "everyone", "index"]],
  LCH: [["voice", "How launch writing sounds: plain, specific, no hype.", "everyone", "always"], ["sources", "Every claim links to where it comes from.", "role editor", "always"]],
};
function ProjectContext(k) {
  var p = DATA.projects[k], rules = PROJECT_RULES[k] || [], ids = projectTeams(k);
  return '<div class="page"><div class="page-in stack-v" style="max-width:720px">' +
    '<div class="block"><div class="block-h"><h3 class="grow">Rules this project owns<span class="count" style="margin-left:8px">' + rules.length + "</span></h3>" + (p.repo ? '<button class="btn btn-outline btn-sm"' + act("toast", "A pull request against master opens with the new rule file") + ">Propose a rule</button>" : '<button class="btn btn-outline btn-sm"' + act("dialog", "rule") + ">New rule</button>") + "</div>" + rules.map(function (r) {
      return '<div class="setrow"><span class="col"><b class="mono" style="font-weight:500;font-size:12.5px">' + r[0] + '</b><span class="muted" style="font-size:12.5px">' + r[1] + '</span></span><span class="row" style="gap:6px"><span class="chip line">' + r[2] + '</span><span class="chip line">' + r[3] + "</span></span></div>";
    }).join("") + '<div class="setrow"><span class="d">' + (p.repo ? "These live in the repository and change by pull request. Gremlet reads them from master, never from the branch a team is working on." : "This project has no repository, so its rules are kept in Gremlet and edited here. Every change is a version you can roll back.") + "</span></div></div>" +
    '<div class="block"><div class="block-h"><h3>What each team is told</h3></div>' + ids.map(function (id) {
      var t = team(id), n = k === "GRM" ? (id === "mgmt" ? 1 : 3) : 2;
      return '<div class="setrow" style="grid-template-columns:28px minmax(0,1fr) auto">' + teamAv(id, 28) + '<span class="col"><b style="font-weight:600">' + esc(t.name) + '</b><span class="muted" style="font-size:12.5px">' + n + " of this project\'s rules reach it, after Gremlet HQ\'s and before its own</span></span>" + '<a class="btn btn-ghost btn-sm" href="' + href("team/" + id + "/context") + '">Effective context</a></div>';
    }).join("") + '<div class="setrow"><span class="d">Rules apply from the broadest owner to the narrowest: Gremlet HQ, then ' + esc(p.name) + ", then the team, then the responsible member.</span></div></div></div></div>";
}
function ProjectSettings(k) {
  var p = DATA.projects[k], ids = projectTeams(k);
  return '<div class="page"><div class="page-in stack-v" style="max-width:720px">' +
    '<div class="block"><div class="block-h"><h3>Name and keys</h3></div><div class="setrow"><label for="ps-name">Name</label><input id="ps-name" class="input" style="width:220px" value="' + esc(p.name) + '"></div><div class="setrow"><label for="ps-key">Issue key prefix</label><input id="ps-key" class="input mono" style="width:90px" value="' + k + '"><span class="d">Issues here are ' + k + "-1, " + k + "-2 and so on. If you change the prefix, keys already written in commits and comments keep working.</span></div></div>" +
    '<div class="block"><div class="block-h"><h3 class="grow">Where the work lives</h3><button class="btn btn-outline btn-sm"' + act("toast", "Choose a repository the GitHub App can see") + ">" + (p.repo ? "Add a repository" : "Connect a repository") + "</button></div>" + (p.repo ? '<div class="setrow"><span class="row">' + icon("branch") + '<b style="font-weight:600">' + esc(p.repo) + '</b><span class="chip line">Primary</span></span><span class="muted">GitHub App · master</span><span class="d">Cloned into every workspace of this project\'s teams.</span></div><div class="setrow"><span>Setup</span><span class="muted mono" style="font-size:12px">just setup · 48 s</span><span class="d">Runs when a workspace is created. A snapshot from today 09:12 makes a new workspace ready in about 6 seconds.</span></div><div class="setrow"><span>Started with each workspace</span><span class="muted mono" style="font-size:12px">postgres · platform :8080</span></div>' : '<div class="setrow"><span class="row">' + icon("folder") + '<b style="font-weight:600">Project Drive</b></span><span class="muted">14 files</span><span class="d">This project has no repository. Its files are versioned in the project\'s Drive and mounted into every workspace.</span></div>') + "</div>" +
    '<div class="block"><div class="block-h"><h3>Its teams</h3></div><div class="setrow"><span>Default pool</span><span class="muted">' + p.pool + '</span><span class="d">Where a team runs unless it is given another worker when hired.</span></div><div class="setrow"><span>Budget</span><span class="muted num">' + p.budget + ' of run time this week</span><span class="d">Shared by its ' + ids.length + (ids.length === 1 ? " team" : " teams") + ". A team\'s own budget fits inside it.</span></div><div class=\"setrow\"><span>Approvals</span><span class=\"chip\">As in Gremlet HQ</span><span class=\"d\">A project can only be stricter than the organization, and a team only stricter than its project.</span></div></div>" +
    '<div class="block"><div class="block-h"><h3>Who can see it</h3></div><div class="setrow"><span>Visibility</span><span class="muted">Everyone in Gremlet HQ</span><span class="d">A team is never visible more widely than its project.</span></div><div class="setrow"><span>Secrets</span><span class="muted">' + (p.repo ? "3 values" : "None") + '</span><span class="d">Given to this project\'s runs as environment variables. Names are shown, values never.</span></div></div>' +
    '<div class="block"><div class="block-h"><h3>Archive</h3></div><div class="setrow"><span>Archive ' + esc(p.name) + '</span><button class="btn btn-outline btn-sm" style="color:var(--destructive)"' + act("toast", "Archiving asks for the project\'s name first") + '>Archive</button><span class="d">Its ' + ids.length + (ids.length === 1 ? " team is" : " teams are") + " paused and its issues become read-only. Keys keep working. It can be restored.</span></div></div></div></div>";
}

// ---- add a project: where the work lives, then the first teams ----
Dialogs.project = function () {
  var s = state.projStep || 1, src = state.projSrc || "github", picks = state.projTpls || { mgmt: true, dev: true };
  var n = DATA.templates.filter(function (x) { return picks[x.id]; }).length;
  var b;
  if (s === 1) {
    b = '<div class="col" style="gap:8px">' + [["github", "branch", "A GitHub repository", "Teams work in checkouts and open pull requests."], ["remote", "terminal", "Another git remote", "Any host. Teams push branches; reviews happen where you do them."], ["none", "folder", "No repository", "Documents and files, kept in the project\'s Drive."]].map(function (x) {
      return '<button class="pick" style="grid-template-columns:20px minmax(0,1fr)" aria-pressed="' + (src === x[0]) + '"' + act("proj-src", x[0]) + ">" + icon(x[1]) + '<span><b style="font-weight:600">' + x[2] + "</b><small>" + x[3] + "</small></span></button>";
    }).join("") + "</div>" +
      '<div class="form">' + (src === "github" ? '<label for="pj-repo">Repository</label><select id="pj-repo" class="select"><option>gremlet/website</option><option>gremlet/docs</option></select>' : src === "remote" ? '<label for="pj-repo">Remote</label><input id="pj-repo" class="input mono" value="git@git.example.org:gremlet/website.git">' : "") +
      '<label for="pj-name">Name</label><input id="pj-name" class="input" value="Website">' +
      '<label for="pj-key">Issue key prefix</label><div><input id="pj-key" class="input mono" style="width:90px" value="WEB"><p class="help">Issues will be WEB-1, WEB-2 and so on.</p></div></div>';
  } else {
    b = '<p class="muted" style="font-size:12.5px">A project does nothing until a team is hired into it. Choose the teams to start with; you set up each one next, and can hire more at any time.</p><div class="col" style="gap:8px">' + DATA.templates.map(function (x) {
      return '<button class="pick" role="checkbox" aria-checked="' + !!picks[x.id] + '" aria-pressed="' + !!picks[x.id] + '"' + act("proj-tpl", x.id) + ">" + gremlinAv(x.lead, 36) + '<span><b style="font-weight:600">' + x.name + " team</b><small>" + x.roles + ". " + x.desc + "</small></span><span>" + (picks[x.id] ? icon("check") : "") + "</span></button>";
    }).join("") + "</div>";
  }
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="pj-h"><div class="dlg-h"><h2 id="pj-h">Add a project</h2><span class="grow"></span><span class="steps"><span class="' + (s === 1 ? "on" : "") + '">Project</span>' + icon("right", "sm") + '<span class="' + (s === 2 ? "on" : "") + '">First teams</span></span></div><div class="dlg-b">' + b + '</div><div class="dlg-f">' + (s > 1 ? '<button class="btn btn-ghost"' + act("proj-step", 1) + ">Back</button>" : '<button class="btn btn-ghost"' + act("close-dialog", "force") + ">Cancel</button>") + '<span class="grow"></span>' + (s === 1 ? '<button class="btn btn-primary"' + act("proj-step", 2) + ">Continue</button>" : '<button class="btn btn-primary"' + act("proj-done") + ">" + (n ? "Create Website and hire " + n + (n === 1 ? " team" : " teams") : "Create Website without a team") + "</button>") + "</div></div>";
};
Actions["proj-src"] = function (v) { state.projSrc = v; };
Actions["proj-step"] = function (n) { state.projStep = Number(n); };
Actions["proj-tpl"] = function (id) { var p = state.projTpls || { mgmt: true, dev: true }; p[id] = !p[id]; state.projTpls = p; };
Actions["proj-done"] = function () {
  var src = state.projSrc || "github", picks = state.projTpls || { mgmt: true, dev: true };
  DATA.projects.WEB = { key: "WEB", name: "Website", purpose: "The public site.", repo: src === "none" ? null : "gremlet/website", pool: "servers", open: 0, budget: "0 of 20 h" };
  var first = DATA.templates.filter(function (x) { return picks[x.id]; })[0];
  state.projStep = 1;
  if (first) { state.hireProject = "WEB"; state.hireTpl = first.id; state.hireStep = 2; state.dialog = { name: "hire" }; toast("Website created. Set up its first team."); }
  else { state.dialog = null; toast("Website created. It has no team yet."); go("project/WEB"); return false; }
};
