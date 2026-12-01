// Workers: the list, one worker, pairing by code, and the sign-in terminal.
function workerState(w) { return w.state === "online" ? status("done", "Online") : status("offline", "Offline since 13:02"); }
Screens.workers = {
  title: "Workers",
  render: function () {
    var rows = Object.keys(DATA.workers).map(function (k) {
      var w = DATA.workers[k];
      var needs = w.harnesses.some(function (h) { return h.accounts.some(function (a) { return a.state === "needs sign-in"; }); });
      return '<tr><td class="full"><a class="row" href="' + href("worker/" + k) + '">' + icon(w.kind === "Server" ? "server" : "laptop") + '<span class="col"><b style="font-weight:600">' + esc(w.name) + '</b><span class="muted" style="font-size:12px">' + w.kind + (w.owner ? " · " + esc(person(w.owner).name) : " · organization") + " · " + w.isolation + "</span></span></a></td>" +
        "<td>" + workerState(w) + '</td><td class="full"><span class="col" style="gap:4px;min-width:120px"><span class="num">' + w.workspaces + " of " + w.cap + ' workspaces</span><span class="meter"><i style="width:' + Math.round((w.workspaces / w.cap) * 100) + '%"></i></span></span></td>' +
        '<td class="full"><span class="row" style="flex-wrap:wrap;gap:4px">' + w.harnesses.map(function (h) { return '<span class="chip line">' + esc(h.name) + "</span>"; }).join("") + (needs ? '<span class="badge warn">Sign-in needed</span>' : "") + '</span></td><td class="only-desk muted">' + w.pool + "</td></tr>";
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
    var accounts = w.harnesses.map(function (h) {
      return '<div class="block-h" style="border-top:1px solid var(--border);border-bottom:0"><h3 class="grow">' + esc(h.name) + ' <span class="faint" style="font-weight:400">' + h.version + ' · pinned</span></h3><button class="btn btn-outline btn-sm"' + act("dialog", "signin") + ' data-arg2="' + esc(h.name) + '">Sign in an account</button></div>' +
        (h.accounts.length ? h.accounts.map(function (ac) {
          var need = ac.state === "needs sign-in";
          return '<div class="setrow acct" style="grid-template-columns:24px minmax(0,1fr) auto">' + personAv(ac.owner, 22) + "<span>" + esc(person(ac.owner).name) + ' <span class="muted">· ' + esc(ac.label) + "</span> " + (ac.risk ? '<span class="badge warn" title="oh-my-pi is not this provider\'s official client">At own risk</span>' : "") + "</span>" +
            (need ? '<span class="row">' + status("needs", "Needs sign-in") + (ac.owner === "mira" ? '<button class="btn btn-outline btn-sm"' + act("dialog", "signin") + ">Sign in</button>" : '<button class="btn btn-ghost btn-sm"' + act("toast", "Tomás was asked to sign in on " + w.name) + ">Ask Tomás</button>") + "</span>" : ac.state === "API key" ? status("done", "API key · works on any worker") : status("done", "Signed in here")) + "</div>";
        }).join("") : '<div class="setrow"><span class="muted">Installed. Nobody is signed in here.</span><span></span></div>');
    }).join("");
    return ScenarioBanner() + '<header class="vh"><a class="btn btn-ghost btn-icon" href="' + href("workers") + '" aria-label="Back to workers">' + icon("back") + "</a><h1>" + esc(w.name) + '</h1><span class="only-desk">' + workerState(w) + '</span><span class="grow"></span><button class="btn btn-outline only-desk"' + act("toast", w.name + " takes no new runs. The current ones finish.") + ">" + icon("pause", "sm") + "Drain</button></header>" +
      '<div class="page"><div class="page-in stack-v" style="max-width:820px">' +
      (personal ? '<div class="callout warn">' + icon("alert") + "<span><b>This is a personal computer.</b> Agents here run as " + esc(person(w.owner).name.split(" ")[0]) + "'s own user and are not confined to their workspaces. Only " + esc(person(w.owner).name.split(" ")[0]) + "'s runs are placed here.</span></div>" : "") +
      '<div class="grid4 keep2"><div class="tile"><span class="cap">Workspaces</span><span class="big">' + w.workspaces + ' <span class="faint" style="font-size:14px;font-weight:400">of ' + w.cap + '</span></span></div><div class="tile"><span class="cap">CPU</span><span class="big">' + w.cpu + '%</span><span class="meter"><i style="width:' + w.cpu + '%"></i></span></div><div class="tile"><span class="cap">Memory</span><span class="big">' + w.mem + '%</span><span class="meter"><i style="width:' + w.mem + '%"></i></span></div><div class="tile"><span class="cap">Worker version</span><span class="big" style="font-size:16px;padding-top:6px">' + w.version + (w.desktop ? ' <span class="faint" style="font-size:12px;font-weight:400">desktop app</span>' : ' <span class="faint" style="font-size:12px;font-weight:400">CLI</span>') + "</span></div></div>" +
      '<div class="block"><div class="block-h" style="border-bottom:0"><h3 class="grow">Harnesses and accounts</h3><span class="faint only-desk" style="font-size:12px">A subscription login exists only on the worker where its owner signed in.</span></div>' + accounts + "</div>" +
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
    b = '<div class="empty" style="padding:16px 0">' + gremlinAv("Gremlet", 56) + "<h2>" + (state.pairKind === "this" ? "mira-mbp" : "atlas-2") + " is online</h2><p>It has no harness signed in yet. A team can run here once someone signs in to its harness.</p>" + (state.pairKind === "this" ? "" : '<p class="faint mono" style="font-size:12px">The worker\'s terminal now says: paired with Gremlet HQ as atlas-2</p>') + "</div>";
    f = '<button class="btn btn-ghost"' + act("pair-done") + '>Later</button><button class="btn btn-primary"' + act("dialog", "signin") + ">Sign in a harness</button>";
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

// ---- sign a harness in: the member's own login, in a terminal that runs one command ----
Dialogs.signin = function (harness) {
  var s = state.signStep || 1, risk = state.signHarness === "oh-my-pi";
  var h = state.signHarness || harness || "Codex CLI";
  var b, f;
  if (s === 1) {
    b = '<div class="form"><label for="s-h">Harness</label><select id="s-h" class="select"' + act("sign-harness") + ">" + ["Codex CLI", "Claude Code", "oh-my-pi"].map(function (x) { return "<option" + (x === h ? " selected" : "") + ">" + x + "</option>"; }).join("") + '</select><label for="s-w">On worker</label><select id="s-w" class="select"><option>atlas</option><option>mira-mbp</option></select><span class="lab">Pay with</span><div class="col" style="gap:6px"><button class="pick" style="grid-template-columns:minmax(0,1fr)" aria-pressed="true"><span><b style="font-weight:600">A subscription</b><small>You sign in yourself, in the harness. The login stays on this worker.</small></span></button><button class="pick" style="grid-template-columns:minmax(0,1fr)" aria-pressed="false"' + act("toast", "An API key is stored as your secret and works on every worker") + '><span><b style="font-weight:600">An API key</b><small>Works on every worker, including ones created on demand. Recommended for heavy unattended use.</small></span></button></div></div>';
    f = '<button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><button class="btn btn-primary"' + act("sign-step", "2") + ">Continue</button>";
  } else if (s === 2) {
    b = h === "oh-my-pi" ?
      '<div class="callout bad">' + icon("alert") + "<span><b>oh-my-pi is not Anthropic's official client.</b> With a Claude subscription it identifies itself to Anthropic as Claude Code, which Anthropic prohibits and has enforced against. <b>Anthropic may restrict or ban this account</b>, and that affects every use of it, not only Gremlet.</span></div><p>An Anthropic API key works on the same team and carries none of this.</p><label for=\"s-ack\" style=\"font-weight:600\">Type <span class=\"mono\">Anthropic</span> to accept this risk for your own account</label><input id=\"s-ack\" class=\"input\" autocomplete=\"off\" placeholder=\"Anthropic\">" + (state.signErr ? '<div class="err" role="alert">' + icon("alert", "sm") + "Type the provider's name exactly to continue.</div>" : "") + '<p class="help">Your acceptance is recorded in the audit log with this text. Nobody else can accept it for you.</p>' :
      '<div class="callout">' + icon("shield") + "<span><b>" + (h === "Claude Code" ? "Anthropic's terms for Claude subscriptions" : "OpenAI's terms for ChatGPT plans") + ".</b> You sign in yourself, into the unmodified " + h + ". Plan limits assume ordinary, individual use. For heavy unattended use the provider recommends an API key.</span></div><p class=\"muted\" style=\"font-size:12.5px\">Gremlet never sees, stores, or moves this login. It lives in " + h + ' on this worker.</p><label class="check"><input type="checkbox" id="s-terms"' + (state.signOk ? " checked" : "") + act("sign-ok") + "><span>I have read the provider's terms and this is my own account.</span></label>";
    f = '<button class="btn btn-ghost"' + act("sign-step", "1") + '>Back</button><button class="btn btn-primary"' + (h === "oh-my-pi" || state.signOk ? act("sign-ack") : " disabled") + ">Open the sign-in terminal</button>";
  } else if (s === 3) {
    b = '<div class="row" style="font-size:12.5px"><span class="status st-working">' + icon("st-working") + '</span><span class="muted">Connected to atlas. This terminal runs one command, <span class="mono">' + (h === "Claude Code" ? "claude /login" : h === "oh-my-pi" ? "omp login anthropic" : "codex login --device-auth") + "</span>, and closes when it exits.</span></div>" +
      '<div class="term" role="log" aria-label="Sign-in terminal">' + '<span class="d">$ ' + (h === "Codex CLI" ? "codex login --device-auth" : "login") + '</span>\n\nTo sign in, open this page in your browser:\n\n  <a href="#" onclick="return false">https://auth.example.com/device</a>\n\nand enter the code  <span class="g">WDJB-MJHT</span>\n\n<span class="d">Waiting for you to finish in the browser…</span> <span class="cur"></span></div>' +
      '<div class="row" style="flex-wrap:wrap"><button class="btn btn-outline btn-sm"' + act("toast", "Code copied") + ">" + icon("copy", "sm") + 'Copy the code</button><button class="btn btn-outline btn-sm"' + act("toast", "Opens the provider's page in your browser") + ">" + icon("external", "sm") + 'Open the page</button><span class="grow"></span><span class="faint" style="font-size:12px">Nothing typed here is recorded.</span></div>';
    f = '<button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel sign-in</button><button class="btn btn-outline"' + act("sign-step", "4") + ">I finished in the browser</button>";
  } else {
    b = '<div class="empty" style="padding:16px 0">' + icon("st-done") + "<h2>Signed in to " + h + " on atlas</h2><p>mira@gremlet.example · " + (h === "Codex CLI" ? "ChatGPT Pro" : "Claude Max") + ". Teams you are responsible for can run on atlas now.</p></div>";
    f = '<button class="btn btn-primary"' + act("sign-done") + ">Done</button>";
  }
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="si-h"><div class="dlg-h"><h2 id="si-h">Sign in to a harness</h2><span class="grow"></span><span class="steps"><span class="' + (s === 1 ? "on" : "") + '">Account</span>' + icon("right", "sm") + '<span class="' + (s === 2 ? "on" : "") + '">' + (h === "oh-my-pi" ? "Risk" : "Terms") + "</span>" + icon("right", "sm") + '<span class="' + (s >= 3 ? "on" : "") + '">Sign in</span></span></div><div class="dlg-b">' + b + '</div><div class="dlg-f">' + f + "</div></div>";
};
Actions["sign-harness"] = function (a, el) { return false; };
document.addEventListener("change", function (ev) { if (ev.target.id === "s-h") { state.signHarness = ev.target.value; render(); } });
Actions["sign-step"] = function (n) { state.signStep = Number(n); state.signErr = false; };
Actions["sign-ok"] = function (a, el) { state.signOk = el.checked; };
Actions["sign-ack"] = function () {
  var ack = document.getElementById("s-ack");
  if (ack && ack.value.trim() !== "Anthropic") { state.signErr = true; return; }
  state.signStep = 3;
};
Actions["sign-done"] = function () { state.dialog = null; state.signStep = 1; state.signOk = false; state.moveSigned = true; toast("Signed in on atlas"); };
