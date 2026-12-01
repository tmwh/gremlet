// ---- the desktop app's own screens, Add worker as the web client has it, and More on a phone ----
var ORIGIN = "https://" + HOST;
var FINGERPRINT = "SHA256:Kq3vN8dW2mXr5TzLb0YpQe7HcJ1uAfGs9oViRkt8Zc4";
function awq(k) { return state.addW && state.addW[k] !== undefined ? state.addW[k] : state.q[k] || ""; }
Actions.aw = function (a) { var p = a.split("="); state.addW = state.addW || {}; state.addW[p[0]] = p[1] || ""; };
Actions["aw-close"] = function () { state.dialog = null; state.addW = null; };
function awPre(text) { return '<pre class="aw-pre"><code>' + esc(text) + "</code></pre>"; }
function awErr(text) { return '<p class="auth-err" role="alert">' + icon("alert", "sm") + "<span>" + text + "</span></p>"; }

// Pairing a computer with a code: the same three steps in the dialog and on the page the CLI's link opens.
function PairComputer(inDialog) {
  var pw = awq("pw") || (!inDialog && state.q.code ? "preview" : ""), code = state.q.code || "K7Q4-MXAB";
  var close = inDialog ? '<button class="btn btn-ghost"' + act("aw-close") + ">" + (pw === "paired" || pw === "online" || pw === "removed" || pw === "remove-fail" ? "Done" : "Close") + "</button>" : '<a class="btn btn-ghost" href="' + href("workers") + '">Back to workers</a>';
  if (pw === "paired" || pw === "online" || pw === "remove-fail" || pw === "removed") {
    return {
      body: pw === "removed" ? '<p role="status">mira-mbp was removed. Nothing runs on it.</p>' :
        '<div class="col" style="gap:4px" role="status"><h3 class="aw-h3">Paired as your personal worker</h3><p class="mono" style="font-size:13px">mira-mbp</p><p class="muted">' + (pw === "online" ? "Online" : "Start it on that computer with <code class=\"mono\">gremlet worker run</code>.") + "</p></div>" +
        "<p>Check that the terminal printed this key fingerprint. If it did not, the code came from another machine: remove it now.</p>" + awPre(FINGERPRINT) +
        (pw === "remove-fail" ? awErr("Could not remove the worker. Try again.") : "") +
        '<p class="faint" style="font-size:12px">It runs nothing until it is signed in to a harness. ' + '<a class="link" href="' + href("worker/mira-mbp") + '">Open mira-mbp</a></p>',
      foot: close + '<span class="grow"></span>' + (pw === "removed" ? "" : '<button class="btn btn-solid"' + act("aw", "pw=removed") + ">Remove this worker</button>"),
    };
  }
  if (pw === "preview" || pw === "confirm-fail") {
    var ok = awq("ok") === "1" || pw === "confirm-fail";
    return {
      body: '<div class="col" style="gap:4px"><h3 class="aw-h3">Is this your computer?</h3><p>The code ' + esc(code) + " belongs to <b>mira-mbp</b> (macos · aarch64).</p></div>" +
        "<p>Check that its terminal printed this key fingerprint beside the code. If it did not, the code came from another machine: do not confirm it.</p>" + awPre(FINGERPRINT) +
        '<div class="auth-f"><label for="aw-name">Worker name</label><input id="aw-name" class="input" value="mira-mbp" autocomplete="off" spellcheck="false"><small>What Workers lists it as. It starts as the computer\'s host name.</small></div>' +
        '<label class="check"><input type="checkbox"' + (ok ? " checked" : "") + act("aw", "ok=" + (ok ? "" : "1")) + "><span>I am setting this computer up right now.</span></label>" +
        '<p class="muted">Confirming makes it your personal worker. The code expires at 14:20.</p>' +
        (pw === "confirm-fail" ? awErr("Could not confirm the code. Check it and try again.") : ""),
      foot: '<button class="btn btn-ghost"' + act("aw", "pw=") + '>Use another code</button><span class="grow"></span><button class="btn btn-primary"' + (ok ? act("aw", "pw=paired") : " disabled") + ">Confirm pairing</button>",
    };
  }
  return {
    body: '<p class="muted">The computer becomes your personal worker. Only your teams run there, as your user, and their agents are not confined to their workspaces.</p>' +
      "<p>With the Gremlet CLI installed, run this in a terminal on that computer:</p>" + awPre("gremlet worker pair --server '" + ORIGIN + "'") +
      "<p>It prints a code and a link. Open the link, or enter the code here.</p>" +
      '<div class="auth-f"><label for="aw-code">Pairing code</label><input id="aw-code" class="input mono" placeholder="K7Q4-MXAB" autocomplete="off" autocapitalize="characters" spellcheck="false"' + (pw ? ' value="K7Q4-MXAB"' : "") + "></div>" +
      (pw === "none" ? awErr("No computer is waiting with this code. It may have expired or been used: run gremlet worker pair again for a new one.") : pw === "fail" ? awErr("Could not look up the code. Check it and try again.") : ""),
    foot: close + '<span class="grow"></span><button class="btn btn-primary"' + act("aw", "pw=preview") + ">Look up the computer</button>",
  };
}

