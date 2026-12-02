// Sample data: "Gremlet builds Gremlet". Two projects. Gremlet has a repository and three teams: management on
// Claude Code, development on oh-my-pi and Codex CLI. Launch has no repository and one writing team. Every team
// belongs to exactly one project. Three people, two laptops and a server. Fixed "now": Tue 1 Dec, 14:06.
var DATA = {
  org: { name: "Gremlet HQ" },
  me: "mira",
  // A person can re-roll a gremlin; these are the looks this company settled on.
  hues: { Sprocket: "amber", Brass: "rust", Tock: "teal", Pip: "rose", Rivet: "lime", Gasket: "moss", Fizz: "violet", Snag: "sky", Cog: "indigo", Nib: "teal", Mote: "amber", Gremlet: "lime", Quill: "rose", Blot: "sky", Tack: "moss" },
  people: {
    mira: { name: "Mira Kovač", initials: "MK", role: "Owner", they: "she" },
    tomas: { name: "Tomás Herrera", initials: "TH", role: "Admin" },
    wen: { name: "Wen Liu", initials: "WL", role: "Member", they: "she" },
  },
  teams: {
    mgmt: {
      id: "mgmt", project: "GRM", parent: null, template: "Product organization", name: "Management",
      // Staffing: Management gives each issue to a free team of its subtree, or hires another from a template, inside ranges a person set.
      staffing: { mode: "auto", runAs: "Claude Code · pool servers", idle: "a day", counts: { onDemand: 1, onDemandMax: 3, hires: 2, hiresMax: 5, level: 1, levelMax: 3 }, ranges: [
        { tpl: "dev", name: "Development", project: "GRM", min: 2, max: 3, now: 3 },
        { tpl: "writing", name: "Writing", project: "LCH", min: 1, max: 2, now: 1 }] }, purpose: "Plans the work, breaks it into issues, and reviews what comes back.",
      harness: "Claude Code", harnessVersion: "2.1.332", disciplines: ["management"], lead: "Sprocket", worker: "atlas",
      responsible: "mira", reportsTo: "Mira Kovač", state: "waiting", line: "Waiting on Core team · GRM-142", issue: "GRM-120", ago: "6m",
      roster: [
        { handle: "lead", name: "Sprocket", role: "Team lead", model: "Opus 5.5", effort: "high", tags: ["management"] },
        { handle: "ceo", name: "Brass", role: "CEO", model: "Opus 5.5", effort: "high", tags: ["management"] },
        { handle: "cto", name: "Tock", role: "CTO", model: "Opus 5.5", effort: "high", tags: ["management", "engineering"] },
        { handle: "coo", name: "Pip", role: "COO", model: "Sonnet 5.5", effort: "medium", tags: ["management", "operations"] },
      ],
      budget: { label: "Run time this week", used: 6.4, limit: 12, unit: "h" },
      account: { worker: "atlas", label: "Claude Max", kind: "subscription", window: "5-hour window", used: 38, resets: "16:40", seen: "14:02" },
    },
    core: {
      id: "core", project: "GRM", parent: "mgmt", template: "Development", name: "Core team", purpose: "Builds the platform and the worker in Rust.",
      harness: "oh-my-pi", harnessVersion: "0.74.2", disciplines: ["engineering"], lead: "Rivet", worker: "mira-mbp",
      responsible: "mira", reportsTo: "Management", state: "working", line: "Fizz is running tests", issue: "GRM-142", ago: "4m",
      roster: [
        { handle: "lead", name: "Rivet", role: "Team lead", model: "Opus 5.5", effort: "high", tags: ["engineering"] },
        { handle: "eng-manager", name: "Gasket", role: "Engineering manager", model: "Opus 5.5", effort: "medium", tags: ["engineering", "management"] },
        { handle: "developer", name: "Fizz", role: "Developer", model: "Sonnet 5.5", effort: "high", tags: ["engineering"] },
        { handle: "qa", name: "Snag", role: "QA", model: "Sonnet 5.5", effort: "medium", tags: ["qa"] },
      ],
      budget: { label: "Run time this week", used: 16.1, limit: 20, unit: "h" },
      account: { worker: "mira-mbp", label: "Claude Max", kind: "subscription", risk: true, window: "5-hour window", used: 62, resets: "16:40", seen: "14:05" },
    },
    web: {
      id: "web", project: "GRM", parent: "mgmt", template: "Development", name: "Web team", purpose: "Builds the web app, the PWA, and the desktop shell.",
      harness: "Codex CLI", harnessVersion: "0.98.0", disciplines: ["engineering", "design"], lead: "Cog", worker: "tomas-mbp",
      responsible: "tomas", reportsTo: "Management", state: "limit", line: "Waiting on a limit · resets 14:20", issue: "GRM-138", ago: "22m",
      roster: [
        { handle: "lead", name: "Cog", role: "Team lead", model: "GPT-6.2 Sol", effort: "high", tags: ["engineering"] },
        { handle: "developer", name: "Nib", role: "Developer", model: "GPT-6.2 Sol", effort: "medium", tags: ["engineering", "design"] },
        { handle: "qa", name: "Mote", role: "QA", model: "GPT-6.1 Terra", effort: "medium", tags: ["qa"] },
      ],
      budget: { label: "Run time this week", used: 9.2, limit: 15, unit: "h" },
      account: { worker: "tomas-mbp", label: "ChatGPT Pro", kind: "subscription", window: "5-hour window", used: 100, resets: "14:20", seen: "13:44" },
    },
    core2: {
      id: "core2", project: "GRM", parent: "mgmt", template: "Development", name: "Core team 2", purpose: "A second development team, hired by Management to work in parallel.",
      onDemand: { by: "Sprocket", byTeam: "mgmt", forIssue: "GRM-144", ago: "12 minutes ago" },
      harness: "Claude Code", harnessVersion: "2.1.332", disciplines: ["engineering"], lead: "Latch", worker: "atlas",
      responsible: "mira", reportsTo: "Management", state: "working", line: "Wick is reading the code", issue: "GRM-144", ago: "2m",
      roster: [
        { handle: "lead", name: "Latch", role: "Team lead", model: "Opus 5.5", effort: "high", tags: ["engineering"] },
        { handle: "eng-manager", name: "Shim", role: "Engineering manager", model: "Opus 5.5", effort: "medium", tags: ["engineering", "management"] },
        { handle: "developer", name: "Wick", role: "Developer", model: "Sonnet 5.5", effort: "high", tags: ["engineering"] },
        { handle: "qa", name: "Ember", role: "QA", model: "Sonnet 5.5", effort: "medium", tags: ["qa"] },
      ],
      budget: { label: "Run time this week", used: 0.2, limit: 8, unit: "h" },
      account: { worker: "atlas", label: "Claude Max", kind: "subscription", window: "5-hour window", used: 38, resets: "16:40", seen: "14:02" },
    },
    launch: {
      id: "launch", project: "LCH", ownProject: true, parent: "mgmt", template: "Writing", name: "Launch team", purpose: "Writes the launch post, the pricing page, and the announcement.",
      harness: "Claude Code", harnessVersion: "2.1.332", disciplines: ["writing"], lead: "Quill", worker: "atlas",
      responsible: "mira", reportsTo: "Management", state: "needs", line: "Needs you · LCH-12", issue: "LCH-12", ago: "1h",
      roster: [
        { handle: "lead", name: "Quill", role: "Team lead", model: "Opus 5.5", effort: "high", tags: ["writing"] },
        { handle: "writer", name: "Blot", role: "Writer", model: "Sonnet 5.5", effort: "high", tags: ["writing"] },
        { handle: "editor", name: "Tack", role: "Editor", model: "Sonnet 5.5", effort: "medium", tags: ["writing", "qa"] },
      ],
      budget: { label: "Run time this week", used: 2.1, limit: 6, unit: "h" },
      account: { worker: "atlas", label: "Claude Max", kind: "subscription", window: "5-hour window", used: 38, resets: "16:40", seen: "14:02" },
    },
  },
  workers: {
    "mira-mbp": { name: "mira-mbp", kind: "Personal", owner: "mira", os: "macOS 26 · arm64", isolation: "Worktree", state: "online", pool: "laptops", workspaces: 2, cap: 3, cpu: 46, mem: 58, version: "0.3.1", desktop: true,
      // A worker has at most one login per harness (D67): the one at the harness's standard place for the worker's user (D70).
      // "found" is a login already on the computer that Gremlet does not use until its notice is read.
      // oh-my-pi keeps several providers' logins on one machine. One of them is the worker's oh-my-pi login at a time (D28, D67).
      harnesses: [{ name: "oh-my-pi", version: "0.74.2", login: { label: "Claude Max", provider: "Anthropic", others: [["xAI", "SuperGrok"]], state: "signed", used: 62, resets: "16:40", seen: "14:05" } }, { name: "Claude Code", version: "2.1.332", login: { label: "Claude Max", state: "found" } }] },
    "tomas-mbp": { name: "tomas-mbp", kind: "Personal", owner: "tomas", os: "macOS 26 · arm64", isolation: "Worktree", state: "online", pool: "laptops", workspaces: 1, cap: 2, cpu: 12, mem: 41, version: "0.3.1", desktop: true,
      harnesses: [{ name: "Codex CLI", version: "0.98.0", login: { label: "ChatGPT Pro", state: "limited", used: 100, resets: "14:20", seen: "13:44" } }] },
    atlas: { name: "atlas", kind: "Server", owner: null, os: "Ubuntu 26.04 · x64", isolation: "Containers", state: "online", pool: "servers", workspaces: 3, cap: 8, cpu: 21, mem: 33, version: "0.3.1",
      harnesses: [{ name: "Claude Code", version: "2.1.332", login: { label: "Claude Max", state: "signed", used: 38, resets: "16:40", seen: "14:02" } }, { name: "Codex CLI", version: "0.98.0", login: null }, { name: "oh-my-pi", version: "0.74.2", login: null }] },
  },
  projects: {
    GRM: { key: "GRM", name: "Gremlet", purpose: "The platform, the worker, and the clients.", repo: "gremlet/gremlet", pool: "laptops", open: 15, budget: "31.9 of 55 h", staffedBy: "mgmt",
      // Intake (D68): issues nobody assigns go to the first rule that matches, or to the intake team.
      intake: "mgmt", rules: [{ when: "Label <i>pwa</i> or <i>design</i>", to: "web" }, { when: "Label <i>worker</i>, or a label for <i>engineering</i>", to: "core" }],
      dismissed: [] },
    LCH: { key: "LCH", name: "Launch", purpose: "Everything written for the launch. No repository: its files live in the project Drive.", repo: null, pool: "servers", open: 5, budget: "2.1 of 6 h", staffedBy: "mgmt",
      dismissed: [{ name: "Docs team", lead: "Inkwell", template: "Writing", hired: "Thursday", when: "Friday", did: "LCH-3 and LCH-5" }] },
  },
  issues: [
    { key: "GRM-147", title: "Retry a checkout that a stale run holds", status: "todo", statusLabel: "Todo", team: null, project: "GRM", priority: "Medium", labels: ["bug"], by: "mira", updated: "just now", unrouted: true, run: "Not started" },
    { key: "GRM-142", title: "Worker pairing by short-lived code", status: "working", statusLabel: "In progress", team: "core", project: "GRM", priority: "High", labels: ["feature", "worker"], parent: "GRM-120", by: "Sprocket", updated: "now", run: "Run 3 live · Fizz is running tests" },
    { key: "GRM-120", title: "Pair laptops and a server", status: "waiting", statusLabel: "In progress", team: "mgmt", project: "GRM", priority: "High", labels: ["epic"], by: "mira", updated: "6m", run: "Waiting on GRM-142 and GRM-143" },
    { key: "GRM-138", title: "Inbox list with one-tap answers on the phone", status: "waiting", statusLabel: "In progress", team: "web", project: "GRM", priority: "High", labels: ["feature", "pwa"], by: "Sprocket", updated: "22m", run: "Waiting on a limit · tomas-mbp's ChatGPT Pro resets 14:20" },
    { key: "GRM-143", title: "Show the key fingerprint when a worker is confirmed", status: "queued", statusLabel: "Todo", team: "core", project: "GRM", priority: "Medium", labels: ["feature", "worker"], parent: "GRM-120", by: "Sprocket", updated: "31m", run: "Next in Core team's queue" },
    { key: "GRM-139", title: "Restore a Codex session after a move", status: "failed", statusLabel: "Blocked", team: "web", project: "GRM", priority: "Urgent", labels: ["bug"], by: "tomas", updated: "48m", run: "Run failed · harness exited with code 1" },
    { key: "GRM-141", title: "Budget bar on the team page", status: "review", statusLabel: "In review", team: "web", project: "GRM", priority: "Medium", labels: ["feature"], by: "Sprocket", updated: "1h", run: "Waiting on review of gremlet#30" },
    { key: "LCH-12", title: "Launch post: why a company of gremlins", status: "needs", statusLabel: "Needs you", team: "launch", project: "LCH", priority: "Medium", labels: ["writing"], by: "mira", updated: "1h", run: "Needs you · review the draft" },
    { key: "GRM-144", title: "Sign-in terminal closes when the harness exits", status: "working", statusLabel: "In progress", team: "core2", project: "GRM", priority: "Medium", labels: ["feature"], by: "Sprocket", updated: "2m", run: "Run 1 live · Wick is reading the code" },
    { key: "GRM-137", title: "Change feed over server-sent events", status: "done", statusLabel: "Done", team: "core", project: "GRM", priority: "High", labels: ["feature"], by: "Sprocket", updated: "3h", run: "Finished · gremlet#28 merged" },
    { key: "LCH-9", title: "Pricing page copy for the hosted waitlist, three variants with a short and a long headline each", status: "backlog", statusLabel: "Backlog", team: null, project: "LCH", priority: "Low", labels: ["writing"], by: "wen", updated: "1d", run: "Not assigned" },
    { key: "GRM-131", title: "Team memory: list, read, write, delete", status: "done", statusLabel: "Done", team: "core", project: "GRM", priority: "Medium", labels: ["feature", "context"], by: "Sprocket", updated: "1d", run: "Finished · gremlet#24 merged" },
    { key: "GRM-140", title: "Explain pairing codes on the worker setup page", status: "queued", statusLabel: "Todo", team: "web", project: "GRM", priority: "Low", labels: ["worker", "docs"], by: "wen", updated: "9m", run: "Queued for Web team · routed by Management" },
    { key: "GRM-145", title: "Move a team to another worker", status: "paused", statusLabel: "Todo", team: "web", project: "GRM", priority: "Medium", labels: ["feature"], by: "Sprocket", updated: "2d", run: "Paused by Tomás" },
  ],
  inbox: [
    { id: "n1", kind: "approval", risk: "irreversible", team: "core", verb: "asks to merge", title: "Merge gremlet#31 into master", issue: "GRM-142", ago: "2m",
      facts: [["Change", "+412 −38 in 9 files"], ["Checks", "5 of 5 passed"], ["Reviewed by", "Management · approved"]], confirm: "Merge into master" },
    { id: "n2", kind: "question", team: "mgmt", verb: "asks", title: "Which pool should the teams I hire on demand run on?", issue: "GRM-120", ago: "11m",
      options: [["Servers", "atlas · containers · 4 of 8 slots free"], ["Laptops", "tomas-mbp · worktree · only while it is awake"], ["Ask me each time", "Every on-demand hire waits for your answer"]] },
    { id: "n3", kind: "review", team: "launch", verb: "submitted for review", title: "Launch post, second draft", issue: "LCH-12", ago: "1h",
      facts: [["Document", "launch/post.md · 1,240 words"], ["Changed", "Opening rewritten, pricing removed"]] },
    { id: "n4", kind: "limit", team: "core", verb: "will wait at", title: "mira-mbp's Claude Max is at 62% of its window, 2h 34m to reset", issue: "GRM-142", ago: "now", fyi: true },
    { id: "n5", kind: "signin", team: "web", verb: "cannot move to atlas until", title: "atlas has a credential for Codex CLI", issue: "GRM-145", ago: "2d",
      facts: [["Why", "atlas is not signed in to Codex CLI, and Gremlet HQ has no OpenAI key"], ["Either", "Sign atlas in, or set the organization's key"], ["Who", "Owners and admins: atlas is a shared worker"]] },
    { id: "n6", kind: "failed", team: "web", verb: "run failed on", title: "Restore a Codex session after a move", issue: "GRM-139", ago: "48m", who: "tomas",
      facts: [["Error", "Codex CLI exited with code 1 after 14s"], ["Tried", "2 of 2 attempts"]] },
    { id: "n7", kind: "hire", risk: "external", team: "mgmt", verb: "asks to hire past the limit", title: "Hire “Web team 2” into Gremlet as a 4th development team", issue: "GRM-120", ago: "3h",
      facts: [["Why", "GRM-138 and GRM-139 wait on Web team; Core team and Core team 2 are busy"], ["Limit", "Management has 3 of 3 development teams. You set the range."], ["Team", "Development template: lead, engineering manager, developer, QA"], ["Runs on", "Claude Code on atlas, in containers · 4 of 8 slots free"], ["Pays", "Mira: she is responsible for GRM-120, where this work comes from. Runs use atlas's Claude Max"], ["Budget", "10 h a week, inside Gremlet's 55 h (31.9 used)"], ["Afterwards", "Dismissed after a day with no open issue. The range stays 3."]], confirm: "Hire as a 4th team" },
    // Asks as the platform has them: a manual step with its command, a secret, a harness prompt the worker's rules did not
    // cover (an approval that reads as what the agent tried), and an ask only another member can answer.
    { id: "a1", kind: "step", team: "mgmt", verb: "asks for a step by hand", title: "Pair atlas-2 from the machine itself", issue: "GRM-120", ago: "26m",
      prompt: "atlas-2 has the worker installed and is not paired. Only someone at that machine can run this and read the code it prints.", command: "gremlet worker pair" },
    { id: "a2", kind: "secret", team: "launch", verb: "asks for a secret", title: "A token to publish the post to the blog", issue: "LCH-12", ago: "52m", secret: "BLOG_API_TOKEN",
      prompt: "The blog takes posts through its API. A token that may create drafts is enough." },
    { id: "a3", kind: "approval", team: "core2", verb: "needs an approval", title: "Wick tried to fetch a page from docs.rs", issue: "GRM-144", ago: "4m",
      facts: [["Tool", "WebFetch"], ["Address", "https://docs.rs/portable-pty/latest/portable_pty/"], ["Why it waits", "atlas's rules for Claude Code do not cover this tool, so a person decides."], ["If you approve", "Wick may make this exact call once, the next time it tries. Any other call asks again."], ["Expires", "On 8 Dec, in 7 days. After that the call never runs."]] },
    { id: "a4", kind: "step", team: "web", verb: "asks for a step by hand", title: "Look at the budget bar on a real phone", issue: "GRM-141", ago: "1h", who: "tomas",
      prompt: "The bar wraps at 320 px in the emulator. Someone should look at it on a phone before gremlet#30 merges." },
  ],
  updates: [
    { id: "u0", team: "mgmt", text: "hired Core team 2 for GRM-144", sub: "On demand, from the Development template · 3 of 3 development teams under Management", ago: "12m" },
    { id: "u1", team: "core", text: "finished GRM-137", sub: "gremlet#28 merged by Tomás", ago: "3h" },
    { id: "u2", team: "web", text: "mentioned you on GRM-141", sub: "“Mira, the bar turns amber at 80%. Is that the threshold you meant?”", ago: "1h" },
    { id: "u3", team: "mgmt", text: "created 3 issues under GRM-120", sub: "GRM-142, GRM-143, GRM-144 for Core team", ago: "5h" },
  ],
};
// Templates belong to the organization. A template is one team, or a tree: a team with child templates taken by
// reference, each with a range (how many stand from the start, how many the managing team may hire on demand).
DATA.templates = [
  { id: "org", name: "Product organization", builtin: true, lead: "Sprocket", roles: "A management team with development and writing teams under it", desc: "Management gives work to its teams and hires more of them on demand, inside the ranges.", root: "mgmt", children: [{ tpl: "dev", min: 1, max: 3 }, { tpl: "writing", min: 0, max: 1 }] },
  { id: "mgmt", name: "Management", builtin: true, lead: "Sprocket", roles: "Lead, CEO, CTO, COO", desc: "Breaks goals into issues for the project's other teams and reviews what comes back." },
  { id: "dev", name: "Development", builtin: true, lead: "Rivet", roles: "Lead, engineering manager, developer, QA", desc: "Works in a checkout of the project's repository and opens pull requests." },
  { id: "writing", name: "Writing", builtin: false, lead: "Quill", roles: "Lead, writer, editor", desc: "Drafts, edits, and checks documents. Saved from Launch team by Mira." },
];
function template(id) { return DATA.templates.filter(function (x) { return x.id === id; })[0]; }
function team(id) { return DATA.teams[id]; }
function kids(id) { return Object.keys(DATA.teams).filter(function (k) { return DATA.teams[k].parent === id; }); }
function orgRoots() { return Object.keys(DATA.teams).filter(function (k) { return !DATA.teams[k].parent; }); }
// A project's teams in reporting order: each team is followed by the teams of the same project that report to it.
function projectTree(key) {
  var ids = projectTeams(key), out = [];
  var walk = function (id, depth) { out.push([id, depth]); kids(id).filter(function (k) { return ids.indexOf(k) >= 0; }).forEach(function (k) { walk(k, depth + 1); }); };
  ids.filter(function (id) { var p = DATA.teams[id].parent; return !p || ids.indexOf(p) < 0; }).forEach(function (id) { walk(id, 0); });
  return out;
}
function projectTeams(key) { return Object.keys(DATA.teams).filter(function (id) { return DATA.teams[id].project === key; }); }
function templateUses(name) { return Object.keys(DATA.teams).filter(function (id) { return DATA.teams[id].template === name || (name === "Management" && DATA.teams[id].template === "Product organization"); }); }
function person(id) { return DATA.people[id]; }
function issueByKey(key) { return DATA.issues.filter(function (i) { return i.key === key; })[0]; }
