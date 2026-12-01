// Workers: the list, one worker, and pairing by code. A worker's logins and the sign-in dialog are in screens-logins.js.
function workerState(w) { return workerOnline(w) ? status("done", "Online") : status("offline", "Offline since 13:02"); }
Screens.workers = {
  title: "Workers",
  render: function () {
    var rows = Object.keys(DATA.workers).map(function (k) {
      var w = DATA.workers[k];
      var needs = workerNeedsSignIn(w);
      return '<tr><td class="full"><a class="row" href="' + href("worker/" + k) + '">' + icon(w.kind === "Server" ? "server" : "laptop") + '<span class="col"><b style="font-weight:600">' + esc(w.name) + '</b><span class="muted" style="font-size:12px">' + w.kind + (w.owner ? " · " + esc(person(w.owner).name) : " · organization") + " · " + w.isolation + "</span></span></a></td>" +
        "<td>" + workerState(w) + '</td><td class="full"><span class="col" style="gap:4px;min-width:120px"><span class="num">' + w.workspaces + " of " + w.cap + ' workspaces</span><span class="meter"><i style="width:' + Math.round((w.workspaces / w.cap) * 100) + '%"></i></span></span></td>' +
        '<td class="full"><span class="row" style="flex-wrap:wrap;gap:4px">' + w.harnesses.map(function (h) { return '<span class="chip line">' + esc(h.name) + "</span>"; }).join("") + (needs ? '<span class="badge warn">Sign-in needed</span>' : "") + (workerNeedsKey(w) ? '<span class="badge warn">Key needed</span>' : "") + '</span></td><td class="only-desk muted">' + w.pool + "</td></tr>";
    }).join("");
    var body = state.scenario === "empty" ? '<div class="empty">' + gremlinAv("Gremlet", 56, { mood: "asleep" }) + "<h2>No workers yet</h2><p>A worker is a machine your gremlins live in. Pair this computer, a server, or both. Workers call out to Gremlet; nothing has to be opened to the internet.</p><button class=\"btn btn-primary\"" + act("dialog", "pair") + ">Add a worker</button></div>" :
      '<div class="page"><table class="tbl cards"><thead><tr><th>Worker</th><th>State</th><th>Load</th><th>Harnesses</th><th class="only-desk">Pool</th></tr></thead><tbody>' + rows + "</tbody></table></div>";
    return ScenarioBanner() + '<header class="vh"><h1>Workers</h1><span class="grow"></span><button class="btn btn-primary"' + act("dialog", "pair") + ">" + icon("plus", "sm") + "Add a worker</button></header>" + body;
  },
};
Screens.worker = {
  title: function (a) { return a[0] || "Worker"; },
  render: function (a) {
    var w = DATA.workers[a[0]] || DATA.workers.atlas;
    var personal = w.kind === "Personal";
    return ScenarioBanner() + '<header class="vh"><a class="btn btn-ghost btn-icon" href="' + href("workers") + '" aria-label="Back to workers">' + icon("back") + "</a><h1>" + esc(w.name) + '</h1><span class="only-desk">' + workerState(w) + '</span><span class="grow"></span><button class="btn btn-outline only-desk"' + act("toast", w.name + " takes no new runs. The current ones finish.") + ">" + icon("pause", "sm") + "Drain</button></header>" +
      '<div class="page"><div class="page-in stack-v" style="max-width:820px">' +
      (personal ? '<div class="callout warn">' + icon("alert") + "<span><b>This is a personal computer.</b> Agents here run as " + esc(person(w.owner).name.split(" ")[0]) + "'s own user and are not confined to their workspaces. Only " + esc(person(w.owner).name.split(" ")[0]) + "'s runs are placed here.</span></div>" : "") +
      '<div class="grid4 keep2"><div class="tile"><span class="cap">Workspaces</span><span class="big">' + w.workspaces + ' <span class="faint" style="font-size:14px;font-weight:400">of ' + w.cap + '</span></span></div><div class="tile"><span class="cap">CPU</span><span class="big">' + w.cpu + '%</span><span class="meter"><i style="width:' + w.cpu + '%"></i></span></div><div class="tile"><span class="cap">Memory</span><span class="big">' + w.mem + '%</span><span class="meter"><i style="width:' + w.mem + '%"></i></span></div><div class="tile"><span class="cap">Worker version</span><span class="big" style="font-size:16px;padding-top:6px">' + w.version + (w.desktop ? ' <span class="faint" style="font-size:12px;font-weight:400">desktop app</span>' : ' <span class="faint" style="font-size:12px;font-weight:400">CLI</span>') + "</span></div></div>" +
      HarnessLogins(w) +
      '<div class="block"><div class="block-h"><h3>Running here</h3></div>' + DATA.issues.filter(function (i) { return i.team && team(i.team).worker === w.name && ["working", "waiting", "review", "needs"].indexOf(i.status) >= 0; }).map(function (i) {
        return '<a class="setrow" style="grid-template-columns:16px minmax(0,1fr) auto" href="' + href("issue/" + i.key) + '">' + statusIcon(i.status) + '<span class="trunc"><span class="mono muted">' + i.key + "</span> " + esc(i.title) + '</span><span class="row">' + teamAv(i.team, 18) + "</span></a>";
      }).join("") + "</div>" +
      WorkerRepos(w) +
      '<div class="block"><div class="block-h"><h3>Limits and labels</h3></div><div class="setrow"><span>Workspaces at once</span><input class="input" style="width:72px" value="' + w.cap + '" aria-label="Workspaces at once"></div><div class="setrow"><span>Pool</span><span class="chip">' + w.pool + '</span></div><div class="setrow"><span>Isolation</span><span class="muted">' + w.isolation + (personal ? " · folders on this computer" : " · no access to the host") + "</span></div><div class=\"setrow\"><span>System</span><span class=\"muted\">" + w.os + "</span></div></div>" +
      '<div class="block"><div class="setrow"><span><b style="font-weight:600">Revoke this worker</b></span><button class="btn btn-danger btn-sm"' + act("toast", "Revoking asks for the worker's name first") + '>Revoke</button><span class="d">Its credential stops working at once and its runs wait to be moved. Pairing it again is a new pairing.</span></div></div></div></div>';
  },
};