// A shared worker: an enrollment token that works once and lasts 10 minutes.
function ServerEnrollment() {
  var tk = awq("tk"), close = '<button class="btn btn-ghost"' + act("aw-close") + ">" + (tk === "added" || tk === "online" ? "Done" : "Close") + "</button>";
  if (tk === "added" || tk === "online") return {
    body: '<div class="col" style="gap:4px" role="status"><h3 class="aw-h3">Worker added</h3><p class="mono" style="font-size:13px">atlas-2</p><p class="muted">' + (tk === "online" ? "Online" : "Registered. Start the worker with <code class=\"mono\">gremlet worker run</code>.") + "</p></div>",
    foot: close,
  };
  if (tk === "made" || tk === "copied" || tk === "copy-fail" || tk === "revoke-fail" || tk === "retry" || tk === "used") {
    var live = tk !== "used";
    return {
      body: (live ? "<p>With the Gremlet CLI installed on the other machine, save the token in a private file named <code class=\"mono\">gremlet-enrollment-token</code> with mode 600. Use a text editor, not your shell.</p>" +
        '<div class="row" style="gap:10px;flex-wrap:wrap"><button class="btn btn-outline"' + act("aw", "tk=copied") + ">" + icon("copy", "sm") + "Copy token</button>" + (tk === "copied" ? '<span class="muted" role="status">Token copied.</span>' : "") + "</div>" +
        "<p>Run this in the directory containing the token file:</p>" + awPre("gremlet worker enroll --server '" + ORIGIN + "' --token-file ./gremlet-enrollment-token") +
        '<p class="muted">Delete the token file after enrolling, then run <code class="mono">gremlet worker run</code>. You cannot copy the token again after you close this dialog.</p>' : "") +
        '<p class="row" role="status" style="gap:8px">' + statusIcon("working") + "<span>" + (live ? "Waiting for the worker…" : "Token used. Waiting for the worker to appear…") + "</span></p>" +
        (tk === "retry" ? '<p class="muted">Could not check enrollment. Retrying…</p>' : "") +
        (tk === "copy-fail" ? awErr("Could not copy the token. Check clipboard permissions.") : tk === "revoke-fail" ? awErr("Could not revoke the token. Try again.") : ""),
      foot: close + '<span class="grow"></span>' + (live ? '<button class="btn btn-solid"' + act("aw", "tk=revoked") + ">Revoke token</button>" : ""),
    };
  }
  return {
    body: "<p>A token adds a shared worker: every team in the organization can run on it, and it runs each attempt in a container. That needs Linux with Docker. For your own Mac or Windows computer, choose This computer: a token would add a worker that never runs anything there.</p>" +
      (tk === "revoked" ? '<p class="muted" role="status">The token was revoked.</p>' : tk === "expired" ? '<p class="muted" role="status">The token expired.</p>' : "") +
      '<p class="muted">Create a token for a machine you trust. It can enroll one worker for your organization and expires after 10 minutes.</p>' +
      '<div class="auth-f"><label for="aw-pool">Worker pool (optional)</label><input id="aw-pool" class="input" maxlength="100"></div>' +
      (tk === "fail" ? awErr("Could not create an enrollment token. Try again.") : ""),
    foot: close + '<span class="grow"></span><button class="btn btn-primary"' + act("aw", "tk=made") + ">Create enrollment token</button>",
  };
}

