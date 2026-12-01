// The Drive: versioned files outside git, one Drive for the organization, each project, each team and each member.
// One screen with three parts: which Drive, a folder, a file. The platform has no folder objects: a folder is a
// prefix of paths, made here from the listing. Sizes are counted in units of 1024 and written KB and MB.
// A file: its path, size, current version, who wrote that version (a person, or [team, run, issue]), when, its
// media type when it is not text, and when it was deleted.
var DRV_FILES = {
  organization: [
    ["brand/logo.png", "184 KB", 2, "mira", "24 Nov", "image/png"],
    ["brand/voice.md", "2.6 KB", 1, "tomas", "20 Nov"],
    ["handbook/glossary.md", "3.1 KB", 2, "tomas", "Fri 15:12"],
    ["handbook/how-we-work.md", "5.4 KB", 3, "mira", "Thu 11:40"],
    ["quarter-goals.md", "1.8 KB", 4, "mira", "Mon 09:30"],
  ],
  "project/GRM": [
    ["decisions.md", "3.4 KB", 7, "mira", "Mon 10:12"],
    ["reports/costs.csv", "612 B", 2, ["core", 2, "GRM-142"], "Fri 16:40"],
    ["reports/old-plan.md", "1.9 KB", 3, "tomas", "27 Nov", "", "Mon 12:00"],
    ["reports/pairing-notes.md", "1.2 KB", 1, "mira", "Fri 11:05"],
    ["reports/plan.md", "2.1 KB", 5, ["core", 3, "GRM-142"], "Mon 17:43"],
    ["research/benchmarks/pty-throughput.csv", "4.0 KB", 1, ["core", 1, "GRM-139"], "26 Nov"],
    ["research/harness-sessions.md", "8.7 KB", 4, ["mgmt", 5, "GRM-120"], "Sat 13:20"],
    ["research/session-dump.log", "1.8 MB", 1, ["core", 2, "GRM-139"], "27 Nov"],
  ],
  "project/LCH": [
    ["launch-post/draft-2.md", "6.2 KB", 6, ["launch", 4, "LCH-12"], "Mon 16:05"],
    ["launch-post/outline.md", "1.1 KB", 2, "wen", "Thu 09:48"],
  ],
  "team/core": [
    ["checklists/release.md", "1.4 KB", 1, "mira", "25 Nov"],
    ["notes/flaky-tests.md", "0.9 KB", 2, ["core", 1, "GRM-139"], "26 Nov"],
    ["notes/handoff.md", "2.8 KB", 9, ["core", 3, "GRM-142"], "Mon 17:43"],
  ],
  member: [
    ["drafts/reply-to-investor.md", "1.6 KB", 3, "mira", "Sat 18:20"],
    ["notes/standup.md", "0.7 KB", 12, "mira", "09:02"],
    ["preferences.md", "0.5 KB", 2, "mira", "22 Nov"],
  ],
};
var DRV_TEXT = {
  "reports/plan.md": "# Pairing: the plan\n\nWorkers join by a short-lived code. This is what Core team builds on GRM-142, and in what order.\n\n## Order of work\n\n1. The code: ten minutes, one confirmation.\n2. The key fingerprint in the confirmation dialog.\n3. Refusals as typed errors, so the worker can ask again.\n\n## Open\n\n- Whether a code can be cancelled from the Workers page.\n\n![The pairing flow](pairing-flow.png)",
  "reports/costs.csv": "week,team,run_time_h,tokens,estimated_usd\n2026-W48,Core team,16.1,1900000,38.20\n2026-W48,Web team,9.4,1100000,16.40\n2026-W48,Management,6.4,412000,7.90",
};
// The versions of reports/plan.md, newest first: the version, who wrote it, when, its size, the version a restore copied.
var DRV_HIST = [[5, ["core", 3, "GRM-142"], "Mon 17:43", "2.1 KB"], [4, "mira", "Mon 14:02", "1.4 KB", 2], [3, ["core", 2, "GRM-142"], "Fri 16:40", "1.9 KB"], [2, "mira", "Fri 16:10", "1.4 KB"], [1, "mira", "Thu 10:00", "0.9 KB"]];
// What the platform said when it refused a write for the quota. It is shown as it was sent, never read for its figures.
var DRV_FULL_SAID = "the organization's Drives hold 511.2 of their 512 MiB in the versions they keep, and this version needs 3.0 MiB; ask the operator to raise GREMLET_DRIVE_QUOTA_MIB";
var DRV_RESERVED = { rules: "Rules", skills: "Skills", memory: "Memory" };

