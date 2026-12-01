// A team's changes: an edit as a diff inside the conversation, and the issue's Changes view.
// The Changes view shows what the worker reported when a run ended, and says which run and when.
var CHG_REPORTS = [[3, "14:06"], [2, "Mon 17:44"], [1, "Mon 17:26"]];
var CHG = {
  repo: "gremlet/gremlet", branch: "grm-142-pairing-code", base: "master",
  commits: [["9c41e7a", "Fix a needless borrow in pairing.rs", "Mon 17:42", 2], ["a81f3c2", "Pair a worker by a short-lived code", "Mon 17:24", 1]],
  uncommitted: [
    { path: "crates/gremlet-server/src/pairing.rs", kind: "changed", add: 48, del: 6, total: 54, hunks: [
      ["@@ -12,6 +12,9 @@ use crate::workers::Worker;", [" ", " const CODE_LEN: usize = 8;", "+/// A code is good for ten minutes and for one confirmation.", "+const CODE_TTL: Duration = Duration::minutes(10);", "+", " pub struct Pairing {", "     workers: Workers,"]],
      ["@@ -41,7 +44,15 @@ impl Pairing {", ["     pub async fn confirm(&self, code: &str) -> Result<Worker> {", "-        let pairing = self.find(code).await?;", "+        let pairing = self.find(&code.to_uppercase()).await?;", "+        if pairing.used_at.is_some() {", "+            return Err(PairingError::AlreadyUsed);", "+        }", "+        if pairing.created_at + CODE_TTL < now {", "+            return Err(PairingError::Expired);", "+        }", "         let worker = self.workers.create(&pairing).await?;", "         self.mark_used(&pairing).await?;", "         Ok(worker)"]]] },
    { path: "crates/gremlet-server/tests/pairing.rs", kind: "changed", add: 61, del: 0, total: 61, hunks: [
      ["@@ -88,3 +88,22 @@ async fn confirm_returns_worker() {", ["     assert_eq!(worker.pool, \"laptops\");", " }", "+", "+#[tokio::test]", "+async fn code_is_single_use() {", "+    let app = app().await;", "+    let code = app.pairing().request().await.code;", "+    app.pairing().confirm(&code).await.unwrap();", "+    let again = app.pairing().confirm(&code).await;", "+    assert!(matches!(again, Err(PairingError::AlreadyUsed)));", "+}", "+", "+#[tokio::test]", "+async fn code_expires_after_ten_minutes() {", "+    let app = app().await;", "+    let code = app.pairing().request().await.code;", "+    app.clock().advance(Duration::minutes(11));", "+    let late = app.pairing().confirm(&code).await;", "+    assert!(matches!(late, Err(PairingError::Expired)));", "+}"]]] },
  ],
  committed: [
    { path: "crates/gremlet-server/src/pairing.rs", kind: "added", add: 128, del: 16, hunks: [["@@ -0,0 +1,8 @@", ["+//! Pairing a worker by a short-lived code.", "+use crate::workers::Worker;", "+", "+const CODE_LEN: usize = 8;", "+pub struct Pairing {", "+    workers: Workers,", "+    codes: Codes,", "+}"]]] },
    { path: "crates/gremlet-server/src/routes/workers.rs", old: "crates/gremlet-server/src/workers.rs", kind: "renamed", add: 38, del: 9, hunks: [["@@ -18,6 +18,8 @@ pub fn routes() -> Router {", ["     Router::new()", "         .route(\"/workers\", get(list))", "+        .route(\"/workers/pairing\", post(request_code))", "+        .route(\"/workers/pairing/confirm\", post(confirm))", "         .route(\"/workers/:id\", get(read))"]]] },
    { path: "crates/gremlet-server/tests/pairing.rs", kind: "added", add: 81, del: 0, hunks: [["@@ -0,0 +1,6 @@", ["+use gremlet_server::pairing::PairingError;", "+", "+#[tokio::test]", "+async fn confirm_returns_worker() {", "+    let app = app().await;", "+    let code = app.pairing().request().await.code;"]]] },
    { path: "crates/gremlet-worker/src/enroll.rs", kind: "changed", add: 89, del: 0, hunks: [["@@ -30,6 +30,9 @@ pub async fn enroll(cfg: &Config) -> Result<Identity> {", ["     let client = Client::new(&cfg.platform_url);", "+    let code = client.request_code().await?;", "+    println!(\"Pair this worker: {} (code {})\", code.link, code.code);", "+    let identity = client.wait_for_confirmation(&code).await?;", "     Ok(identity)"]]] },
    { path: "crates/gremlet-worker/src/token_file.rs", kind: "deleted", add: 0, del: 11, hunks: [["@@ -1,11 +0,0 @@", ["-//! Reads a pre-shared token from a file.", "-pub fn read(path: &Path) -> Result<String> {", "-    let raw = std::fs::read_to_string(path)?;", "-    Ok(raw.trim().to_owned())", "-}"]]] },
    { path: "crates/gremlet-db/migrations/0042_pairing_codes.sql", kind: "added", add: 24, del: 0, hunks: [["@@ -0,0 +1,6 @@", ["+create table pairing_code (", "+  id uuid primary key,", "+  code text not null unique,", "+  created_at timestamptz not null,", "+  used_at timestamptz", "+);"]]] },
    { path: "docs/architecture.md", kind: "changed", add: 12, del: 2, hunks: [["@@ -412,7 +412,9 @@ ### 4.2 Pairing", [" A worker joins an organization by pairing.", "-The operator copies a token into the worker's configuration.", "+The worker prints a short code and a link. A member opens the link,", "+checks the code, and picks the owner and the pool.", "+A code is good for ten minutes and for one confirmation.", " "]]] },
    { path: "docs/images/pairing-flow.png", kind: "added", add: 0, del: 0, bin: true },
    { path: "Cargo.lock", kind: "changed", add: 40, del: 0, hunks: [["@@ -1204,6 +1204,12 @@", [" [[package]]", "+name = \"base32\"", "+version = \"0.5.1\"", "+source = \"registry+https://github.com/rust-lang/crates.io-index\"", "+", "+[[package]]", " name = \"base64\""]]] },
  ],
};
var CHG_SITE = { repo: "gremlet/site", branch: "grm-142-pairing-code", base: "main", commits: [["5d20b1e", "Document pairing by code", "Mon 17:25", 1]], uncommitted: [],
  committed: [{ path: "content/workers/pairing.md", kind: "added", add: 6, del: 0, hunks: [["@@ -0,0 +1,6 @@", ["+# Pair a worker", "+", "+Start the worker. It prints a short code and a link.", "+Open the link, check the code, and pick the owner and the pool.", "+", "+A code is good for ten minutes and for one confirmation."]]] }] };