// ---- pair a worker by code ----
Dialogs.pair = function () {
  var s = state.pairStep || 1, b, f;
  if (s === 1) {
    b = '<div class="col" style="gap:8px"><button class="pick"' + act("pair-step", "this") + ">" + '<span class="deliv ico" style="width:36px;height:36px;border-radius:8px;background:var(--muted);display:grid;place-items:center;margin:0;padding:0">' + icon("laptop") + '</span><span><b style="font-weight:600">This computer</b><small>In the desktop app, one click. No code to type.</small></span><span class="badge">Desktop app</span></button></div>' +
      '<div class="sec-h" style="margin:8px 0 0">Another machine</div><p class="muted" style="font-size:12.5px">Run this on the machine. It installs the worker and prints a code.</p><div class="cmd"><code>curl -fsSL https://gremlet.example.org/install.sh | sh &amp;&amp; gremlet worker pair</code><button class="btn btn-ghost btn-sm"' + act("toast", "Command copied") + ">" + icon("copy", "sm") + "Copy</button></div>" +
      '<label for="pair-code" style="font-weight:600;margin-top:6px">Code from the worker</label><input id="pair-code" class="input code" maxlength="9" placeholder="XXXX-XXXX" value="' + esc(state.pairCode || "") + '" autocomplete="off">' + (state.pairErr ? '<div class="err" role="alert">' + icon("alert", "sm") + state.pairErr + "</div>" : '<p class="help">Codes last 10 minutes and work once. Never enter a code someone sent you: it lets a machine run your organization\'s agents.</p>');
    f = '<button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><button class="btn btn-primary"' + act("pair-check") + ">Continue</button>";
  } else if (s === 2) {
    var personal = state.pairKind === "this";
    b = '<dl class="facts"><dt>Machine</dt><dd><b style="font-weight:600">' + (personal ? "mira-mbp" : "atlas-2") + "</b> · " + (personal ? "macOS 26 · arm64" : "Ubuntu 26.04 · x64") + '</dd><dt>Key fingerprint</dt><dd class="mono">SHA256:Kq3v…t8Zc</dd></dl><p class="muted" style="font-size:12.5px">Check that these match what the worker printed.</p>' +
      '<div class="form"><label for="p-name">Name</label><input id="p-name" class="input" value="' + (personal ? "mira-mbp" : "atlas-2") + '"><label for="p-own">Belongs to</label><select id="p-own" class="select">' + (personal ? "<option>Me only (personal worker)</option><option>The organization</option>" : "<option>The organization</option><option>Me only (personal worker)</option>") + '</select><label for="p-pool">Pool</label><select id="p-pool" class="select"><option>' + (personal ? "laptops" : "servers") + '</option><option>New pool…</option></select><label for="p-cap">Workspaces at once</label><input id="p-cap" class="input" style="width:72px" value="' + (personal ? 3 : 8) + '"></div>' +
      (personal ? '<div class="callout warn">' + icon("alert") + "<span><b>On your own computer an agent is not confined to its workspace.</b> It runs as your user and can read and change what you can. Every other worker runs agents in containers.</span></div>" : "") +
      '<label class="check"><input type="checkbox" id="pair-ok"' + (state.pairOk ? " checked" : "") + act("pair-ok") + "><span>This is the machine I am setting up right now" + (personal ? ", and I understand agents on it are not confined" : "") + ".</span></label>";
    f = '<button class="btn btn-ghost"' + act("pair-step", "1") + '>Back</button><button class="btn btn-primary"' + (state.pairOk ? act("pair-step", "3") : " disabled") + ">Pair this worker</button>";
  } else {
    b = '<div class="empty" style="padding:16px 0">' + gremlinAv("Gremlet", 56) + "<h2>" + (state.pairKind === "this" ? "mira-mbp" : "atlas-2") + " is online</h2><p>It is not signed in to a harness yet. A team can run here once it is, or on the organization's API key for that harness.</p>" + (state.pairKind === "this" ? "" : '<p class="faint mono" style="font-size:12px">The worker\'s terminal now says: paired with Gremlet HQ as atlas-2</p>') + "</div>";
    f = '<button class="btn btn-ghost"' + act("pair-done") + '>Later</button><button class="btn btn-primary"' + act("dialog", "signin") + ' data-arg2="|' + (state.pairKind === "this" ? "mira-mbp" : "atlas-2") + '">Sign in a harness</button>';
  }
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="pa-h"><div class="dlg-h"><h2 id="pa-h">Add a worker</h2><span class="grow"></span><span class="steps"><span class="' + (s === 1 ? "on" : "") + '">Code</span>' + icon("right", "sm") + '<span class="' + (s === 2 ? "on" : "") + '">Confirm</span>' + icon("right", "sm") + '<span class="' + (s === 3 ? "on" : "") + '">Done</span></span></div><div class="dlg-b">' + b + '</div><div class="dlg-f">' + f + "</div></div>";
};
Actions["pair-check"] = function () {
  var v = (document.getElementById("pair-code").value || "").trim().toUpperCase(); state.pairCode = v;
  if (v.replace(/[^A-Z0-9]/g, "").length < 8) { state.pairErr = "A code has 8 characters, like K7Q4-MXD2."; return; }
  if (v.indexOf("0") >= 0) { state.pairErr = "That code has expired or was already used. Run “gremlet worker pair” again for a new one."; return; }
  state.pairErr = null; state.pairKind = "other"; state.pairStep = 2;
};
Actions["pair-step"] = function (v) { if (v === "this") { state.pairKind = "this"; state.pairStep = 2; } else state.pairStep = Number(v); };
Actions["pair-ok"] = function (a, el) { state.pairOk = el.checked; };
Actions["pair-done"] = function () { state.dialog = null; state.pairStep = 1; state.pairOk = false; toast("Worker paired"); };