function drvKeyOf(a) {
  var k = a[0] === "project" || a[0] === "team" ? a[0] + "/" + (a[1] || "") : a[0] || "";
  if (k === "organization" || k === "member" || (a[0] === "project" && DATA.projects[a[1]]) || (a[0] === "team" && team(a[1]))) return k;
  return "";
}
function drvOf(key) {
  var s = key.split("/"), org = esc(DATA.org.name), n;
  if (s[0] === "project") {
    n = esc(DATA.projects[s[1]].name);
    return { key: key, name: DATA.projects[s[1]].name, poss: n + "’s", chip: "Project Drive", can: true, who: "Everyone who sees " + n + " reads and writes it. So do the leads of its teams.", ws: n + "’s teams see it at <code>drive/project/</code>.", ctx: href("project/" + s[1] + "/context"), read: n + "’s teams can read it" };
  }
  if (s[0] === "team") {
    n = esc(team(s[1]).name);
    return { key: key, name: team(s[1]).name, poss: n + "’s", chip: "Team Drive", can: true, who: "Everyone who sees " + n + " reads and writes it. So does " + esc(team(s[1]).lead) + ", its lead.", ws: n + " sees it at <code>drive/team/</code>.", ctx: href("team/" + s[1] + "/context"), read: n + " can read it" };
  }
  if (s[0] === "member") {
    return { key: key, name: "Mine", poss: "your", chip: "Your Drive", can: true, mine: true, who: "Only you read and write it; owners and admins do not. <b>A team working on an issue you are responsible for can read it</b>, and what it reads can show in the run’s transcript to everyone who sees that issue.", ws: "Such a team sees it at <code>drive/member/</code> and cannot change it.", ctx: "", read: "a team working on an issue you are responsible for can read it" };
  }
  return { key: "organization", name: DATA.org.name, poss: org + "’s", chip: "Organization Drive", can: !isMember(), who: "Everyone in " + org + " reads it. Owners and admins write" + (isMember() ? ", so you read here and change nothing." : "."), ws: "Every team sees it at <code>drive/organization/</code> and cannot change it.", ctx: href("settings/rules"), read: "every team can read it" };
}
// A link inside the Drive. What the session knows stays in the address: the role, a full Drive, the replaced version.
function drvRef(key, extra) {
  var q = {}, keep = { full: 1, meter: 1, replaced: 1 };
  if (state.q.as) q.as = state.q.as;
  if (keep[state.q.drv]) q.drv = state.q.drv;
  Object.keys(extra || {}).forEach(function (k) { if (extra[k]) q[k] = extra[k]; else delete q[k]; });
  return href("drive" + (key ? "/" + key : ""), q);
}
Actions["drv-go"] = function (h) { location.hash = h; return false; };
function drvFile(key, path) { return (DRV_FILES[key] || []).filter(function (f) { return f[0] === path; })[0]; }
function drvName(path) { return path.slice(path.lastIndexOf("/") + 1); }
function drvDir(path) { return path.slice(0, path.lastIndexOf("/") + 1); }
function drvBy(by) { return typeof by === "string" ? esc(person(by).name) : esc(team(by[0]).lead) + " of " + esc(team(by[0]).name); }
function drvAv(by) { return typeof by === "string" ? personAv(by, 18) : teamAv(by[0], 18); }
function drvRun(by, link) {
  if (typeof by === "string") return "";
  var t = "run " + by[1] + " on " + by[2];
  return link ? '<a class="link" href="' + href("issue/" + by[2]) + '">' + t + "</a>" : t;
}
function drvFullKnown() { return state.q.drv === "full" || state.q.drv === "meter"; }
function drvReplaced(path) { return state.q.drv === "replaced" && path === "reports/plan.md"; }

// ---- which Drive: the organization's, each project with its teams under it, then the member's own ----
function DrvNav(key) {
  var a = function (k, ic, label, nested) { return '<a class="nav' + (nested ? " nested" : "") + '" href="' + drvRef(k) + '"' + (key === k ? ' aria-current="page"' : "") + ">" + ic + '<span class="trunc">' + esc(label) + "</span></a>"; };
  return '<nav class="setnav drv-nav" aria-label="Drives"><p class="drv-lead only-phone">Files kept outside git, with every version of them. One Drive for the organization, one for each project and each team, and one that is yours.</p>' +
    a("organization", icon("teams"), DATA.org.name) + '<div class="sb-h">Projects and their teams</div>' +
    Object.keys(DATA.projects).map(function (k) {
      return a("project/" + k, icon(DATA.projects[k].repo ? "branch" : "folder"), DATA.projects[k].name) + projectTree(k).map(function (x) { return a("team/" + x[0], teamAv(x[0], 18), team(x[0]).name, true); }).join("");
    }).join("") + '<div class="sb-h">You</div>' + a("member", icon("user"), "Mine") + "</nav>";
}