Dialogs.pair = function () {
  var member = state.q.as === "member", app = state.q.app === "1", way = member ? "pair" : awq("way") || "pair";
  var ways = [["pair", "This computer", "Your personal worker. Your teams run on it, as your user."], ["token", "A shared Linux server", "Every team can run on it, each attempt in a container."]];
  var pick = member ? "" : '<fieldset class="aw-ways"><legend class="sr">What to add</legend>' + ways.map(function (w) {
    return '<label class="aw-way' + (way === w[0] ? " on" : "") + '"><span class="row" style="gap:8px"><input type="radio" name="aw-way"' + (way === w[0] ? " checked" : "") + act("aw", "way=" + w[0]) + "><b>" + w[1] + "</b></span><small>" + w[2] + "</small></label>";
  }).join("") + "</fieldset>";
  var part = way === "token" ? ServerEnrollment() : app ? {
    body: '<p class="muted">The desktop app pairs this computer for you.</p>',
    foot: '<button class="btn btn-ghost"' + act("aw-close") + '>Close</button><span class="grow"></span><a class="btn btn-primary" href="' + href("this-computer", { ph: "not_paired" }) + '">Pair this computer</a>',
  } : PairComputer(true);
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="aw-h"><div class="dlg-h"><h2 id="aw-h">Add worker</h2></div><div class="dlg-b col aw-b"><p class="muted">Connect a machine that can run agents for your organization.</p>' + pick + part.body + '</div><div class="dlg-f">' + part.foot + "</div></div>";
};

// The page the CLI's link opens: /workers/pair?code=K7Q4-MXAB
function PairPage() {
  var part = PairComputer(false);
  return '<header class="vh"><h1>Pair a computer</h1></header><div class="page"><div class="page-in"><div class="block aw-page"><div class="col aw-b">' + part.body + '</div><div class="row aw-foot">' + part.foot + "</div></div></div></div>";
}
(function () { var base = Screens.workers.render; Screens.workers.render = function (args) { return args && args[0] === "pair" ? PairPage() : base.apply(this, arguments); }; })();

// ---- the desktop app before the shell: the instance, then sign-in inside the app ----
function DesktopInstance() {
  var bad = state.q.st === "bad";
  return AuthPage("Connect to your instance", "Enter the address of the Gremlet instance your organization runs. You can change it later in Settings.",
    authField("di-url", "Instance address", "url", bad ? "gremlet" : null, bad ? { bad: "“gremlet” is not an instance address; use something like https://gremlet.example.com" } : null, ' placeholder="https://gremlet.example.com" autocomplete="off" spellcheck="false"' + (bad ? ' aria-invalid="true"' : "")) +
    '<button class="btn btn-primary auth-go"' + act("go", "desktop/sign-in") + ">Continue</button>", "The desktop app");
}
function DesktopSignIn() {
  var st = state.q.st || "";
  return AuthPage("Sign in", "Sign in to " + ORIGIN + ".",
    authField("ds-email", "Email", "email", st ? "mira@example.org" : null, null, ' autocomplete="username"') +
    authField("ds-pass", "Password", "password", st ? "correct horse" : null, null, ' autocomplete="current-password"') +
    (st === "wrong" ? authErr("the email or the password is wrong") : st === "token" ? authErr("The instance did not return a session token.") : "") +
    '<button class="btn btn-primary auth-go"' + act("go", "this-computer") + ">Sign in</button>", "The desktop app · " + HOST);
}

