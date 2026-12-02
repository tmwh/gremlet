// The organization (the chart of teams, and the same teams by project), the project page (teams, issues,
// context, settings), adding a project. Every team has one project and at most one team it reports to.
function projIcon(p, size) { return icon(p.repo ? "branch" : "folder", size); }
function OrgHead(view) {
  return ScenarioBanner() + '<header class="vh"><h1>Organization</h1><span class="seg"><button aria-pressed="' + (view === "org") + '"' + act("go", "org") + ">" + icon("teams", "sm") + 'Chart</button><button aria-pressed="' + (view === "projects") + '"' + act("go", "projects") + ">" + icon("folder", "sm") + 'By project</button></span><span class="grow"></span><button class="btn btn-outline only-desk"' + act("dialog", "hire") + ">" + icon("plus", "sm") + 'Hire</button><button class="btn btn-primary" aria-label="Add a project"' + act("dialog", "project") + ">" + icon("plus", "sm") + '<span class="only-desk">Add a project</span></button></header>';
}
function subtree(id) { return kids(id).reduce(function (a, k) { return a.concat([k], subtree(k)); }, []); }
function branchOpen(id) { var all = subtree(id); return DATA.issues.filter(function (i) { return all.indexOf(i.team) >= 0 && i.status !== "done" && i.status !== "backlog"; }).length; }
// What a managing team may hire and how much of each limit is in use (the staffing policy's counts).
function HireLine(id) {
  var c = team(id).staffing.counts;
  if (state.q.hire === "people") return '<span class="faint" style="font-size:11.5px">People hire · no ranges of its own</span>';
  if (state.q.hire === "top") c = { onDemand: 3, onDemandMax: 3, hires: 2, hiresMax: 5, level: 1, levelMax: 3 };
  if (!c) return "";
  var part = function (used, max, words) {
    var t = used + " of " + max + " " + words;
    return used >= max ? '<span class="badge warn">' + t + '</span>' : "<span>" + t + "</span>";
  };
  return '<span class="faint" style="font-size:11.5px">' + part(c.onDemand, c.onDemandMax, "on demand") + " · " + part(c.hires, c.hiresMax, "hires this week") + " · " + part(c.level, c.levelMax, "levels deep") + "</span>";
}
function OrgNode(id) {
  var t = team(id), st = teamState(id), p = DATA.projects[t.project], ks = kids(id), own = !t.parent || t.ownProject;
  var open = DATA.issues.filter(function (i) { return i.team === id && i.status !== "done" && i.status !== "backlog"; }), cur = open[0];
  var all = subtree(id), shut = !!(state.orgShut || {})[id];
  var roll = all.length + (all.length === 1 ? " team" : " teams");
  if (shut) {
    var needs = all.filter(function (k) { return teamState(k)[0] === "needs"; }).length;
    var n = DATA.issues.filter(function (i) { return all.indexOf(i.team) >= 0 && i.status !== "done"; }).length;
    roll += (needs ? " · " + needs + (needs === 1 ? " needs you" : " need you") : "") + " · " + n + " open issues" + RollBudget(id);
  }
  return '<div class="oc-kid"><a class="oc-node' + (t.onDemand ? " od-node" : "") + '" href="' + href("team/" + id) + '"><span class="row" style="gap:10px">' + teamAv(id, 36, st[0] === "paused" ? "asleep" : null) + '<span class="col"><b class="trunc" style="font-weight:600">' + esc(t.name) + '</b><span class="t2">' + statusIcon(st[0]) + '<span class="trunc">' + esc(st[1]) + "</span></span></span></span>" +
    (cur ? '<span class="oc-iss"><span class="key">' + cur.key + '</span><span class="trunc">' + esc(cur.title) + "</span>" + '<span class="faint">' + open.length + " open issue" + (open.length === 1 ? "" : "s") + (ks.length ? " · " + branchOpen(id) + " in its branch" : "") + "</span>" + "</span>" : '<span class="oc-iss"><span class="faint">No open issue</span></span>') +
    '<span class="row" style="gap:3px">' + t.roster.map(function (a) { return gremlinAv(a.name, 18); }).join("") + '<span class="faint" style="font-size:11.5px;margin-left:4px">' + esc(t.harness) + "</span></span>" +
    '<span class="row" style="gap:6px;flex-wrap:wrap">' + (own ? '<span class="chip">' + projIcon(p, "sm") + esc(p.name) + "</span>" : '<span class="faint" style="font-size:11.5px">in ' + esc(p.name) + "</span>") + (t.staffing ? '<span class="chip line">' + icon("bolt", "sm") + "Hires</span>" : "") + (t.onDemand ? '<span class="chip line">' + icon("bolt", "sm") + "On demand</span>" : "") + AccessChip(id) + "</span>" + (t.staffing ? HireLine(id) : "") + BudgetLine(id) + "</a>" +
    (ks.length ? '<button class="oc-fold" aria-expanded="' + !shut + '"' + act("org-fold", id) + ' title="' + (shut ? "Show" : "Hide") + " the teams under " + esc(t.name) + '">' + icon(shut ? "right" : "down", "sm") + roll + "</button>" + (shut ? "" : '<div class="oc-kids">' + ks.map(OrgNode).join("") + "</div>") : "") + "</div>";
}
Actions["org-fold"] = function (id) { state.orgShut = state.orgShut || {}; state.orgShut[id] = !state.orgShut[id]; };
Screens.org = {
  title: "Organization",
  render: function () {
    if (state.scenario === "empty") return Screens.projects.render();
    return OrgHead("org") + '<div class="page"><div class="page-in" style="max-width:1120px"><p class="lead" style="margin-bottom:20px">Who answers to whom. Work comes down the lines as issues, and what blocks a team goes back up. A team works in its parent\'s project unless it has its own.</p>' +
      '<div class="oc"><div class="oc-node person-node"><span class="row" style="gap:10px">' + personAv("mira", 36) + '<span class="col"><b style="font-weight:600">Mira Kovač</b><span class="t2">Owner · responsible for 4 teams</span></span></span></div>' +
      '<div class="oc-kids">' + orgRoots().map(OrgNode).join("") + "</div></div>" +
      '<div class="row" style="margin-top:24px;gap:16px;flex-wrap:wrap"><span class="row faint" style="font-size:12px;gap:6px"><span class="chip">' + icon("branch", "sm") + 'Gremlet</span>a team with a project of its own; the teams under it inherit it</span><span class="row faint" style="font-size:12px;gap:6px"><span class="chip line">' + icon("bolt", "sm") + 'Hires</span>may hire teams under itself, inside its ranges</span><span class="row faint" style="font-size:12px;gap:6px"><span class="chip line">' + icon("bolt", "sm") + "On demand</span>hired that way; dismissed when idle</span>" + '<span class="row faint" style="font-size:12px;gap:6px"><span class="chip line">' + icon("eye", "sm") + "Reads only</span>builds and tests, cannot change the repository</span>" + '<span class="row faint" style="font-size:12px;gap:6px"><span class="meter" style="width:28px"><i style="width:60%"></i></span>run time used, of the budget the team holds</span>' + '<span class="row faint" style="font-size:12px;gap:6px"><span class="key">GRM-142</span>what the team is on now; +1 is one more open issue</span></div></div></div>';
  },
};
Screens.projects = {
  title: "Organization",
  render: function () {
    var head = OrgHead("projects");
    if (state.scenario === "empty") {
      return head + '<div class="empty">' + gremlinAv("Gremlet", 56, { mood: "asleep" }) + "<h2>No projects yet</h2><p>A project is what the work is about: a repository or a folder of documents, with its setup, its secrets, and its rules. Teams are hired into a project and work only there.</p><button class=\"btn btn-primary\"" + act("dialog", "project") + ">Add a project</button></div>";
    }
    var secs = Object.keys(DATA.projects).map(function (k) {
      var p = DATA.projects[k], ids = projectTree(k).map(function (x) { return x[0]; });
      return '<section><div class="proj-sec-h"><a class="row" style="gap:8px;min-width:0" href="' + href("project/" + k) + '">' + projIcon(p) + '<h2 class="h2">' + esc(p.name) + '</h2><span class="key">' + k + '</span>' + PrivateMark("project", k, true) + '</a><span class="muted trunc only-desk">' + (p.repo ? esc(p.repo) : "No repository") + '</span><span class="grow"></span><a class="btn btn-ghost btn-sm" href="' + href("project/" + k + "/issues") + '">' + p.open + ' open issues</a><button class="btn btn-outline btn-sm"' + act("dialog", "hire") + ' data-arg2="' + k + '">' + icon("plus", "sm") + "Hire a team</button></div>" +
        (ids.length ? '<div class="grid3">' + ids.map(TeamCard).join("") + "</div>" : '<div class="callout">' + icon("st-idle") + "<span><b>No teams yet.</b> Issues in this project wait until a team is hired into it.</span></div>") + "</section>";
    }).join("");
    return head + '<div class="page"><div class="page-in stack-v"><p class="lead">The same teams by what they work on. A project is the work itself: a repository or a folder, its setup and its rules. A team works in exactly one.</p>' + secs + "</div></div>";
  },
};
Screens.teams = Screens.projects;