// ---- a Drive: what it is and who reads it, the folder, its rows ----
function DrvHead(d) {
  return '<div class="drv-head"><div class="row" style="gap:8px;flex-wrap:wrap"><h2 class="h2">' + esc(d.name) + '</h2><span class="chip line">' + d.chip + "</span></div>" +
    '<p class="drv-who' + (d.mine ? " mine" : "") + '">' + (d.mine ? icon("eye", "sm") : "") + "<span>" + d.who + '</span></p><p class="drv-who muted"><span>' + d.ws + "</span></p></div>";
}
function DrvFull() {
  var org = esc(DATA.org.name);
  if (state.q.drv === "meter") return '<div class="callout bad" role="status">' + icon("alert") + '<div class="col" style="gap:8px"><span><b>Drive is full.</b> ' + org + "’s Drives hold 511.2 of their 512 MB in the versions they keep. Nothing more fits until the operator of this instance raises the quota. Deleting a file frees nothing, because its versions stay restorable.</span>" +
    '<span class="meter bad" role="img" aria-label="511.2 of 512 MB used"><i style="width:100%"></i></span></div></div>';
  return '<div class="callout bad" role="status">' + icon("alert") + '<div class="col" style="gap:6px"><span><b>Drive is full.</b> A write to ' + org + "’s Drives was refused at 14:02. Nothing more fits until the operator of this instance raises the quota. Deleting a file frees nothing, because its versions stay restorable.</span>" +
    '<span class="drv-said">' + esc(DRV_FULL_SAID) + "</span></div></div>";
}
function DrvCrumbs(key, d, dir, file) {
  var segs = dir.split("/").filter(Boolean), path = "", del = state.q.del, many = segs.length > 1 || (file && segs.length > 0);
  var here = !segs.length && !file;
  return '<nav class="drv-crumbs" aria-label="Where this is">' + (here ? "<b>" + esc(d.name) + "</b>" : '<a class="link" href="' + drvRef(key, { del: del }) + '">' + esc(d.name) + "</a>") + '<span class="sl">/</span>' +
    (many ? '<span class="only-phone">…</span><span class="sl only-phone">/</span>' : "") +
    segs.map(function (s, i) {
      path += s + "/";
      var last = i === segs.length - 1, hide = many && !(last && !file) ? " only-desk" : "";
      return (last && !file ? "<b>" + esc(s) + "</b>" : '<a class="link' + hide + '" href="' + drvRef(key, { dir: path, del: del }) + '">' + esc(s) + "</a>") + '<span class="sl' + hide + '">/</span>';
    }).join("") + (file ? "<b>" + esc(file) + "</b>" : "") + "</nav>";
}
function DrvTools(key, d, dir) {
  var del = !!state.q.del;
  var offline = state.scenario === "offline";
  return '<div class="drv-tools">' + DrvCrumbs(key, d, dir) +
    '<button class="ntf-only drv-del" role="switch" aria-checked="' + del + '"' + act("drv-go", drvRef(key, { dir: dir, del: del ? "" : "1" })) + '><span class="switch" aria-hidden="true" aria-checked="' + del + '"></span>Show deleted</button>' +
    (d.can ? '<span class="row drv-btns">' + (offline ? '<button class="btn btn-outline btn-sm" disabled>' + icon("plus", "sm") + 'New file</button><button class="btn btn-ghost btn-sm" disabled>' + icon("attach", "sm") + 'Upload</button><span class="muted" style="font-size:12.5px">Not while you are offline.</span>' :
      '<a class="btn btn-outline btn-sm" href="' + drvRef(key, { dir: dir, ed: "new" }) + '">' + icon("plus", "sm") + 'New file</a><a class="btn btn-ghost btn-sm" href="' + drvRef(key, { dir: dir, ed: "upload" }) + '">' + icon("attach", "sm") + "Upload</a>") + "</span>" : "") + "</div>";
}
function DrvRows(key, d, dir) {
  var del = !!state.q.del, folders = {}, order = [], files = [];
  (DRV_FILES[key] || []).forEach(function (f) {
    if (f[0].indexOf(dir) !== 0 || (f[6] && !del)) return;
    var rest = f[0].slice(dir.length), i = rest.indexOf("/");
    if (i < 0) { files.push(f); return; }
    var n = rest.slice(0, i);
    if (!folders[n]) { folders[n] = 0; order.push(n); }
    folders[n]++;
  });
  var reserved = dir ? "" : '<div class="block drv-kept"><div class="block-h"><h3>Kept by Gremlet, not as files</h3></div><p class="drv-keptd">These three names are taken in every Drive: nothing can be written under them' + (d.ctx ? ". What they hold is under Context." : ".") + "</p>" + Object.keys(DRV_RESERVED).map(function (k) {
    var say = d.mine ? "" : k === "rules" ? d.poss + " rules. Each change is a version, and a team’s proposal waits for a person." :
      k === "skills" ? "Skills are not written through a Drive yet." :
      d.key.indexOf("team/") === 0 ? esc(d.name) + " writes its memory itself. You read and edit it there." : "What the teams remember at this level. A person can edit it there.";
    var inner = icon("lock") + '<span class="col"><span class="drv-n"><b>' + DRV_RESERVED[k] + '</b><span class="mono muted">' + k + "/</span></span>" + (say ? '<span class="d">' + say + "</span>" : "") + "</span>" + (d.ctx ? icon("right", "sm") : "<span></span>");
    return d.ctx ? '<a class="drv-row res" href="' + d.ctx + '">' + inner + "</a>" : '<div class="drv-row res">' + inner + "</div>";
  }).join("") + "</div>";
  var rows = order.map(function (n) {
    return '<a class="drv-row" href="' + drvRef(key, { dir: dir + n + "/", del: state.q.del }) + '">' + icon("folder") + '<span class="drv-n"><b class="trunc">' + esc(n) + '/</b></span><span class="drv-by">' + folders[n] + (folders[n] === 1 ? " file" : " files") + '</span><span class="drv-sz"></span><span class="drv-v"></span></a>';
  }).join("") + files.map(function (f) {
    var name = esc(drvName(f[0])), run = drvRun(f[3]);
    if (f[6]) return '<a class="drv-row gone" href="' + drvRef(key, { f: f[0], hist: "1" }) + '">' + icon("file") + '<span class="drv-n"><b class="trunc"><s>' + name + '</s></b></span><span class="drv-by"><span>Deleted ' + f[6] + ". Its " + f[2] + ' versions are kept.</span></span><span class="drv-sz"></span><span class="drv-v num">v' + f[2] + "</span></a>";
    return '<a class="drv-row" href="' + drvRef(key, { f: f[0] }) + '">' + icon("file") + '<span class="drv-n"><b class="trunc">' + name + "</b>" + (drvReplaced(f[0]) ? '<span class="chip line drv-mark">' + icon("alert", "sm") + "Replaced version 4</span>" : "") + '</span><span class="drv-by">' + drvAv(f[3]) + '<span class="trunc">' + drvBy(f[3]) + (run ? " · " + run : "") + "</span><time>" + f[4] + '</time></span><span class="drv-sz num">' + f[1] + '</span><span class="drv-v num">v' + f[2] + "</span></a>";
  }).join("");
  return { reserved: reserved, rows: rows, none: !order.length && !files.length };
}
function DrvFolder(key, d, dir) {
  var v = state.q.drv || "", say = function (ic, title, text, more) { return '<div class="empty">' + icon(ic) + "<h2>" + title + "</h2><p>" + text + "</p>" + (more || "") + "</div>"; };
  var head = dir ? "" : DrvHead(d), body;
  var cols = '<div class="drv-row drv-cols only-desk"><span></span><span>Name</span><span>Current version written by</span><span class="drv-sz">Size</span><span class="drv-v">Version</span></div>';
  var newBtn = d.can ? '<a class="btn btn-primary btn-sm" href="' + drvRef(key, { dir: dir, ed: "new" }) + '">New file</a>' : "";
  if (v === "loading") body = '<div class="block">' + [0, 1, 2, 3, 4].map(function (i) { return '<div class="drv-row"><span class="skel" style="width:16px;height:16px"></span><span class="skel" style="height:12px;width:' + (40 + i * 9) + '%"></span><span class="skel only-desk" style="height:12px;width:70%"></span><span></span><span></span></div>'; }).join("") + "</div>";
  else if (v === "error") body = say("alert", "The Drive could not be loaded", "Nothing in it changed.", '<button class="btn btn-outline btn-sm"' + act("toast", "Loading again") + ">Try again</button>");
  else {
    var r = v === "empty" ? { reserved: DrvRows("none", d, dir).reserved, rows: "", none: true } : DrvRows(key, d, dir);
    var none = r.none ? (dir ? say("folder", "Nothing at " + esc(dir), "No file of " + d.poss + " Drive has a path that begins with it.", '<a class="btn btn-outline btn-sm" href="' + drvRef(key) + '">Back to ' + esc(d.name) + "</a>") :
      say("folder", "Nothing in " + d.poss + " Drive yet", "A file written here keeps every version" + (d.mine ? ". A team working on an issue you are responsible for can read it." : ", and " + d.read + "."), newBtn)) : "";
    body = (drvFullKnown() ? DrvFull() : "") +
      (v === "many" ? '<div class="callout">' + icon("list") + "<span>The first 1,000 files are listed. Open a folder to see the rest of it.</span></div>" : "") +
      DrvTools(key, d, dir) + (r.rows ? '<div class="block drv-list">' + cols + r.rows + "</div>" : "") + none + r.reserved;
  }
  return '<div class="drv-col"><div class="drv-in">' + head + body + "</div></div>";
}