var KIND = { changed: "Changed", added: "New file", deleted: "Deleted", renamed: "Renamed", copied: "Copied", type: "Type changed" };
function chgState() { return state.q.chg || ""; }
function chgLive() { return state.run === "live" || state.run === "worker-offline" || state.run === "reseeded"; }
// One report for each run that has ended, newest first. A run that is going has not reported yet.
function chgReports() {
  var v = chgState();
  if (v === "none" || v === "readonly" || v === "norepo") return [];
  return chgLive() ? CHG_REPORTS.slice(1) : CHG_REPORTS;
}
function chgReport() { var all = chgReports(), n = Number(state.q.report); return all.filter(function (r) { return r[0] === n; })[0] || all[0]; }
function chgRepos() {
  var rep = chgReport(), v = chgState();
  if (!rep || v === "error" || v === "loading") return [];
  var main = { repo: CHG.repo, branch: CHG.branch, base: CHG.base,
    commits: v === "first" || v === "clean" ? [] : CHG.commits.filter(function (c) { return c[3] <= rep[0]; }),
    committed: v === "first" || v === "clean" ? [] : CHG.committed,
    uncommitted: v === "clean" ? [] : rep[0] === 3 || v === "first" ? CHG.uncommitted : [] };
  return v === "repos" ? [main, CHG_SITE] : [main];
}
function chgFiles(scope) { return chgRepos().reduce(function (a, r) { return a.concat(r[scope]); }, []); }
function chref(extra) {
  var q = {};
  ["chg", "report"].forEach(function (k) { if (state.q[k]) q[k] = state.q[k]; });
  Object.keys(extra || {}).forEach(function (k) { if (extra[k] != null) q[k] = extra[k]; });
  return href("issue/GRM-142/changes", q);
}
function sumOf(files) { return files.reduce(function (a, f) { return [a[0] + f.add, a[1] + f.del]; }, [0, 0]); }
function counts(a, d) { return (a ? '<span class="num" style="color:var(--diff-add)">+' + a + "</span>" : "") + (a && d ? " " : "") + (d ? '<span class="num" style="color:var(--diff-del)">−' + d + "</span>" : ""); }
function pathHtml(p) { var i = p.lastIndexOf("/"); return '<span class="path">' + (i < 0 ? "" : '<span class="dir">' + esc(p.slice(0, i + 1)) + "</span>") + '<span class="fn">' + esc(p.slice(i + 1)) + "</span></span>"; }