var PROJECT_TABS = [["teams", "Teams"], ["issues", "Issues"], ["context", "Context"], ["workspace", "Workspace"], ["settings", "Settings"]];
Screens.project = {
  title: function (a) { return DATA.projects[a[0]] ? DATA.projects[a[0]].name : "Project"; },
  render: function (a) {
    var k = DATA.projects[a[0]] ? a[0] : "GRM", p = DATA.projects[k], tab = a[1] || "teams", ids = projectTeams(k);
    var allPaused = ids.length && ids.every(function (id) { return state.paused[id]; });
    var body = { teams: ProjectTeams, issues: ProjectIssues, context: ProjectContext, workspace: ProjectWorkspace, settings: ProjectSettings }[tab](k);
    return ScenarioBanner() + '<div class="hero"><span class="proj-tile">' + projIcon(p) + '</span><div class="col"><h1>' + esc(p.name) + ' <span class="key" style="font-size:12px;font-weight:500">' + k + '</span>' + PrivateMark("project", k) + '</h1><span class="row muted" style="flex-wrap:wrap;gap:6px"><span>' + (p.repo ? esc(p.repo) : "No repository") + '</span><span class="sep"></span><span>' + ids.length + (ids.length === 1 ? " team" : " teams") + '</span><span class="sep"></span><span>' + p.open + ' open issues</span><span class="sep only-desk"></span><span class="only-desk">Pool: ' + p.pool + "</span></span></div>" +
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

function StaffingNote(k) {
  var p = DATA.projects[k], m = p.staffedBy && team(p.staffedBy), sf = m && m.staffing;
  if (!sf) return '<div class="callout">' + icon("user") + "<span><b>People staff this project.</b> No managing team hires here, so a team appears only when a person hires it.</span></div>";
  var r = sf.ranges.filter(function (x) { return x.project === k; })[0];
  var full = r && r.now >= r.max;
  return '<div class="callout' + (full ? " warn" : "") + '">' + icon("bolt") + "<span><b>" + esc(m.name) + " staffs this project.</b> It gives each issue to a free team, or hires another from the " + (r ? r.name : "") + " template to work in parallel: " + (r ? r.now + " of " + r.max + " " + r.name.toLowerCase() + " teams" : "") + (full ? ", so the next hire asks you first." : ", so it can hire " + (r.max - r.now) + " more without asking.") + ' <a class="link" href="' + href("team/" + p.staffedBy + "/settings") + '">Staffing of ' + esc(m.name) + "</a></span></div>";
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
// What every team of the project reads before its own rules. A project can have none.
var PROJECT_INSTRUCTIONS = { GRM: "Rust for the platform and the worker, TypeScript for the web client. Every change comes with its tests. Never push to master: open a pull request and wait for its checks." };
// The tab is the project's instructions and its rules. Memory is a team's, and the tab says so above the teams it points to.
function ProjectContext(k) {
  var p = DATA.projects[k], rules = PROJECT_RULES[k] || [], ids = projectTeams(k), text = PROJECT_INSTRUCTIONS[k] || "", admin = person(viewer()).role !== "Member";
  return '<div class="page"><div class="page-in stack-v" style="max-width:720px">' +
    '<div class="block"><div class="block-h"><h3 class="grow">Instructions</h3>' + (admin ? '<button class="btn btn-outline btn-sm"' + act("toast", "The instructions open as Markdown, with Save instructions and Cancel") + ">Edit instructions</button>" : "") + '</div><div class="setrow"><span class="d">Every team in the project reads these, before its own rules.</span></div>' +
      (text ? '<div class="setrow one-col"><span class="wrap">' + esc(text) + "</span></div>" : '<div class="setrow one-col"><span class="muted">The project has no instructions yet.</span></div>') +
      (admin ? "" : '<div class="setrow"><span class="d">Only owners and admins can change the project’s instructions.</span></div>') + "</div>" +
    '<div class="block"><div class="block-h"><h3 class="grow">Project rules<span class="count" style="margin-left:8px">' + rules.length + "</span></h3>" + (p.repo ? '<button class="btn btn-outline btn-sm"' + act("toast", "A pull request against master opens with the new rule file") + ">Propose a rule</button>" : '<button class="btn btn-outline btn-sm"' + act("dialog", "rule") + ">New rule</button>") + '</div><div class="setrow"><span class="d">Every team in the project inherits these. A team can replace one with a rule of the same key, or switch one off for itself.</span></div>' + rules.map(function (r) {
      return '<div class="setrow"><span class="col"><b class="mono" style="font-weight:500;font-size:12.5px">' + r[0] + '</b><span class="muted" style="font-size:12.5px">' + r[1] + '</span></span><span class="row" style="gap:6px"><span class="chip line">' + r[2] + '</span><span class="chip line">' + r[3] + "</span></span></div>";
    }).join("") + '<div class="setrow"><span class="d">' + (p.repo ? "These live in the repository and change by pull request. Gremlet reads them from master, never from the branch a team is working on." : "This project has no repository, so its rules are kept in Gremlet and edited here. Every change is a version you can roll back.") + "</span></div></div>" +
    '<div class="block"><div class="block-h"><h3>What each team is told</h3></div>' + ids.map(function (id) {
      var t = team(id), n = k === "GRM" ? (id === "mgmt" ? 1 : 3) : 2;
      return '<div class="setrow" style="grid-template-columns:28px minmax(0,1fr) auto">' + teamAv(id, 28) + '<span class="col"><b style="font-weight:600">' + esc(t.name) + '</b><span class="muted" style="font-size:12.5px">' + n + " of this project\'s rules reach it, after Gremlet HQ\'s and before its own</span></span>" + '<a class="btn btn-ghost btn-sm" href="' + href("team/" + id + "/context") + '">Effective context</a></div>';
    }).join("") + '<div class="setrow"><span class="d">Rules apply from the broadest owner to the narrowest: Gremlet HQ, then ' + esc(p.name) + ", then the team, then the responsible member.</span></div>" + '<div class="setrow"><span class="d">Memory belongs to a team: open a team to read what it remembers.</span></div></div></div></div>';
}
function ProjectSettings(k) {
  var p = DATA.projects[k], ids = projectTeams(k);
  return '<div class="page"><div class="page-in stack-v" style="max-width:720px">' +
    '<div class="block"><div class="block-h"><h3>Name and keys</h3></div><div class="setrow"><label for="ps-name">Name</label><input id="ps-name" class="input" style="width:220px" value="' + esc(p.name) + '"></div><div class="setrow"><label for="ps-key">Issue key prefix</label><input id="ps-key" class="input mono" style="width:90px" value="' + k + '"><span class="d">Issues here are ' + k + "-1, " + k + "-2 and so on. If you change the prefix, keys already written in commits and comments keep working.</span></div></div>" +
    '<div class="block"><div class="block-h"><h3 class="grow">Where the work lives</h3><button class="btn btn-outline btn-sm"' + act("toast", "Choose a repository the GitHub App can see") + ">" + (p.repo ? "Add a repository" : "Connect a repository") + "</button></div>" + (p.repo ? '<div class="setrow one-col"><span class="row">' + icon("branch") + '<b style="font-weight:600">' + esc(p.repo) + '</b><span class="chip line">Primary</span></span><span class="muted">GitHub App · master</span><span class="d">How it reaches each worker, and how much disk it may use, is on the <a class="link" href="' + href("project/" + k + "/workspace") + '">Workspace</a> tab.</span></div><div class="setrow"><span>Setup</span><span class="muted mono" style="font-size:12px">just setup · 48 s</span><span class="d">Runs when a workspace is created. A snapshot from today 09:12 makes a new workspace ready in about 6 seconds.</span></div><div class="setrow"><span>Started with each workspace</span><span class="muted mono" style="font-size:12px">postgres · platform :8080</span></div>' : '<div class="setrow"><span class="row">' + icon("folder") + '<b style="font-weight:600">Project Drive</b></span><span class="muted">14 files</span><span class="d">This project has no repository. Its files are versioned in the project\'s Drive and mounted into every workspace.</span></div>') + "</div>" +
    '<div class="block"><div class="block-h"><h3>Its teams</h3></div><div class="setrow"><span>Staffing</span>' + (p.staffedBy ? '<a class="btn btn-outline btn-sm" href="' + href("team/" + p.staffedBy + "/settings") + '">Staffing of ' + esc(team(p.staffedBy).name) + "</a>" : '<span class="muted">By people</span>') + '<span class="d">' + (p.staffedBy ? esc(team(p.staffedBy).name) + " gives this project\'s issues to its teams and may hire more of them, inside ranges set on that team." : "No managing team hires here.") + '</span></div><div class="setrow"><span>Default pool</span><span class="muted">' + p.pool + '</span><span class="d">Where a team runs unless it is given another worker when hired.</span></div><div class="setrow"><span>Budget</span><span class="muted num">' + p.budget + ' of run time this week</span><span class="d">Shared by its ' + ids.length + (ids.length === 1 ? " team" : " teams") + ". A team\'s own budget fits inside it.</span></div><div class=\"setrow\"><span>Approvals</span><span class=\"chip\">As in Gremlet HQ</span><span class=\"d\">A project can only be stricter than the organization, and a team only stricter than its project.</span></div></div>" +
    IntakeBlock(k) +
    ProjectHiring(k) +
    SeenByBlock("project", k) +
    SecretsBlock("project") +
    '<div class="block"><div class="block-h"><h3>Archive</h3></div><div class="setrow"><span>Archive ' + esc(p.name) + '</span><button class="btn btn-outline btn-sm" style="color:var(--destructive)"' + act("toast", "Archiving asks for the project\'s name first") + '>Archive</button><span class="d">Its ' + ids.length + (ids.length === 1 ? " team is" : " teams are") + " paused and its issues become read-only. Keys keep working. It can be restored.</span></div></div></div></div>";
}

// ---- add a project and pick its staffing: project, staffing, setup ----
var PROJECT_STAFF = [["org", "Product organization"], ["dev", "One development team"], ["writing", "One writing team"], ["none", "No teams yet"]];
Dialogs.project = function () {
  var step = state.projStep || 1, src = state.projSrc || "github", pick = state.projTpl || "org", mode = state.projMode || "auto";
  var T = pick === "none" ? null : template(pick), tree = T && !!T.children;
  var n = !T ? 0 : tree ? 1 + T.children.reduce(function (x, c) { return x + c.min; }, 0) : 1;
  var b;
  if (step === 1) {
    b = '<div class="col" style="gap:8px">' + [["github", "branch", "A GitHub repository", "Teams work in checkouts and open pull requests."], ["remote", "terminal", "Another git remote", "Any host. Teams push branches; reviews happen where you do them."], ["none", "folder", "No repository", "Documents and files, kept in the project\'s Drive."]].map(function (x) {
      return '<button class="pick" style="grid-template-columns:20px minmax(0,1fr)" aria-pressed="' + (src === x[0]) + '"' + (src === x[0] ? " autofocus" : "") + act("proj-src", x[0]) + ">" + icon(x[1]) + '<span><b style="font-weight:600">' + x[2] + "</b><small>" + x[3] + "</small></span></button>";
    }).join("") + "</div>" +
      '<div class="form">' + (src === "github" ? '<label for="pj-repo">Repository</label><select id="pj-repo" class="select"><option>gremlet/website</option><option>gremlet/docs</option></select>' : src === "remote" ? '<label for="pj-repo">Remote</label><input id="pj-repo" class="input mono" value="git@git.example.org:gremlet/website.git">' : "") +
      '<label for="pj-name">Name</label><input id="pj-name" class="input" value="Website">' +
      '<label for="pj-key">Issue key prefix</label><div><input id="pj-key" class="input mono" style="width:90px" value="WEB"><p class="help">Issues will be WEB-1, WEB-2 and so on.</p></div>' +
      '<label for="pj-vis">Who can see it</label><div><select id="pj-vis" class="select"><option>Everyone in ' + esc(DATA.org.name) + '</option><option>Only people given access</option></select><p class="help">Owners and admins always see it. You can change this later in the project\'s settings.</p></div></div>';
  } else if (step === 2) {
    b = '<div class="hire-cols"><div class="col" style="gap:6px"><div class="sec-h" style="margin:0">Who works on it</div>' + PROJECT_STAFF.map(function (x) {
      var t = x[0] === "none" ? null : template(x[0]);
      return '<button class="pick tight" aria-pressed="' + (pick === x[0]) + '"' + (pick === x[0] ? " autofocus" : "") + act("proj-tpl", x[0]) + ">" + (t ? gremlinAv(t.lead, 28) : '<span class="person" style="--s:28px">' + icon("plus", "sm") + "</span>") + '<span class="col"><b style="font-weight:600">' + x[1] + '</b><small class="trunc">' + (t ? t.roles : "Hire them yourself, one at a time") + "</small></span>" + (t && t.children ? '<span class="chip line">Tree</span>' : "<span></span>") + "</button>";
    }).join("") + '<div class="form" style="grid-template-columns:96px minmax(0,1fr);margin-top:6px"><label for="pj-parent">Reports to</label><select id="pj-parent" class="select"><option>Nobody: it reports to you</option><option>Management · Gremlet</option></select></div></div>' +
      '<div class="col" style="gap:6px"><div class="sec-h" style="margin:0">This hires</div>' + (T ? TemplateTree(pick) : '<div class="tt"><div class="tt-row" style="grid-template-columns:minmax(0,1fr)"><span class="muted">Nothing. The project waits for its first team.</span></div></div>') +
      (tree ? '<div class="col" style="gap:6px;margin-top:4px"><span class="seg seg-stack" role="group" aria-label="Who hires more teams">' + [["off", "Only I hire"], ["propose", "It proposes"], ["auto", "It hires inside the ranges"]].map(function (m) { return '<button aria-pressed="' + (mode === m[0]) + '"' + act("proj-mode", m[0]) + ">" + m[1] + "</button>"; }).join("") + '</span><p class="muted" style="font-size:12.5px">' + { off: "Management gives work to the teams it has. Only people hire.", propose: "Management asks for each team it wants. You approve every hire.", auto: n + " teams now. Management hires the rest when the work needs them, up to the top of each range, without asking. Beyond that it asks you." }[mode] + "</p></div>" : '<p class="muted" style="font-size:12.5px">' + (T ? "One team now, and nobody hires more unless you do." : "A project does nothing until a team is hired into it.") + "</p>") + "</div></div>";
  } else {
    b = '<div class="form"><label for="pj-worker">Runs on</label><div><select id="pj-worker" class="select"><option>Pool: servers · atlas · 4 of 8 slots free</option><option>Pool: laptops</option><option>mira-mbp · your laptop</option></select><p class="help">The project\'s default. A team can be moved later.</p></div>' +
      '<label for="pj-resp">Responsible</label><div><select id="pj-resp" class="select"><option>Mira Kovač (you)</option><option>Tomás Herrera</option></select><p class="help">Usage is counted against this person unless an issue has another responsible member.' + (tree && mode !== "off" ? " The teams Management hires later get the same responsible member." : "") + "</p></div>" +
      (tree ? '<label for="pj-h1">Management on</label><select id="pj-h1" class="select"><option>Claude Code · atlas is signed in</option><option>Codex CLI · no credential on atlas</option><option>oh-my-pi · the organization\'s key</option></select><label for="pj-h2">Development on</label><select id="pj-h2" class="select"><option>Claude Code · atlas is signed in</option><option>Codex CLI · no credential on atlas</option><option>oh-my-pi · the organization\'s key</option></select>' : T ? '<label for="pj-h1">Harness</label><select id="pj-h1" class="select"><option>Claude Code · atlas is signed in</option><option>Codex CLI · no credential on atlas</option><option>oh-my-pi · the organization\'s key</option></select>' : "") +
      '<label for="pj-budget">Budget</label><div><div class="row"><input id="pj-budget" class="input" style="width:90px" value="40"><span class="muted">hours of run time a week, for the whole project</span></div><p class="help">Every team\'s budget, including teams hired on demand, comes from inside it.</p></div>' + (T ? '<label for="pj-intake">Intake team</label><div><select id="pj-intake" class="select">' + (tree ? "<option>Management</option><option>No intake team</option>" : "<option>No intake team</option><option>" + esc(T.name) + " team</option>") + '</select><p class="help">' + (tree ? "Issues nobody assigns go to Management first." : "Issues nobody assigns wait unassigned.") + "</p></div>" : "") + "</div>";
  }
  var steps = [[1, "Project"], [2, "Staffing"], [3, "Setup"]];
  return '<div class="dialog' + (step === 2 ? " wide" : "") + '" role="dialog" aria-modal="true" aria-labelledby="pj-h"><div class="dlg-h"><h2 id="pj-h">Add a project</h2><span class="grow"></span><span class="steps">' + steps.map(function (x, i) { return (i ? icon("right", "sm") : "") + '<span class="' + (step === x[0] ? "on" : "") + '">' + x[1] + "</span>"; }).join("") + '</span></div><div class="dlg-b">' + b + '</div><div class="dlg-f">' + (step > 1 ? '<button class="btn btn-ghost"' + act("proj-step", step - 1) + ">Back</button>" : '<button class="btn btn-ghost"' + act("close-dialog", "force") + ">Cancel</button>") + '<span class="grow"></span>' + (step < 3 ? '<button class="btn btn-primary"' + act("proj-step", step + 1) + ">Continue</button>" : '<button class="btn btn-primary"' + act("proj-done") + ">" + (n ? "Create Website with " + n + (n === 1 ? " team" : " teams") : "Create Website without a team") + "</button>") + "</div></div>";
};
Actions["proj-src"] = function (v) { state.projSrc = v; };
Actions["proj-step"] = function (n) { state.projStep = Number(n); };
Actions["proj-tpl"] = function (id) { state.projTpl = id; };
Actions["proj-mode"] = function (m) { state.projMode = m; };
Actions["proj-done"] = function () {
  var src = state.projSrc || "github", pick = state.projTpl || "org", mode = state.projMode || "auto";
  var clone = function (from, id, name, names, parent) {
    var t = JSON.parse(JSON.stringify(DATA.teams[from]));
    t.id = id; t.project = "WEB"; t.name = name; t.parent = parent; t.reportsTo = parent ? DATA.teams[parent].name : "Mira Kovač"; t.lead = names[0];
    t.roster.forEach(function (a, i) { a.name = names[i]; });
    t.state = "idle"; t.line = "Free"; t.issue = null; t.ago = "now"; t.budget.used = 0; t.worker = "atlas"; t.harness = "Claude Code"; t.harnessVersion = "2.1.332"; t.responsible = "mira";
    delete t.onDemand; delete t.ownProject; delete t.staffing;
    DATA.teams[id] = t;
    return t;
  };
  DATA.projects.WEB = { key: "WEB", name: "Website", purpose: "The public site.", repo: src === "none" ? null : "gremlet/website", pool: "servers", open: 0, budget: "0 of 40 h" };
  var n = 0;
  if (pick === "org") {
    var m = clone("mgmt", "site-mgmt", "Site management", ["Flint", "Dial", "Gauge", "Nub"], null);
    m.template = "Product organization";
    if (mode !== "off") { m.staffing = { mode: mode, runAs: "Claude Code · pool servers", idle: "a day", ranges: [{ tpl: "dev", name: "Development", project: "WEB", min: 1, max: 3, now: 1 }, { tpl: "writing", name: "Writing", project: "WEB", min: 0, max: 1, now: 0 }] }; DATA.projects.WEB.staffedBy = "site-mgmt"; }
    clone("core", "site-dev", "Site team", ["Pivot", "Hinge", "Spoke", "Clasp"], "site-mgmt"); n = 2;
  } else if (pick === "dev") { clone("core", "site-dev", "Site team", ["Pivot", "Hinge", "Spoke", "Clasp"], null); n = 1; }
  else if (pick === "writing") { clone("launch", "site-copy", "Copy desk", ["Inkwell", "Smudge", "Serif"], null); n = 1; }
  state.projStep = 1; state.dialog = null;
  toast("Website created" + (n ? " with " + n + (n === 1 ? " team" : " teams") + ". Give it its first issue." : ". It has no team yet."));
  go("project/WEB"); return false;
};