// ---- This computer: the embedded worker, the pairing that waits, the account, the instance ----
function tcCard(title, lead, inner) { return '<div class="block"><div class="block-h"><h3>' + title + '</h3></div><div class="tc-b"><p class="muted">' + lead + "</p>" + inner + "</div></div>"; }
function tcFacts(rows) { return rows.length ? '<dl class="tc-dl">' + rows.map(function (r) { return "<div><dt>" + r[0] + '</dt><dd class="mono">' + esc(r[1]) + "</dd></div>"; }).join("") + "</dl>" : ""; }
Screens["this-computer"] = {
  title: "This computer",
  render: function () {
    var ph = state.q.ph || "online", out = state.q.so === "1", head = '<header class="vh"><h1>This computer</h1></header>';
    if (state.q.web === "1") return head + '<div class="page"><div class="page-in"><p class="muted">This screen is only available in the Gremlet desktop app.</p></div></div>';
    var P = {
      not_paired: ["Not paired", null, "", false],
      revoked: ["Not paired", null, "The platform revoked this computer. Pair it again.", false],
      pairing: ["Waiting for confirmation", "needs", "", false],
      connecting: ["Connecting", "working", "", true],
      online: ["Online", "done", "", true],
      offline: ["Offline", "paused", "", true],
      stopped: ["Offline", "paused", "The worker was stopped.", true],
      unknown: ["Offline", "paused", "The platform does not know this worker. Pair this computer again.", true],
      replaced: ["Offline", "paused", "Another process connected as this worker and took over.", true],
      elsewhere: ["Running elsewhere", null, "Another process, such as <code class=\"mono\">gremlet worker run</code>, is running this computer's worker.", false],
    }[ph];
    var worker = ph === "loading" || !P ? '<p class="muted" role="status">Loading…</p>' :
      (P[1] ? status(P[1], P[0]) : '<span class="badge">' + P[0] + "</span>") + (P[2] ? "<p>" + P[2] + "</p>" : "") +
      tcFacts(P[3] ? [["Instance", ORIGIN], ["Worker id", "wrk_01JE4Q7M2X"], ["Key fingerprint", FINGERPRINT]] : []) +
      (ph === "not_paired" || ph === "revoked" ? '<a class="btn btn-primary" href="' + href("this-computer", { ph: "pairing" }) + '">Pair this computer</a>' : "") +
      (state.q.pe === "start" ? awErr("a pairing is already waiting for confirmation") : "");
    var pairing = ph !== "pairing" ? "" : tcCard("Pair this computer", "Check these details, then confirm. This computer becomes your personal worker.",
      tcFacts([["Computer", "mira-mbp"], ["Key fingerprint", FINGERPRINT], ["Pairing id", "pair_01JE4QA9KD"]]) +
      '<div class="callout warn">' + icon("alert") + "<span>Agents that run on your own computer run as your operating-system user and are not confined to their workspaces. They can read and change anything you can.</span></div>" +
      '<div class="row" style="gap:8px;flex-wrap:wrap">' + (out ? '<button class="btn btn-primary" disabled>Confirm pairing</button>' : '<a class="btn btn-primary" href="' + href("this-computer", { ph: "connecting" }) + '">Confirm pairing</a>') + '<a class="btn btn-outline" href="' + href("this-computer", { ph: "not_paired" }) + '">Cancel pairing</a></div>');
    var account = out ? "" : tcCard("Account", "Signed in as mira@example.org.", '<a class="btn btn-outline" href="' + href("desktop/sign-in") + '">Sign out</a>');
    var instance = tcCard("Instance", "This app is connected to " + ORIGIN + ".", '<div class="auth-f" style="align-self:stretch;max-width:420px"><label for="tc-url">Instance address</label><input id="tc-url" class="input" type="url" value="' + ORIGIN + '" placeholder="https://gremlet.example.com" autocomplete="off" spellcheck="false"></div><button class="btn btn-primary"' + act("toast", "Address saved") + ">Save address</button>");
    return head + '<div class="page"><div class="page-in stack-v" style="max-width:720px">' + tcCard("Worker", "The worker on this computer keeps running in the menu bar when you close the window.", worker) + pairing + account + instance + "</div></div>";
  },
};

// The tray as the app has it: the worker's state, open, quit.
function TrayBuilt() {
  var label = { not_paired: "Not paired", pairing: "Waiting for confirmation", connecting: "Connecting", offline: "Offline", elsewhere: "Running elsewhere" }[state.q.ph] || "Online";
  return '<div class="tray" role="menu" aria-label="Gremlet tray menu, as built"><div class="mi" role="menuitem" aria-disabled="true" style="grid-template-columns:minmax(0,1fr)"><span class="muted">This computer: ' + label + "</span></div><hr>" +
    '<a class="mi" role="menuitem" style="grid-template-columns:minmax(0,1fr)" href="' + href("inbox") + '"><span><b>Open Gremlet</b></span></a><button class="mi" role="menuitem" style="grid-template-columns:minmax(0,1fr)"' + act("toast", "The app quits. The worker on this computer stops with it.") + "><span><b>Quit Gremlet</b></span></button></div>";
}
(function () { var base = Screens.desktop.render; Screens.desktop.render = function (args) { return args && args[0] === "instance" ? DesktopInstance() : args && args[0] === "sign-in" ? DesktopSignIn() : base.apply(this, arguments); }; })();