// Lines of a diff. With numbers, each hunk's heading gives where it starts in the old and the new file.
function diffLines(hunks, numbers) {
  var h = "";
  hunks.forEach(function (hk) {
    var m = /^@@ -(\d+)(?:,\d+)? \+(\d+)/.exec(hk[0]) || [0, 1, 1], o = Number(m[1]), n = Number(m[2]);
    if (hk[0]) h += '<div class="dh">' + esc(hk[0]) + "</div>";
    hk[1].forEach(function (ln) {
      var s = ln.charAt(0), cls = s === "+" ? " a" : s === "-" ? " x" : "";
      h += '<div class="dl' + cls + '">' + (numbers ? '<span class="n o">' + (s === "+" ? "" : o) + '</span><span class="n w">' + (s === "-" ? "" : n) + "</span>" : "") + '<span class="s">' + (s === " " ? "" : s === "-" ? "−" : "+") + "</span><code>" + esc(ln.slice(1)) + " </code></div>";
      if (s !== "+") o++; if (s !== "-") n++;
    });
  });
  return h;
}
// What the platform holds for one file: its diff, or the reason there is none.
function fileState(f) {
  var v = chgState();
  if (f.bin) return "binary";
  if (v === "big" && f.path === "Cargo.lock") return "too_large";
  if (v === "notkept" && (f.path === "Cargo.lock" || f.path === "docs/architecture.md")) return "not_stored";
  return "stored";
}
var NO_DIFF = {
  binary: "A binary file. It has no lines to show.",
  too_large: "This file’s diff is too large to show: 1.2 MB, and the limit is 256 KB.",
  not_stored: "This file’s diff was not kept. The report had reached its limit: 4 MB of diffs, or 300 files with a diff in one list.",
};
function FileDiff(f, n, scope) {
  var shut = !!state.open["shut-" + scope + n], st = fileState(f);
  var body = shut ? "" : st !== "stored" ? '<p class="dv-note">' + NO_DIFF[st] + "</p>" : '<div class="dv-b"><div class="dv-in">' + diffLines(f.hunks, true) + "</div></div>";
  return '<section class="dv" id="f-' + scope + n + '" aria-label="' + esc(f.path) + '"><div class="dv-h"><button class="btn btn-ghost btn-icon btn-sm" aria-expanded="' + !shut + '" title="' + (shut ? "Show" : "Hide") + ' this file"' + act("toggle", "shut-" + scope + n) + ">" + icon(shut ? "right" : "down", "sm") + '<span class="sr">' + (shut ? "Show " : "Hide ") + esc(f.path) + "</span></button>" + pathHtml(f.path) + '<span class="chip line">' + KIND[f.kind] + "</span>" + docChip(f) + '<span class="grow"></span><span class="num" style="font-size:12px;white-space:nowrap">' + (f.bin ? '<span class="faint">binary</span>' : counts(f.add, f.del)) + "</span></div>" +
    (f.old && !shut ? '<p class="dv-note" style="border-bottom:1px solid var(--border)">Was <span class="mono">' + esc(f.old) + "</span></p>" : "") + body + "</section>";
}

