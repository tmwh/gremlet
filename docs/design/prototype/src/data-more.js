// Sample data for hiring policy, hire requests, budgets along the tree, the workspace policy of a project and
// repository access. It continues the scenario of data.js.

// Repository access per team: write, read or none. Management reviews what comes back, so it reads.
DATA.access = { mgmt: "read", core: "write", web: "write", core2: "write" };
var ACCESS = {
  write: ["Write", "Commits, branches, pushes and opens pull requests."],
  read: ["Read", "Builds and tests the code but cannot change the repository: no commit, branch, push or pull request, and no push credential."],
  none: ["None", "No checkout. It reads code on demand, a file at a time."],
};
function access(id) { return DATA.projects[team(id).project].repo ? DATA.access[id] || "write" : null; }
template("mgmt").access = "read"; template("dev").access = "write"; template("writing").access = "none";

// The hiring policy: set for the organization, narrowed by a project and by a managing team. null means "as above".
DATA.policy = [
  { k: "mode", name: "Hiring mode", org: "Hires inside the limits", project: "Hires are allowed here", team: "Hires inside the limits", help: "Set for the organization and for each managing team. A project can only refuse hires." },
  { k: "teams", name: "Teams hired on demand under one managing team", org: 6, project: 4, team: null, now: 1 },
  { k: "depth", name: "Levels of teams below a managing team", org: 3, project: null, team: 1, now: 1 },
  { k: "rate", name: "Hires in a period", org: "6 a day", project: null, team: "4 a day", now: 1 },
  { k: "carve", name: "Largest budget one hire may carve", org: "10 h of run time · $60", project: null, team: "8 h of run time", help: "Up to four figures: run time, tokens, runs and cost. A hire must fit each one that is set." },
  { k: "idle", name: "Idle time before a hired team is dismissed", org: "A day", project: null, team: null },
  { k: "answers", name: "Who answers a hire request", org: "The member responsible for the issue", project: null, team: null, help: "Or one named member, who is then the only one to answer. Otherwise an owner or admin can take the issue over and answer." },
];

// What a template hires, agent by agent. A hire request and the import preview list it in full.
var CREW = {
  mgmt: [["Team lead", "Opus 5.5", "high"], ["CEO", "Opus 5.5", "high"], ["CTO", "Opus 5.5", "high"], ["COO", "Sonnet 5.5", "medium"]],
  dev: [["Team lead", "Opus 5.5", "high"], ["Engineering manager", "Opus 5.5", "medium"], ["Developer", "Sonnet 5.5", "high"], ["QA", "Sonnet 5.5", "medium"]],
  writing: [["Team lead", "Opus 5.5", "high"], ["Writer", "Sonnet 5.5", "high"], ["Editor", "Sonnet 5.5", "medium"]],
};

// Hire requests. A hire by a managing team is a request with a state; inside the limits it is ready at once.
DATA.hires = [
  { id: "H-7", state: "waiting", rev: 2, team: "mgmt", by: "Sprocket", issue: "GRM-120", tpl: "dev", name: "Development 4", project: "GRM", ago: "3h", inbox: "n7",
    why: "GRM-138 and GRM-139 wait on Web team, and Core team and Core team 2 are busy.",
    earlier: "You denied revision 1 at 10:41 and wrote: “Not on a laptop. Put it on atlas.” Sprocket changed where the team runs and sent it again.",
    carve: 5, worker: "atlas", harness: "Claude Code",
    limits: [["Development teams under Management", "3 of 3", "This would be the 4th. It is why Management asks.", true], ["Teams hired on demand under Management", "1 of 4", "", false], ["Hires today", "1 of 4", "", false], ["Levels below Management", "1 of 1", "A development team hires nobody.", false], ["Largest budget for one hire", "5 of 8 h", "", false], ["Budget Management has left to carve", "5 of 5.6 h", "", false]],
    history: [["10:32", "Sprocket drafted the request"], ["10:36", "Submitted. Over the range, so it waits for a person"], ["10:41", "Mira denied it with a reply"], ["10:58", "Sprocket submitted revision 2"]] },
  { id: "H-6", state: "ready", rev: 1, team: "mgmt", by: "Sprocket", issue: "GRM-144", tpl: "dev", name: "Core team 2", made: "core2", project: "GRM", ago: "12m",
    why: "Core team had two issues queued behind GRM-142.", carve: 8, worker: "atlas", harness: "Claude Code",
    limits: [["Development teams under Management", "2 of 3", "", false], ["Teams hired on demand under Management", "0 of 4", "", false], ["Hires today", "0 of 4", "", false], ["Levels below Management", "1 of 1", "", false], ["Largest budget for one hire", "8 of 8 h", "", false], ["Budget Management has left to carve", "8 of 13.6 h", "", false]],
    history: [["13:53", "Sprocket submitted the request"], ["13:53", "Inside every limit, so nobody was asked"], ["13:54", "Ready: the team exists and Claude Code answered on atlas"], ["13:56", "Mira renamed it from Development 3 to Core team 2"]] },
  { id: "H-8", state: "draft", rev: 1, team: "mgmt", by: "Sprocket", issue: "LCH-9", tpl: "writing", name: "Writing 2", project: "LCH", ago: "4m",
    why: "LCH-9 has no team, and Launch team is waiting on you.", carve: 3, worker: "atlas", harness: "Claude Code",
    limits: [["Writing teams under Management", "1 of 2", "", false], ["Teams hired on demand under Management", "1 of 6", "", false], ["Hires today", "1 of 4", "", false], ["Largest budget for one hire", "3 of 8 h", "", false], ["Launch's budget left to carve", "3 of 3.9 h", "", false]],
    history: [["14:02", "Sprocket started a draft"]] },
  { id: "H-5", state: "denied", rev: 1, team: "mgmt", by: "Sprocket", issue: "GRM-139", tpl: "dev", name: "Development 4", project: "GRM", ago: "yesterday", who: "tomas",
    why: "GRM-139 failed twice on Web team.", reply: "A new team would hit the same session bug. Fix it on Web team first.", carve: 6, worker: "tomas-mbp", harness: "Codex CLI", limits: [],
    history: [["Mon 16:10", "Sprocket submitted the request"], ["Mon 16:31", "Tomás denied it with a reply"]] },
  { id: "H-3", state: "withdrawn", rev: 1, team: "mgmt", by: "Sprocket", issue: "GRM-131", tpl: "dev", name: "Development 3", project: "GRM", ago: "Friday",
    why: "Core team became free before a person answered.", carve: 6, worker: "atlas", harness: "Claude Code", limits: [],
    history: [["Fri 11:20", "Sprocket submitted the request"], ["Fri 11:42", "Sprocket withdrew it: Core team finished GRM-126 and took the issue"]] },
];
function hire(id) { return DATA.hires.filter(function (h) { return h.id === id; })[0]; }
DATA.inbox.forEach(function (n) { if (n.id === "n7") { n.hire = "H-7"; n.title = "Hire “Development 4” into Gremlet, a 4th development team"; n.confirm = "Hire Development 4";
  n.facts = [["Why", "GRM-138 and GRM-139 wait on Web team; Core team and Core team 2 are busy"], ["Over the limit", "Management has 3 of 3 development teams. You set the range."], ["Team", "Development template: lead, engineering manager, developer, QA, on Claude Code"], ["Runs on", "atlas, in containers · 5 of 8 slots free"], ["Pays", "Mira: she is responsible for GRM-120. Runs use atlas's Claude Max"], ["Repository", "Write access to gremlet/gremlet"], ["Budget", "Carves 5 h a week from the 5.6 h Management has left"], ["Afterwards", "Dismissed after a day with no open issue. No limit moves."]]; } });