// ---- More on a phone, in the web client's three groups ----
Screens.more = {
  title: "More",
  render: function () {
    var member = state.q.as === "member", inst = state.q.inst || "installed", so = state.q.so || "";
    var link = function (path, ic, label, sub) { return '<a class="setrow" style="grid-template-columns:20px minmax(0,1fr) 16px" href="' + href(path) + '">' + icon(ic) + '<span class="col"><b style="font-weight:600">' + label + "</b>" + (sub ? '<span class="muted" style="font-size:13px">' + sub + "</span>" : "") + "</span>" + icon("right", "sm") + "</a>"; };
    var group = function (label, rows) { return '<section class="col" style="gap:6px"><div class="sec-h" style="margin:0">' + label + '</div><div class="block">' + rows + "</div></section>"; };
    var how = { installed: "Installed on this device.", prompt: "Opens on its own, like any app on this device.", iphone: "In Safari, tap Share, then Add to Home Screen.", insecure: "Installing needs HTTPS with a certificate this device trusts.", menu: "Use your browser’s menu: Install app, or Add to Home Screen." }[inst] || "Installed on this device.";
    return '<header class="vh"><h1>More</h1></header><div class="page"><div class="page-in stack-v" style="gap:16px"><div class="row" style="gap:12px">' + personAv(viewer(), 44) + '<div class="col"><b style="font-weight:600;font-size:16px">' + esc(person(viewer()).name) + '</b><span class="muted">' + person(viewer()).role + " · Gremlet HQ</span></div></div>" +
      group("Workspace", link("projects", "folder", "Projects") + link("drive", "drive", "Drive", "Files of Gremlet HQ, its projects, its teams, and yours") + link("usage", "gauge", "Usage", "Core team is at 80% of its week") + link("settings/notifications", "bell", "Notifications", "What reaches your devices") + link("settings/api-keys", "key", "Accounts", "Harness sign-ins and API keys, in Settings") + link("settings", "gear", "Settings")) +
      group("All teams", member ? '<p class="sx-note muted">Only owners and admins can pause every team at once.</p>' : '<button class="setrow" style="grid-template-columns:20px minmax(0,1fr);width:100%;color:var(--destructive)"' + act("dialog", "stop-all") + ">" + icon("pause") + '<span class="col"><b style="font-weight:600">Pause all teams</b><span class="muted" style="font-size:13px">Stops every run in Gremlet HQ</span></span></button>') +
      group("This device", '<div class="setrow" style="grid-template-columns:20px minmax(0,1fr) auto">' + icon("download") + '<span class="col"><b style="font-weight:600">Install the app</b><span class="muted" style="font-size:13px">' + how + "</span></span>" + (inst === "prompt" ? '<button class="btn btn-primary btn-sm"' + act("toast", "The browser asks where to install it") + ">Install</button>" : "<span></span>") + "</div>" +
        link("settings/notifications", "bell", "Push notifications", inst === "installed" || inst === "prompt" ? "On for this phone" : inst === "iphone" ? "On an iPhone, add Gremlet to the Home Screen first" : "Off on this device") +
        link("settings/appearance", "sun", "Theme", "Soot · follows the system") +
        (so === "busy" ? '<div class="setrow" style="grid-template-columns:20px minmax(0,1fr)">' + icon("arrow") + '<span class="muted" role="status">Signing out…</span></div>' :
          '<a class="setrow" style="grid-template-columns:20px minmax(0,1fr)" href="' + href("sign-in") + '">' + icon("arrow") + '<span class="col"><b style="font-weight:600">Sign out</b><span class="muted" style="font-size:13px">On this device only</span></span></a>') +
        (so === "fail" ? '<p class="sx-note" role="alert" style="color:var(--destructive)">Could not sign out. Try again.</p>' : "")) + "</div></div>";
  },
};