// ---- in the conversation: the diff of one edit, read from what the tool call was given ----
var STEP_DIFF = {
  r2: { lines: ["-        let key = &pairing.public_key.clone();", "+        let key = &pairing.public_key;", "-        self.codes.insert(&key, &code).await?;", "+        self.codes.insert(key, &code).await?;"] },
  r3a: { lines: ["-        let pairing = self.find(code).await?;", "+        let pairing = self.find(&code.to_uppercase()).await?;", "+        let now = self.clock.now();", "+        if pairing.used_at.is_some() {", "+            return Err(PairingError::AlreadyUsed);", "+        }", "+        if pairing.created_at + CODE_TTL < now {", "+            return Err(PairingError::Expired);", "+        }", "-        self.workers.create(&pairing).await", "+        let worker = self.workers.create(&pairing).await?;", "+        self.mark_used(&pairing, now).await?;", "+        Ok(worker)", "+    }", "+", "+    /// Marks a code as used, so that a second confirmation is refused.", "+    async fn mark_used(&self, pairing: &PairingRow, now: DateTime<Utc>) -> Result<()> {", "+        sqlx::query(\"update pairing_code set used_at = $1 where id = $2\")", "+            .bind(now)", "+            .bind(pairing.id)", "+            .execute(&self.db)", "+            .await?;", "+        Ok(())", "+    }", "+", "+    /// Codes older than the time to live, for the sweeper.", "+    pub async fn expired(&self, now: DateTime<Utc>) -> Result<Vec<PairingRow>> {", "+        let before = now - CODE_TTL;", "+        self.codes.created_before(before).await"] },
  r3b: { lines: ["+#[tokio::test]", "+async fn code_is_single_use() {", "+    let app = app().await;", "+    let code = app.pairing().request().await.code;", "+    app.pairing().confirm(&code).await.unwrap();", "+    let again = app.pairing().confirm(&code).await;", "+    assert!(matches!(again, Err(PairingError::AlreadyUsed)));", "+}", "+", "+#[tokio::test]", "+async fn code_expires_after_ten_minutes() {", "+    let app = app().await;", "+    let code = app.pairing().request().await.code;"] },
  made: { lines: ["+//! Removes pairing codes that were never confirmed.", "+pub async fn sweep(pairing: &Pairing, now: DateTime<Utc>) -> Result<usize> {", "+    let old = pairing.expired(now).await?;", "+    pairing.remove(&old).await?;", "+    Ok(old.len())", "+}"] },
  gone: { lines: ["-//! Reads a pre-shared token from a file.", "-pub fn read(path: &Path) -> Result<String> {", "-    let raw = std::fs::read_to_string(path)?;", "-    Ok(raw.trim().to_owned())", "-}"] },
  omp: { head: "Replaces lines 31-33", lines: ["+    let code = client.request_code().await?;", "+    println!(\"Pair this worker: {} (code {})\", code.link, code.code);", "+    let identity = client.wait_for_confirmation(&code).await?;"] },
  denied: { off: "the call was denied", lines: ["-base32 = \"0.5\"", "+base32 = { version = \"0.5\", features = [\"std\"] }"] },
};
var STEP_CUT = 24;
function StepDiff(key) {
  var d = STEP_DIFF[key], all = !!state.open["d-" + key], more = d.lines.length > STEP_CUT;
  return '<div class="sdiff dv plain' + (d.off ? " off" : "") + '">' + (d.off ? '<p class="dv-note" style="border-bottom:1px solid var(--border)">Not applied: ' + d.off + ".</p>" : "") + '<div class="dv-b"><div class="dv-in">' + diffLines([[d.head || "", all || !more ? d.lines : d.lines.slice(0, STEP_CUT)]], false) + "</div></div>" +
    (more ? '<button class="sdiff-more"' + act("toggle", "d-" + key) + ">" + (all ? "Show the first " + STEP_CUT + " lines" : "Show all " + d.lines.length + " lines") + "</button>" : "") + "</div>";
}
function stepCount(key) {
  var a = 0, x = 0;
  STEP_DIFF[key].lines.forEach(function (l) { if (l.charAt(0) === "+") a++; else if (l.charAt(0) === "-") x++; });
  return (a ? '<span class="add">+' + a + "</span>" : "") + (a && x ? " " : "") + (x ? '<span class="del">−' + x + "</span>" : "");
}
function editStep(what, path, cnt, dur) {
  return '<div class="step">' + icon("edit") + '<span class="estep"><span class="what">' + what + "</span>" + pathHtml(path) + (cnt ? '<span class="cnt">' + cnt + "</span>" : "") + '</span><span class="dur num">' + (dur || "") + "</span></div>";
}
function stepNote(text) { return '<p class="sdiff-note">' + text + "</p>"; }
// The other kinds of change a step can make, and the two limits. Shown with ?edits=all.
function OtherEdits() {
  if (state.q.edits !== "all") return "";
  return editStep("write", "crates/gremlet-server/src/pairing/sweeper.rs", '<span class="add">new file</span> ' + stepCount("made"), "0.2s") + StepDiff("made") +
    editStep("delete", "crates/gremlet-worker/src/token_file.rs", stepCount("gone"), "0.1s") + StepDiff("gone") +
    editStep("rename", "crates/gremlet-server/src/routes/workers.rs", "", "0.1s") + stepNote('Renamed from <span class="mono">crates/gremlet-server/src/workers.rs</span>.') +
    editStep("edit", "crates/gremlet-worker/src/enroll.rs", stepCount("omp"), "0.7s") + StepDiff("omp") + stepNote("An edit by oh-my-pi shows its new lines, not the lines they replaced.") +
    editStep("edit", "Cargo.toml", stepCount("denied"), "") + StepDiff("denied");
}
// Under a run that has ended: the way to what it left. A run that is going has no report yet.
function RunChanges(n) {
  if (!chgReports().some(function (r) { return r[0] === n; })) return "";
  return '<a class="chg-line" href="' + href("issue/GRM-142/changes", { report: n }) + '">' + icon("file", "sm") + "<span>Changes when this run ended</span></a>";
}
function ViewSwitch(on) {
  var n = chgFiles("uncommitted").length + chgFiles("committed").length;
  if (on === "convo") return '<a class="chip only-desk" href="' + href("issue/GRM-142/changes") + '">' + icon("file", "sm") + "Changes" + (n ? ' <span class="count">' + n + "</span>" : "") + "</a>";
  return '<span class="seg only-desk" role="group" aria-label="View of this issue"><button aria-pressed="' + (on === "convo") + '"' + act("go", "issue/GRM-142") + '>Conversation</button><button aria-pressed="' + (on === "changes") + '"' + act("go", "issue/GRM-142/changes") + ">Changes" + (n ? ' <span class="count">' + n + "</span>" : "") + "</button></span>";
}