// The workspace policy of Gremlet, whose repository is too large for a checkout per issue on every machine.
DATA.workspace = {
  GRM: {
    mode: "worktree", fetch: "blobless", sparse: [], max: 4, disk: 60, after: "remove", readers: 2, cold: "10 min", output: "keep",
    sizes: "41 GB with every file of its history · 6.2 GB fetched this way",
    overrides: [
      { on: "worker", id: "atlas", set: [["mode", "Shared checkout"], ["disk", "120 GB"]], by: "Tomás, on Friday" },
      { on: "worker", id: "mira-mbp", set: [["mode", "Mira’s existing checkout"], ["root", "~/code/gremlet"]], by: "Mira, when she paired it" },
      { on: "team", id: "web", set: [["paths", "apps/web, packages/ui, packages/tokens"]], by: "the Development template and Tomás" },
    ],
    workers: {
      atlas: { mode: "Shared checkout", has: "Has the repository · fetched 2 min ago", used: 71, budget: 120,
        parts: [["The repository’s one copy", 6.2, "chart-2"], ["The shared checkout", 38.5, "chart-1"], ["Build output kept for the next team", 24.8, "chart-4"], ["Saved work of 2 parked issues", 1.1, "chart-3"], ["A copy for readers at 9c41e7a", 0.4, "chart-5"]],
        lease: { team: "core2", issue: "GRM-144", since: "13:54", holds: "its run is live" },
        readers: "Management reads 9c41e7a, the head of gremlet#31, in a copy of its own. 1 of 2 reader copies.",
        rows: [["GRM-144", "core2", "working", "Holds the checkout"], ["GRM-120", "mgmt", "waiting", "Reads a copy at 9c41e7a"]] },
      "mira-mbp": { mode: "Mira’s existing checkout", has: "Uses ~/code/gremlet as it is. Nothing is cloned.", used: 44.1, budget: 60,
        parts: [["Mira’s checkout", 41.6, "chart-1"], ["Saved work of 1 parked issue", 0.3, "chart-3"], ["Build output", 2.2, "chart-4"]],
        lease: { team: "core", issue: "GRM-142", since: "14:02", holds: "its run is live" },
        rows: [["GRM-142", "core", "working", "Holds the checkout"], ["GRM-143", "core", "queued", "Parked: branch and saved work, no directory"]] },
      "tomas-mbp": { mode: "A worktree per issue", has: "Has the repository · fetched 22 min ago", used: 19.4, budget: 60,
        parts: [["The repository’s one copy", 6.2, "chart-2"], ["3 workspaces, 3 paths each", 12.6, "chart-1"], ["Saved work of 1 parked issue", 0.6, "chart-3"]],
        rows: [["GRM-138", "web", "waiting", "Workspace kept while it waits"], ["GRM-141", "web", "review", "Workspace kept while it waits"], ["GRM-139", "web", "failed", "Workspace kept"], ["GRM-145", "web", "paused", "Parked at 13:10 to stay under 3 workspaces"]] },
    },
  },
};
var WS_MODES = [
  ["worktree", "A worktree per issue", "Every open issue gets its own directory, and all of them borrow the worker’s one copy of the repository.", "The default. At the limit below, the waiting issue used longest ago is parked."],
  ["clone", "A clone per issue, in a container", "Each issue gets its own clone inside its container, borrowing the worker’s copy read-only.", "For workers that run teams in containers."],
  ["shared", "One shared checkout", "The worker keeps a single checkout of the project. One writing team uses it at a time, and the others wait their turn.", "For a repository too large for more than one checkout on a machine."],
  ["existing", "A member’s existing checkout", "On a personal computer, the team works in the checkout its owner already has. Nothing is cloned.", "For a member’s own large checkout. Gremlet never resets the owner’s uncommitted work."],
];