// ---- a file: its text, an earlier version, what it is when it is not text ----
function drvMd(src) {
  // Markdown only: headings, paragraphs, lists. A picture is a frame with its name; HTML in the text stays text.
  var out = "", list = "";
  var shut = function () { if (list) { out += "</" + list + ">"; list = ""; } };
  src.split("\n").forEach(function (l) {
    var m;
    if ((m = /^(#{1,3}) (.*)$/.exec(l))) { shut(); out += "<h" + (m[1].length + 1) + ">" + esc(m[2]) + "</h" + (m[1].length + 1) + ">"; }
    else if ((m = /^(\d+\.|-) (.*)$/.exec(l))) { var t = m[1] === "-" ? "ul" : "ol"; if (list !== t) { shut(); out += "<" + t + ">"; list = t; } out += "<li>" + esc(m[2]) + "</li>"; }
    else if ((m = /^!\[(.*)\]\((.*)\)$/.exec(l))) { shut(); out += '<div class="doc-img">' + icon("file", "sm") + "<span>Image: " + esc(m[2]) + ", not shown</span></div>"; }
    else if (l) { shut(); out += "<p>" + esc(l) + "</p>"; }
  });
  shut();
  return '<div class="prose">' + out + "</div>";
}
function drvText(path, f) {
  return DRV_TEXT[path] || "# " + drvName(path).replace(/\.md$/, "").replace(/-/g, " ") + "\n\nThis file is at version " + f[2] + ". Every earlier version is kept and can be read or restored from History.";
}
function drvNote(cls, ic, text, btns) { return '<div class="drv-note' + (cls ? " " + cls : "") + '">' + icon(ic) + "<span>" + text + "</span>" + (btns ? '<span class="row drv-nb">' + btns + "</span>" : "") + "</div>"; }
function drvReplacedSay() { return "<b>Version 5 replaced version 4.</b> Run 3 started from version 3; Mira Kovač wrote version 4 at 14:02 while it was going, and the run’s file took its place when the run ended. Version 4 is kept."; }
function DrvFileView(key, d, path) {
  var f = drvFile(key, path), v = state.q.drv || "", ver = parseInt(state.q.v, 10) || 0, src = state.q.dview === "source", name = drvName(path), dir = drvDir(path);
  var say = function (ic, title, text, more) { return '<div class="empty">' + icon(ic) + "<h2>" + title + "</h2><p>" + text + "</p>" + (more || "") + "</div>"; };
  var crumbs = '<div class="drv-tools only-desk">' + DrvCrumbs(key, d, dir, name) + "</div>";
  var back = '<a class="btn btn-outline btn-sm" href="' + drvRef(key, { dir: dir }) + '">Open ' + esc(dir || d.name) + "</a>";
  if (v === "loading") return '<div class="drv-col"><div class="drv-in">' + crumbs + '<div class="skel" style="height:22px;width:45%"></div><div class="skel" style="height:12px;width:70%"></div><div class="skel" style="height:160px"></div></div></div>';
  if (v === "error") return '<div class="drv-col"><div class="drv-in">' + crumbs + say("alert", "The file could not be loaded", "Nothing in it changed.", '<button class="btn btn-outline btn-sm"' + act("toast", "Loading again") + ">Try again</button>") + "</div></div>";
  if (!f || v === "nofile") return '<div class="drv-col"><div class="drv-in">' + crumbs + say("file", "No file at " + esc(path), "Nothing in " + d.poss + " Drive has this path. It may have been written under another name.", back) + "</div></div>";
  var md = /\.md$/.test(path), bin = !!f[5], large = v === "large" || f[1] === "1.8 MB", old = ver && ver < f[2] ? DRV_HIST.filter(function (h) { return h[0] === ver; })[0] : null;
  var can = d.can && !f[6], text = drvText(path, f), run = drvRun(f[3], true);
  var meta = old ? "Version " + old[0] + " of " + f[2] + " · " + old[3] : "Version " + f[2] + " · " + f[1] + " · " + drvBy(f[3]) + " wrote it" + (run ? " in " + run : "") + ", " + f[4];
  var seg = md && !large && !f[6] ? '<span class="seg" role="group" aria-label="How to read it">' + [["", "Document"], ["source", "Source"]].map(function (x) { return '<button aria-pressed="' + ((src ? "source" : "") === x[0]) + '"' + act("drv-go", drvRef(key, { f: path, v: state.q.v, dview: x[0], hist: state.q.hist })) + ">" + x[1] + "</button>"; }).join("") + "</span>" : "";
  var edit = can && !bin && !large ? (old ? '<button class="btn btn-outline btn-sm" disabled title="Go back to the current version to edit">' + icon("edit", "sm") + "Edit</button>" : '<a class="btn btn-outline btn-sm" href="' + drvRef(key, { f: path, ed: "edit" }) + '">' + icon("edit", "sm") + "Edit</a>") : "";
  var hist = '<a class="btn btn-ghost btn-sm" href="' + drvRef(key, { f: path, hist: "1" }) + '"' + (state.q.hist ? ' aria-current="true"' : "") + ">" + icon("history", "sm") + "History</a>";
  var more = can ? '<button class="btn btn-ghost btn-sm btn-icon" title="More"' + act("drv-menu", path) + ">" + icon("more") + '<span class="sr">More: replace with a file, delete</span></button>' : "";
  var dl = f[6] ? "" : '<button class="btn btn-ghost btn-sm"' + act("toast", "Downloads " + name) + ">" + icon("download", "sm") + "Download</button>";
  var head = '<div class="drv-fh"><div class="col" style="gap:3px"><h2 class="h2 drv-fname only-desk">' + (f[6] ? "<s>" + esc(name) + "</s>" : esc(name)) + '</h2><span class="muted drv-fmeta">' + meta + '</span></div><span class="row drv-acts only-desk">' + edit + hist + dl + more + "</span></div>";
  var notes = "", body;
  if (f[6]) notes += drvNote("", "history", "<b>Deleted " + f[6] + ".</b> Its " + f[2] + " versions are kept; restore one to bring the file back.", state.q.hist ? "" : '<a class="btn btn-outline btn-sm" href="' + drvRef(key, { f: path, hist: "1" }) + '">History</a>');
  if (old) notes += drvNote("", "history", "<b>Version " + old[0] + " of " + f[2] + "</b>, written by " + drvBy(old[1]) + " on " + old[2] + ".", (d.can ? '<button class="btn btn-outline btn-sm"' + act("toast", "Restored as version " + (f[2] + 1) + ".") + ">Restore as version " + (f[2] + 1) + "</button>" : "") + '<a class="btn btn-ghost btn-sm" href="' + drvRef(key, { f: path, hist: state.q.hist }) + '">Back to the current version</a>');
  if (v === "newer") notes += drvNote("", "bell", "<b>Rivet of Core team wrote version 6 just now</b>, in run 4 on GRM-142. This is still version 5.", '<button class="btn btn-outline btn-sm"' + act("toast", "Shows version 6") + ">Show version 6</button>");
  if (drvReplaced(path) && !old) notes += drvNote("warn", "alert", drvReplacedSay(), '<a class="btn btn-outline btn-sm" href="' + drvRef(key, { f: path, v: "4" }) + '">See version 4</a>' + (d.can ? '<button class="btn btn-ghost btn-sm"' + act("toast", "Restored version 4 as version 6.") + ">Restore version 4</button>" : ""));
  if (f[6]) body = "";
  else if (bin) body = say("file", "Not a text file", esc(f[5]) + ", " + f[1] + ". Download it to open it.", '<button class="btn btn-outline btn-sm"' + act("toast", "Downloads " + name) + ">Download</button>");
  else if (large) body = say("file", "Larger than 1 MB, so it is not shown here", "A team cannot read it with drive_read either: it reads it from its workspace.", '<button class="btn btn-outline btn-sm"' + act("toast", "Downloads " + name) + ">Download</button>");
  else if (md && !src) body = '<div class="doc-page drv-doc">' + drvMd(text) + "</div>";
  else body = '<div class="drv-text">' + esc(text) + "</div>";
  var col = '<div class="drv-col"><div class="drv-in">' + crumbs + head + (seg ? '<div class="row">' + seg + "</div>" : "") + notes + body + "</div></div>";
  return state.q.hist ? '<div class="drv-split" data-hist="1">' + col + DrvHistory(key, d, path, f) + "</div>" : col;
}
Actions["drv-menu"] = function (path, el) {
  openMenu(el, [{ act: "toast", arg: "Downloads " + drvName(path), label: "Download", icon: "download" }, { act: "drv-go", arg: drvRef(drvKeyOf(state.route.args), { f: path, ed: "upload" }), label: "Replace with a file", icon: "attach", sub: "It becomes the next version" }, "-", { act: "drv-delete", arg: path, label: "Delete", icon: "x", sub: "Its versions are kept" }]);
  return false;
};
Actions["drv-delete"] = function (path) {
  if (drvFullKnown()) { state.dialog = { name: "drive-delete", arg: path }; return; }
  var f = drvFile(drvKeyOf(state.route.args), path) || [path, "", 5];
  toast("Deleted. Its " + f[2] + " versions are kept.", function () { toast("Restored as version " + (f[2] + 1) + "."); });
};
Dialogs["drive-delete"] = function (arg) {
  var path = arg || "reports/plan.md";
  return '<div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="dd-h"><div class="dlg-h"><h2 id="dd-h">Delete ' + esc(path) + '?</h2></div><div class="dlg-b"><p><b style="font-weight:600">The Drive is full, so the file cannot be brought back until the operator of this instance raises the quota.</b> Bringing a file back keeps one more version, and nothing more fits.</p><p class="muted">Its 5 versions are kept and can still be read.</p></div>' +
    '<div class="dlg-f"><button class="btn btn-ghost" autofocus' + act("close-dialog", "force") + '>Cancel</button><span class="grow"></span><button class="btn btn-outline" style="color:var(--destructive)"' + act("save-done", "Deleted. Its 5 versions are kept.") + ">Delete</button></div></div>";
};
Dialogs["drive-leave"] = function () {
  return '<div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="dl-h"><div class="dlg-h"><h2 id="dl-h">Leave without saving?</h2></div><div class="dlg-b"><p>Your text is not kept.</p></div><div class="dlg-f"><button class="btn btn-ghost"' + act("save-done", "Left without saving") + '>Leave</button><span class="grow"></span><button class="btn btn-primary" autofocus' + act("close-dialog", "force") + ">Keep editing</button></div></div>";
};

// ---- history: every version, who wrote it, what it came from; restoring makes a new version ----
function DrvHistory(key, d, path, f) {
  var v = state.q.drv || "", plan = path === "reports/plan.md", cur = parseInt(state.q.v, 10) || 0;
  var rows = plan ? DRV_HIST : [];
  if (!plan) for (var n = f[2]; n >= 1 && n > f[2] - 5; n--) rows.push([n, n === f[2] ? f[3] : typeof f[3] === "string" ? f[3] : "mira", n === f[2] ? f[4] : (20 + n) + " Nov", f[1]]);
  var list = rows.map(function (h) {
    var top = h[0] === f[2], isCur = top && !f[6], run = drvRun(h[1], true), repl = top && drvReplaced(path);
    return '<div class="drv-hrow"' + (cur === h[0] || (!cur && isCur) ? ' aria-current="true"' : "") + '><div class="row"><b style="font-weight:600">Version ' + h[0] + "</b>" + (isCur ? '<span class="chip line">Current</span>' : "") + '<span class="grow"></span><span class="muted num" style="font-size:12.5px">' + h[3] + "</span></div>" +
      '<div class="drv-by wrap">' + drvAv(h[1]) + "<span>" + drvBy(h[1]) + (run ? " · " + run : "") + " · " + h[2] + "</span></div>" +
      (h[4] ? '<div class="drv-from">' + icon("history", "sm") + "Restored from version " + h[4] + "</div>" : "") +
      (repl ? '<div class="callout warn">' + icon("alert") + '<div class="col" style="gap:8px"><span>' + drvReplacedSay().replace("Version 5 replaced version 4.", "Replaced version 4.") + '</span><span class="row" style="flex-wrap:wrap"><a class="btn btn-outline btn-sm" href="' + drvRef(key, { f: path, v: "4", hist: "1" }) + '">See version 4</a>' + (d.can ? '<button class="btn btn-ghost btn-sm"' + act("toast", "Restored version 4 as version 6.") + ">Restore version 4</button>" : "") + "</span></div></div>" : "") +
      (isCur ? "" : '<div class="row"><a class="btn btn-outline btn-sm" href="' + drvRef(key, { f: path, v: String(h[0]), hist: "1" }) + '">View</a>' + (d.can ? '<button class="btn btn-ghost btn-sm"' + act("toast", "Restored as version " + (f[2] + 1) + ".") + ">Restore</button>" : "") + "</div>") + "</div>";
  }).join("");
  var top = (v === "nofit" ? '<div class="drv-hrow"><div class="callout bad" role="alert">' + icon("alert") + '<div class="col" style="gap:6px"><span><b>Version 2 could not be restored: the Drive is full.</b> A restore keeps one more version, and nothing more fits until the operator of this instance raises the quota.</span><span class="drv-said">' + esc(DRV_FULL_SAID.replace("3.0 MiB", "0.1 MiB")) + "</span></div></div></div>" : "") +
    (!d.can ? '<div class="drv-hrow"><span class="muted" style="font-size:12.5px">You can read every version. Restoring one is for whoever may write this Drive.</span></div>' : "");
  return '<aside class="drv-hist" aria-label="History of ' + esc(path) + '"><div class="drv-hh"><h3>History</h3><span class="muted trunc">' + esc(drvName(path)) + '</span><span class="grow"></span><a class="btn btn-ghost btn-icon btn-sm only-desk" href="' + drvRef(key, { f: path, v: state.q.v }) + '" aria-label="Close the history">' + icon("x") + "</a></div>" + top + list +
    (v === "older" ? '<div class="drv-hrow" style="align-items:center"><span class="muted" style="font-size:12.5px">The 50 newest versions are listed.</span><button class="btn btn-outline btn-sm"' + act("toast", "Loads the versions before these") + ">Show older versions</button></div>" : "") +
    '<p class="drv-hf">Restoring makes a new version with that content. Nothing is rewritten, so a restore is undone by restoring another.</p></aside>';
}

// ---- writing: editing a text file, a new file, a file from the device ----
function DrvForm(key, d, dir, path) {
  var mode = state.q.ed, v = state.q.drv || "", f = path ? drvFile(key, path) : null, org = esc(DATA.org.name), top = "", perr = "", terr = "", next = f ? f[2] + 1 : 1;
  var cancel = drvRef(key, path && mode !== "new" ? { f: path } : { dir: dir });
  var save = "Save as version " + next, off = false, val = "", pv = dir + "retro.md", pick = "";
  if (mode === "edit") val = drvText(path, f);
  if (mode === "new") val = "# Retro: pairing\n\nWhat went well, what did not, and what we change for the next issue.";
  if (v === "conflict") { top = drvNote("warn", "alert", "<b>Rivet of Core team wrote version 6 in run 4 while you were editing, at 14:31.</b> Your text is not saved yet.", '<button class="btn btn-outline btn-sm"' + act("toast", "Opens version 6 beside your text") + ">See version 6</button>"); save = "Save mine as version 7"; }
  if (v === "gone") top = drvNote("warn", "alert", "<b>" + esc(path) + " was deleted while you were editing.</b> Your text is not saved yet. Saving brings the file back with its history.");
  if (v === "nofit") top = '<div class="callout bad" role="alert">' + icon("alert") + '<div class="col" style="gap:6px"><span><b>Not saved: the Drive is full.</b> Your text is still here. Nothing more fits until the operator of this instance raises the quota. Deleting a file frees nothing, because its versions stay restorable.</span><span class="drv-said">' + esc(DRV_FULL_SAID) + "</span></div></div>";
  if (v === "readonly") { top = '<div class="callout bad" role="alert">' + icon("lock") + "<span><b>Only owners and admins change " + org + "’s Drive.</b> Your text is not saved. Copy it if you need it.</span></div>"; off = true; }
  if (v === "saving") { save = "Saving…"; off = true; }
  if (v === "badpath") { pv = dir + "/notes\\retro.md"; perr = "A path has 1 to 32 parts separated by /, no part named . or .., and no backslash."; off = true; }
  if (v === "reserved") { pv = "rules/review.md"; perr = "rules/ is kept by Gremlet. " + (d.ctx ? 'Change a rule under <a class="link" href="' + d.ctx + '">Context</a>.' : "A file cannot be written there."); off = true; }
  if (v === "exists") { pv = "reports/plan.md"; perr = 'reports/plan.md is already here. <a class="link" href="' + drvRef(key, { f: "reports/plan.md" }) + '">Open it to edit it.</a>'; off = true; }
  if (v === "zero") { val = ""; terr = "An empty file cannot be saved."; off = true; }
  if (mode === "upload") {
    var big = v === "big";
    save = path ? "Replace as version " + next : "Upload";
    pv = dir + "november-costs.csv";
    pick = '<div class="drv-pick">' + icon("file") + '<span class="col"><b style="font-weight:600;overflow-wrap:anywhere">' + (big ? "pairing-walkthrough.mov" : "november-costs.csv") + '</b><span class="muted" style="font-size:12.5px">' + (big ? "14 MB · video/quicktime" : "14 KB · text") + '</span></span><button class="btn btn-ghost btn-sm"' + act("toast", "Opens the device’s file picker") + ">Choose another</button></div>" +
      (big ? '<div class="err" role="alert">' + icon("alert", "sm") + "<span>A file holds up to 10 MB. This one is 14 MB.</span></div>" : "");
    if (big) { off = true; pv = dir + "pairing-walkthrough.mov"; }
  }
  var pathField = mode === "edit" || (mode === "upload" && path) ? "" : '<div class="col" style="gap:4px"><label for="drv-path" style="font-weight:500">Path in ' + d.poss + ' Drive</label><input id="drv-path" class="input mono" value="' + esc(pv) + '"' + (perr ? ' aria-invalid="true" aria-describedby="drv-perr"' : "") + ' autocomplete="off" spellcheck="false">' +
    (perr ? '<div class="err" id="drv-perr" role="alert">' + icon("alert", "sm") + "<span>" + perr + "</span></div>" : '<span class="muted" style="font-size:12.5px">Folders are made by the path. The file becomes version 1.</span>') + "</div>";
  var field = mode === "upload" ? pick : '<div class="col" style="gap:4px"><label for="drv-text" class="' + (mode === "new" ? "" : "sr") + '" style="font-weight:500">' + (mode === "new" ? "Text" : "Text of " + esc(path)) + '</label><textarea id="drv-text" class="drv-area"' + (terr ? ' aria-invalid="true"' : "") + (v === "saving" ? " readonly" : "") + ' spellcheck="false">' + esc(val) + "</textarea>" + (terr ? '<div class="err" role="alert">' + icon("alert", "sm") + "<span>" + terr + "</span></div>" : "") + "</div>";
  var say = mode === "edit" ? (v === "conflict" ? "Version 6 is kept either way." : v === "gone" ? "Its 5 earlier versions are kept." : "You are editing version " + f[2] + ". It is kept when you save.") : mode === "upload" && path ? "Version " + f[2] + " is kept." : "";
  var title = mode === "edit" ? "Edit " + esc(drvName(path)) : mode === "upload" ? (path ? "Replace " + esc(drvName(path)) + " with a file" : "Upload a file") : "New file";
  return '<div class="drv-col"><div class="drv-in drv-form"><div class="drv-tools only-desk">' + DrvCrumbs(key, d, dir, path ? drvName(path) : "") + '</div><h2 class="h2 only-desk">' + title + "</h2>" + top + (mode === "upload" ? field + pathField : pathField + field) +
    '<div class="drv-save"><span class="muted grow" style="font-size:12.5px">' + say + '</span><a class="btn btn-ghost only-desk" href="' + cancel + '">Cancel</a><button class="btn btn-primary only-desk"' + (off ? " disabled" : act("drv-saved", save)) + ">" + save + "</button></div></div></div>";
}
Actions["drv-saved"] = function (label) { toast(label.indexOf("Upload") === 0 ? "Uploaded as version 1." : label.replace(/^(Save|Replace)( mine)? as/, "Saved as") + "."); };

Screens.drive = {
  title: "Drive",
  render: function (a) {
    var key = drvKeyOf(a) || (window.innerWidth <= 760 ? "" : "organization");
    if (!key) return '<header class="vh"><h1>Drive</h1></header><div class="settings drv" data-nav="open">' + DrvNav("") + '<div class="drv-main"></div></div>';
    var d = drvOf(key), path = state.q.f || "", dir = path ? drvDir(path) : state.q.dir || "", ed = state.q.ed, hist = !!state.q.hist && !!path && !ed;
    var main, title, backTo, save = "", bar = "";
    if (ed === "edit" || ed === "new" || ed === "upload") {
      if (ed === "new") path = "";
      main = DrvForm(key, d, dir, path);
      title = ed === "edit" ? "Edit " + drvName(path) : ed === "upload" ? (path ? "Replace " + drvName(path) : "Upload") : "New file";
      backTo = drvRef(key, path ? { f: path } : { dir: dir });
      var off = { readonly: 1, saving: 1, badpath: 1, reserved: 1, exists: 1, zero: 1, big: 1 }[state.q.drv];
      var label = state.q.drv === "saving" ? "Saving…" : state.q.drv === "conflict" ? "Save mine" : ed === "upload" ? (path ? "Replace" : "Upload") : "Save";
      save = '<button class="btn btn-primary btn-sm only-phone"' + (off ? " disabled" : act("drv-saved", ed === "upload" && !path ? "Upload" : "Save as version " + (path ? (drvFile(key, path) || [0, 0, 5])[2] + (state.q.drv === "conflict" ? 2 : 1) : 1))) + ">" + label + "</button>";
    } else if (path) {
      var f = drvFile(key, path);
      main = DrvFileView(key, d, path);
      title = hist ? "History" : drvName(path);
      backTo = hist ? drvRef(key, { f: path }) : drvRef(key, { dir: dir });
      var simple = f && !f[6] && !f[5] && f[1] !== "1.8 MB" && !{ loading: 1, error: 1, nofile: 1, large: 1 }[state.q.drv];
      if (f && !hist && !{ loading: 1, error: 1, nofile: 1 }[state.q.drv]) bar = '<div class="drv-bar">' + (d.can && simple && !state.q.v ? '<a class="btn btn-outline" href="' + drvRef(key, { f: path, ed: "edit" }) + '">' + icon("edit", "sm") + "Edit</a>" : "") + '<a class="btn btn-outline" href="' + drvRef(key, { f: path, hist: "1", v: state.q.v }) + '">' + icon("history", "sm") + "History</a>" +
        (f[6] ? "" : d.can ? '<button class="btn btn-outline btn-icon" style="flex:none" title="More"' + act("drv-menu", path) + ">" + icon("more") + '<span class="sr">More: download, replace with a file, delete</span></button>' : '<button class="btn btn-outline"' + act("toast", "Downloads " + drvName(path)) + ">" + icon("download", "sm") + "Download</button>") + "</div>";
    } else {
      main = DrvFolder(key, d, dir);
      var segs = dir.split("/").filter(Boolean);
      title = segs.length ? segs[segs.length - 1] + "/" : d.name;
      backTo = segs.length ? drvRef(key, { dir: segs.slice(0, -1).join("/") + (segs.length > 1 ? "/" : ""), del: state.q.del }) : drvRef("");
    }
    return ScenarioBanner() + '<header class="vh drv-vh"><a class="btn btn-ghost btn-icon only-phone" href="' + backTo + '" aria-label="Back">' + icon("back") + '</a><h1 class="only-desk">Drive</h1><h1 class="only-phone trunc">' + esc(title) + "</h1>" + save + "</header>" +
      '<div class="settings drv" data-nav="closed">' + DrvNav(key) + '<div class="drv-main">' + main + "</div></div>" + bar;
  },
};