// ---- the strip: each repository's branch and whether it is pushed, then which report this is ----
function pushChip(r) {
  var v = chgState();
  if (!r.commits.length) return "";
  if (v === "unpushed") return '<span class="chip line" style="color:var(--status-needs-you)">Not pushed</span>';
  if (v === "partly" && r.repo === CHG.repo) return '<span class="chip line" style="color:var(--status-needs-you)">Not all commits pushed</span>';
  return '<span class="chip line">' + icon("check", "sm") + "Pushed</span>";
}
function reportLine() {
  var rep = chgReport(), latest = rep === chgReports()[0];
  return "As of the report at " + rep[1] + " from " + esc(runWorker()) + ", when run " + rep[0] + " ended." +
    (!latest ? ' A later run has reported since. <a class="link" href="' + chref({ report: chgReports()[0][0], scope: state.q.scope }) + '">See the latest</a>' :
      chgState() === "released" ? " The workspace was released when the issue closed; this report is kept." :
      chgLive() ? " Run 3 is going; its changes appear when it ends." : "");
}
function ChgStrip(inFile) {
  var rep = chgReport();
  return '<div class="chg-strip' + (inFile ? " in-file" : "") + '">' + chgRepos().map(function (r) { return '<div class="chg-repo">' + icon("branch", "sm") + '<b style="font-weight:600">' + r.repo + '</b><span class="mono">' + r.branch + "</span>" + pushChip(r) + "</div>"; }).join("") +
    PrLines() + '<div class="chg-rep">' + (chgReports().length > 1 ? '<button class="chip" aria-haspopup="menu" aria-label="Which report: run ' + rep[0] + '"' + act("chg-report") + ">Run " + rep[0] + icon("down", "sm") + "</button>" : "") + '<span class="muted">' + reportLine() + "</span></div></div>";
}
function chgEmpty() {
  var v = chgState(), rep = chgReport();
  var say = v === "readonly" ? ["No changes are reported for this issue", "Management reads gremlet/gremlet and cannot change it, so its runs report no changes."] :
    v === "norepo" ? ["No repository in this project", "Launch has no repository, so its runs report no changes."] :
    v === "error" ? ["Changes could not be loaded", "The conversation is not affected."] :
    rep ? ["Nothing has changed", "When run " + rep[0] + " ended, the workspace was as the repository was when the work started."] :
    ["No run has finished yet", "A team’s changes are reported when a run ends. Until then, each edit is in the conversation as it is made."];
  return '<div class="empty">' + icon(v === "error" ? "alert" : "file") + "<h2>" + say[0] + "</h2><p>" + say[1] + "</p>" + (v === "error" ? '<button class="btn btn-outline btn-sm"' + act("toast", "Loading again") + ">Try again</button>" : "") + "</div>";
}
function fileRows(files, scope, cur, from) {
  return files.map(function (f, n) {
    var at = (from || 0) + n + 1;
    return '<a class="frow" href="' + chref({ scope: scope, file: at }) + '"' + (cur === at ? ' aria-current="true"' : "") + ">" + icon("file", "sm") + pathHtml(f.path) + '<span class="num" style="font-size:12px;white-space:nowrap">' + (f.kind === "deleted" ? '<span class="faint">deleted </span>' : f.kind === "added" ? '<span class="faint">new </span>' : f.kind === "renamed" ? '<span class="faint">renamed </span>' : "") + (f.bin ? '<span class="faint">binary</span>' : counts(f.add, f.del)) + "</span></a>";
  }).join("");
}
function IssueChanges(i) {
  var v = chgState(), repos = chgRepos(), un = chgFiles("uncommitted"), co = chgFiles("committed");
  var scope = state.q.scope === "committed" || (state.q.scope !== "uncommitted" && !un.length && co.length) ? "committed" : "uncommitted";
  var files = scope === "committed" ? co : un, cur = Number(state.q.file) || 0, f = files[cur - 1];
  var none = !un.length && !co.length, loading = v === "loading", many = repos.length > 1;
  var head = '<header class="vh"><a class="btn btn-ghost btn-icon only-phone" href="' + (cur ? chref({ scope: scope }) : href("issue/GRM-142")) + '" aria-label="Back">' + icon("back") + '</a><div class="vh-t"><span class="key">' + i.key + '</span><h1 class="trunc">' + (cur && f ? '<span class="only-phone">' + esc(f.path.slice(f.path.lastIndexOf("/") + 1)) + '</span><span class="only-desk">' + esc(i.title) + "</span>" : esc(i.title)) + "</h1></div>" + (cur && f && !f.bin ? '<span class="only-phone num" style="font-size:12px;white-space:nowrap">' + counts(f.add, f.del) + "</span>" : "") + '<span class="grow"></span>' + ViewSwitch("changes") + "</header>";
  if (loading) return head + '<div class="chg-strip"><span class="skel" style="height:14px;width:260px;max-width:100%"></span></div><div class="chg"><div class="chg-side"><div class="skel" style="height:24px"></div><div class="skel" style="height:120px"></div></div><div class="chg-main"><div class="skel" style="height:180px"></div></div></div>';
  if (none) return head + (repos.length ? ChgStrip() : "") + chgEmpty();
  var sum = sumOf(files);
  var seg = '<span class="seg" role="group" aria-label="Which changes"><button aria-pressed="' + (scope === "uncommitted") + '"' + act("chg-scope", "uncommitted") + '>Not committed <span class="count">' + un.length + '</span></button><button aria-pressed="' + (scope === "committed") + '"' + act("chg-scope", "committed") + '>Committed <span class="count">' + co.length + "</span></button></span>";
  var at = 0, lists = "";
  repos.forEach(function (r) {
    var fs = r[scope], cs = scope === "committed" ? r.commits : [];
    if (!fs.length && !cs.length) return;
    lists += (many ? '<div class="sec-h" style="margin-bottom:-6px">' + icon("branch", "sm") + r.repo + "</div>" : "") +
      (cs.length ? '<div><div class="sec-h">Commits<span class="count">' + cs.length + '</span></div><div class="col" style="gap:2px">' + cs.map(function (c) { return '<div class="crow"><span class="mono">' + c[0] + '</span><span class="col"><span>' + esc(c[1]) + '</span><span class="faint" style="font-size:12px">Rivet · ' + c[2] + " · run " + c[3] + "</span></span></div>"; }).join("") + "</div></div>" : "") +
      (fs.length ? '<div><div class="sec-h">Files<span class="count">' + fs.length + '</span><span class="grow"></span>' + (many ? "" : '<span class="num" style="font-weight:400">' + counts(sum[0], sum[1]) + "</span>") + '</div><div class="col" style="gap:1px">' + fileRows(fs, scope, cur, at) + "</div></div>" : "");
    at += fs.length;
  });
  var side = '<div class="chg-side">' + seg + (files.length ? "" : '<p class="muted" style="font-size:12.5px">' + (scope === "committed" ? "Nothing is committed yet. The work so far is under Not committed." : "Nothing was left out of a commit when the run ended.") + "</p>") + lists +
    '<p class="faint" style="font-size:12px">' + (scope === "committed" ? (many ? "What the commits on each branch changed, against the branch it started from." : "What the commits on " + CHG.branch + " changed, against " + CHG.base + ".") : "Edits in the workspace that no commit held when the run ended, new files among them.") + "</p></div>";
  var main = '<div class="chg-main">' + (cur && f ? '<div class="only-phone">' + FileDiff(f, cur - 1, scope) + '<div class="row" style="margin-top:12px;gap:8px">' + (cur > 1 ? '<a class="btn btn-outline grow" href="' + chref({ scope: scope, file: cur - 1 }) + '">Previous file</a>' : "") + (cur < files.length ? '<a class="btn btn-outline grow" href="' + chref({ scope: scope, file: cur + 1 }) + '">Next file</a>' : "") + "</div></div>" : "") +
    '<div class="only-desk chg-all">' + files.map(function (x, n) { return FileDiff(x, n, scope); }).join("") + "</div></div>";
  return head + ChgStrip(cur && f) + '<div class="chg"' + (cur && f ? ' data-file="1"' : "") + ">" + side + main + "</div>";
}
Actions["chg-scope"] = function (k) { location.hash = chref({ scope: k }); return false; };
Actions["chg-report"] = function (arg, el) {
  openMenu(el, chgReports().map(function (r, n) { return { label: "When run " + r[0] + " ended", sub: r[1] + (n === 0 ? " · the latest report" : ""), icon: r === chgReport() ? "check" : null, act: "chg-pick", arg: String(r[0]) }; }));
  return false;
};
Actions["chg-pick"] = function (n) { state.menu = null; location.hash = chref({ report: n, scope: state.q.scope }); };

// ---- the short form in the issue's pane ----
function PaneChanges() {
  var repos = chgRepos(), un = chgFiles("uncommitted"), co = chgFiles("committed"), su = sumOf(un), sc = sumOf(co);
  if (!un.length && !co.length) return '<div class="sec">' + chgEmpty() + "</div>";
  var nc = repos.reduce(function (a, r) { return a + r.commits.length; }, 0);
  var list = function (files, scope, max) { return fileRows(files.slice(0, max), scope, 0) + (files.length > max ? '<a class="frow" href="' + chref({ scope: scope }) + '"><span></span><span class="muted">' + (files.length - max) + " more files</span><span></span></a>" : ""); };
  return '<div class="sec"><div class="col" style="gap:6px;font-size:12.5px">' + repos.map(function (r) { return '<span class="row" style="gap:6px;flex-wrap:wrap">' + icon("branch", "sm") + '<span class="mono" style="font-size:12px;overflow-wrap:anywhere;min-width:0">' + r.branch + "</span>" + pushChip(r) + "</span>"; }).join("") + PrLines() + '<span class="muted">' + reportLine() + '</span><a class="btn btn-outline btn-sm" style="align-self:flex-start" href="' + chref() + '">Open changes</a></div></div>' +
    (un.length ? '<div class="sec"><div class="sec-h">Not committed<span class="count">' + un.length + (un.length === 1 ? " file" : " files") + '</span><span class="grow"></span><span class="num" style="font-weight:400">' + counts(su[0], su[1]) + "</span></div>" + list(un, "uncommitted", 6) + "</div>" : "") +
    (co.length ? '<div class="sec"><div class="sec-h">Committed<span class="count">' + co.length + " files · " + nc + (nc === 1 ? " commit" : " commits") + '</span><span class="grow"></span><span class="num" style="font-weight:400">' + counts(sc[0], sc[1]) + "</span></div>" + list(co, "committed", 4) + "</div>" : "");
}
