// Logins belong to workers and API keys to the organization (D67, D70): the logins of a worker's page, the
// sign-in dialog, "Stop using", the organization's API keys, and the credentials block of Usage.
DATA.orgKeys = [
  { harness: "Claude Code", provider: "Anthropic", tail: "sk-ant-…4f2a", added: "Mira on 24 Nov", limit: "No limit seen" },
  { harness: "Codex CLI", provider: "OpenAI", tail: null },
  { harness: "oh-my-pi", provider: "Anthropic", tail: "sk-ant-…4f2a", added: "Mira on 24 Nov", limit: "Rate limited at 11:52, cleared at 11:53" },
  { harness: "oh-my-pi", provider: "OpenAI", tail: null },
];
function keySet(k) { var s = state.keys[k.harness + "/" + k.provider]; return s == null ? !!k.tail : s; }
function orgKey(harness) { return DATA.orgKeys.filter(function (k) { return k.harness === harness && keySet(k); })[0] || null; }
// Who manages a worker's logins: its owner for a personal worker, an owner or admin for a shared one.
function managesLogins(w) { return w.owner ? w.owner === DATA.me : person(DATA.me).role !== "Member"; }
function loginState(w, h) {
  var s = state.logins[w.name + "/" + h.name];
  if (s) return s;
  if (!h.login) return "none";
  if (w.name === "mira-mbp" && h.name === "oh-my-pi" && state.run === "limit") return "limited";
  return h.login.state;
}
function loginLabel(w, h) { return h.login ? h.login.label : h.name === "Codex CLI" ? "ChatGPT Pro" : "Claude Max"; }
function workerNeedsSignIn(w) { return w.harnesses.some(function (h) { var st = loginState(w, h); return (st === "none" || st === "found") && !orgKey(h.name); }); }
function HarnessLogins(w) {
  var mine = managesLogins(w), shared = !w.owner, first = w.owner ? esc(person(w.owner).name.split(" ")[0]) : "";
  var who = shared ? "An owner or admin manages the logins of this worker." : first + " manages the logins of this worker.";
  var rows = w.harnesses.map(function (h) {
    var l = h.login || {}, st = loginState(w, h), key = orgKey(h.name), arg = esc(h.name + "|" + w.name);
    var label = ' <span class="muted">· ' + esc(loginLabel(w, h)) + "</span>";
    var risk = h.name === "oh-my-pi" && st !== "none" ? ' <span class="badge warn" title="oh-my-pi is not this provider\'s official client">At own risk</span>' : "";
    var head, btn = "", d = "";
    if (st === "signed") {
      head = status("done", "Signed in") + label + risk;
      btn = '<button class="btn btn-outline btn-sm"' + act("dialog", "stop-login") + ' data-arg2="' + arg + '">Stop using</button>';
      d = l.used != null ? l.used + "% of the 5-hour window · resets " + l.resets + " (seen " + l.seen + ")." : "Signed in just now. No limit seen yet.";
      if (h.name === "oh-my-pi" && !shared) d += " oh-my-pi keeps its settings with its login, so this user's own oh-my-pi settings also apply to team sessions here.";
    } else if (st === "limited") {
      head = status("waiting", "Limited until " + l.resets) + label + risk;
      btn = '<button class="btn btn-outline btn-sm"' + act("dialog", "stop-login") + ' data-arg2="' + arg + '">Stop using</button>';
      d = "Runs that need this login wait and start again by themselves at " + l.resets + " (seen " + l.seen + "). The organization's key is never used in its place.";
    } else if (st === "found") {
      head = status("done", "Signed in on this computer") + label + risk;
      btn = '<button class="btn btn-outline btn-sm"' + act("dialog", "signin") + ' data-arg2="' + arg + '|use">Use this login</button>';
      d = esc(h.name) + " is already signed in for the user this worker runs as. Gremlet uses the login once the notice is read." + (key ? " Until then runs use the organization's " + key.provider + " API key." : " Until then nothing can run " + esc(h.name) + " here.");
    } else {
      head = key ? status("idle", "Not signed in") + ' <span class="muted">· runs use the organization\'s ' + key.provider + " API key</span>" : status("needs", "Not signed in") + ' <span class="muted">· nothing can run</span>';
      btn = '<button class="btn btn-outline btn-sm"' + act("dialog", "signin") + ' data-arg2="' + arg + '">Sign in</button>';
      d = key ? "" : 'Sign this worker in, or <a class="link" href="' + href("settings/api-keys") + '">set the organization\'s key for ' + esc(h.name) + "</a>.";
    }
    if (!mine) { btn = ""; if (st === "none" && !key) d = "Nothing can run " + esc(h.name) + " here until this worker is signed in or the organization has a key for it."; }
    return '<div class="block-h" style="border-top:1px solid var(--border);border-bottom:0"><h3 class="grow">' + esc(h.name) + ' <span class="faint" style="font-weight:400">' + h.version + " · pinned</span></h3></div>" +
      '<div class="setrow login"><span class="row" style="flex-wrap:wrap;gap:4px 6px">' + head + "</span>" + (btn || "<span></span>") + (d ? '<span class="d">' + d + "</span>" : "") + "</div>";
  }).join("");
  return '<div class="block"><div class="block-h" style="border-bottom:0"><h3 class="grow">Harnesses and their logins</h3></div>' +
    '<p class="block-b muted" style="padding-top:0;font-size:12.5px">' + (shared ? "Every team that runs here uses this login." : "Only " + first + "'s runs are placed here, and they use these logins.") + (mine ? "" : " " + who) + "</p>" + rows + "</div>";
}

// ---- sign a worker in to a harness: the notice, then a terminal that runs one command ----
Dialogs.signin = function (arg) {
  var p = String(arg || "").split("|"), picked = !!p[0];
  var h = picked ? p[0] : state.signHarness || "Codex CLI", wn = p[1] || "atlas", use = p[2] === "use";
  var w = DATA.workers[wn] || DATA.workers.atlas, shared = !w.owner, s = use ? 1 : state.signStep || 1;
  var provider = h === "Codex CLI" ? "OpenAI" : "Anthropic", plan = h === "Codex CLI" ? "ChatGPT Pro" : "Claude Max";
  var key = esc(h + "|" + wn), b, f;
  if (s === 1) {
    b = (picked ? '<dl class="facts"><dt>Harness</dt><dd>' + esc(h) + "</dd><dt>Worker</dt><dd>" + esc(wn) + (shared ? " · shared by the organization" : " · " + esc(person(w.owner).name.split(" ")[0]) + "'s computer") + "</dd></dl>" :
      '<div class="form"><label for="s-h">Harness</label><select id="s-h" class="select">' + ["Codex CLI", "Claude Code", "oh-my-pi"].map(function (x) { return "<option" + (x === h ? " selected" : "") + ">" + x + "</option>"; }).join("") + '</select><span class="lab">Worker</span><span style="padding-top:6px">' + esc(wn) + (shared ? " · shared by the organization" : "") + "</span></div>") +
      (h === "oh-my-pi" ?
        '<div class="callout bad">' + icon("alert") + "<span><b>oh-my-pi is not Anthropic's official client.</b> With a Claude subscription it identifies itself to Anthropic as Claude Code, which Anthropic prohibits and has enforced against. <b>Anthropic may restrict or ban this account</b>, and that affects every use of it, not only Gremlet. An Anthropic API key carries none of this.</span></div>" :
        '<div class="callout">' + icon("shield") + "<span><b>" + (h === "Claude Code" ? "Anthropic's terms for Claude subscriptions" : "OpenAI's terms for ChatGPT plans") + ".</b> " + (use ? "This is the login already on this computer, in the unmodified " + esc(h) + "." : "You sign in yourself, into the unmodified " + esc(h) + ".") + " Plan limits assume ordinary, individual use. For heavy unattended use the provider recommends an API key.</span></div>") +
      (shared ? '<div class="callout warn">' + icon("alert") + "<span><b>Every member's teams that run on " + esc(wn) + " will use this login.</b> The provider treats a subscription as one person's. An API key is recommended for shared workers. <a class=\"link\" href=\"" + href("settings/api-keys") + '">Set the organization\'s key instead</a></span></div>' : "") +
      '<p class="muted" style="font-size:12.5px">Gremlet never sees, stores, or moves this login. It lives where ' + esc(h) + " always keeps it on this computer, and it also works outside Gremlet.</p>" +
      (h === "oh-my-pi" ?
        '<label for="s-ack" style="font-weight:600">Type <span class="mono">Anthropic</span> to accept this risk for the account that is signed in</label><input id="s-ack" class="input" autocomplete="off" placeholder="Anthropic">' + (state.signErr ? '<div class="err" role="alert">' + icon("alert", "sm") + "Type the provider's name exactly to continue.</div>" : "") + '<p class="help">Your acceptance is recorded in the audit log with this text.</p>' :
        '<label class="check"><input type="checkbox" id="s-terms"' + (state.signOk ? " checked" : "") + act("sign-ok") + "><span>I have read the provider's terms.</span></label>");
    f = '<button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><button class="btn btn-primary"' + (h === "oh-my-pi" || state.signOk ? act("sign-ack", (use ? "use|" : "go|") + h + "|" + wn) : " disabled") + ">" + (use ? "Use this login" : "Open the sign-in terminal") + "</button>";
  } else if (s === 2) {
    b = '<div class="row" style="font-size:12.5px;align-items:flex-start"><span class="status st-working">' + icon("st-working") + '</span><span class="muted">Connected to ' + esc(wn) + '. This terminal runs one command, <span class="mono">' + (h === "Claude Code" ? "claude /login" : h === "oh-my-pi" ? "omp login anthropic" : "codex login --device-auth") + "</span>, and closes when it exits.</span></div>" +
      '<div class="term" role="log" aria-label="Sign-in terminal">' + '<span class="d">$ ' + (h === "Claude Code" ? "claude /login" : h === "oh-my-pi" ? "omp login anthropic" : "codex login --device-auth") + '</span>\n\nTo sign in, open this page in your browser:\n\n  <a href="#" onclick="return false">https://auth.example.com/device</a>\n\nand enter the code  <span class="g">WDJB-MJHT</span>\n\n<span class="d">Waiting for you to finish in the browser…</span> <span class="cur"></span></div>' +
      '<div class="row" style="flex-wrap:wrap"><button class="btn btn-outline btn-sm"' + act("toast", "Code copied") + ">" + icon("copy", "sm") + 'Copy the code</button><button class="btn btn-outline btn-sm"' + act("toast", "Opens the provider's page in your browser") + ">" + icon("external", "sm") + 'Open the page</button><span class="grow"></span><span class="faint" style="font-size:12px">Nothing typed here is recorded.</span></div>';
    f = '<button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel sign-in</button><button class="btn btn-outline"' + act("sign-step", "3") + ">I finished in the browser</button>";
  } else {
    b = '<div class="empty" style="padding:16px 0">' + icon("st-done") + "<h2>" + esc(wn) + " is signed in to " + esc(h) + "</h2><p>" + plan + ". " + (shared ? "Every team that runs on " + esc(wn) + " uses this login for " + esc(h) + " from its next run." : "Runs placed on " + esc(wn) + " use it from their next start.") + " It also works on that computer outside Gremlet.</p></div>";
    f = '<button class="btn btn-primary"' + act("sign-done", h + "|" + wn) + ">Done</button>";
  }
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="si-h"><div class="dlg-h"><h2 id="si-h">' + (use ? "Use the " + esc(h) + " login on " + esc(wn) : picked ? "Sign " + esc(wn) + " in to " + esc(h) : "Sign a worker in to a harness") + "</h2>" +
    (use ? "" : '<span class="grow"></span><span class="steps"><span class="' + (s === 1 ? "on" : "") + '">' + (h === "oh-my-pi" ? "Risk" : "Terms") + "</span>" + icon("right", "sm") + '<span class="' + (s >= 2 ? "on" : "") + '">Sign in</span></span>') + '</div><div class="dlg-b">' + b + '</div><div class="dlg-f">' + f + "</div></div>";
};
document.addEventListener("change", function (ev) { if (ev.target.id === "s-h") { state.signHarness = ev.target.value; state.signOk = false; render(); } });
Actions["sign-step"] = function (n) { state.signStep = Number(n); state.signErr = false; };
Actions["sign-ok"] = function (a, el) { state.signOk = el.checked; };
Actions["sign-ack"] = function (arg) {
  var p = arg.split("|"), ack = document.getElementById("s-ack");
  if (ack && ack.value.trim() !== "Anthropic") { state.signErr = true; return; }
  state.signErr = false;
  if (p[0] !== "use") { state.signStep = 2; return; }
  state.logins[p[2] + "/" + p[1]] = "signed"; state.dialog = null; state.signOk = false;
  toast("Gremlet now uses the " + p[1] + " login on " + p[2]);
};
Actions["sign-done"] = function (arg) {
  var p = arg.split("|");
  state.logins[p[1] + "/" + p[0]] = "signed"; state.dialog = null; state.signStep = 1; state.signOk = false; state.signHarness = null; state.moveSigned = true;
  toast(p[1] + " is signed in to " + p[0]);
};

// ---- stop using a login: it stays on the computer ----
Dialogs["stop-login"] = function (arg) {
  var p = String(arg || "Claude Code|atlas").split("|"), h = p[0], wn = p[1], key = orgKey(h);
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="sl-h"><div class="dlg-h"><h2 id="sl-h">Stop using this login?</h2></div><div class="dlg-b">' +
    "<p>Gremlet stops using the " + esc(h) + " login on " + esc(wn) + ". It stays signed in on that computer outside Gremlet.</p>" +
    '<dl class="facts"><dt>From then on</dt><dd>' + (key ? "Runs of " + esc(h) + " on " + esc(wn) + " use the organization's " + key.provider + " API key, which the provider bills per token." : "Nothing can run " + esc(h) + " on " + esc(wn) + " until it is signed in again or the organization has a key for it.") + "</dd>" +
    "<dt>To undo</dt><dd>Use this login again. No new sign-in is needed while it stays on the computer.</dd></dl></div>" +
    '<div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><button class="btn btn-solid"' + act("stop-login-do", h + "|" + wn) + ">Stop using</button></div></div>";
};
Actions["stop-login-do"] = function (arg) { var p = arg.split("|"); state.logins[p[1] + "/" + p[0]] = "found"; state.dialog = null; toast("Gremlet no longer uses the " + p[0] + " login on " + p[1]); };

// ---- the organization's API keys: one per harness, per provider where a harness has several ----
function ApiKeysSettings() {
  var by = {}, order = [];
  DATA.orgKeys.forEach(function (k) { if (!by[k.harness]) { by[k.harness] = []; order.push(k.harness); } by[k.harness].push(k); });
  return '<h2 class="h2">API keys</h2><p class="lead">A worker that is not signed in to a harness uses the organization\'s key for it. Workers created on demand use only these.</p>' +
    order.map(function (h) {
      var unsigned = Object.keys(DATA.workers).filter(function (n) { var w = DATA.workers[n]; return w.harnesses.some(function (x) { var st = loginState(w, x); return x.name === h && (st === "none" || st === "found"); }); });
      return '<div class="block"><div class="block-h"><h3 class="grow">' + esc(h) + "</h3></div>" + by[h].map(function (k) {
        var on = keySet(k), id = esc(k.harness + "/" + k.provider), fresh = state.keys[k.harness + "/" + k.provider] === true && !k.tail;
        return '<div class="setrow"><span class="col"><b style="font-weight:600">' + k.provider + "</b>" + (on ? '<span class="muted mono" style="font-size:12px">' + (fresh ? "sk-…7c1e" : k.tail) + "</span>" : '<span class="muted" style="font-size:12px">No key</span>') + "</span>" +
          '<span class="row">' + (on ? '<button class="btn btn-outline btn-sm"' + act("dialog", "api-key") + ' data-arg2="' + id + '">Replace</button><button class="btn btn-ghost btn-sm"' + act("api-key-remove", k.harness + "/" + k.provider) + ">Remove</button>" : '<button class="btn btn-outline btn-sm"' + act("dialog", "api-key") + ' data-arg2="' + id + '">Add a key</button>') + "</span>" +
          '<span class="d">' + (on ? (fresh ? "Added by you just now. No limit seen yet." : "Added by " + k.added + ". " + k.limit + ".") + (unsigned.length ? " " + unsigned.join(" and ") + (unsigned.length === 1 ? " runs " : " run ") + esc(h) + " on this key." : " Every worker with " + esc(h) + " is signed in, so only workers created on demand use it.") :
            (by[h].length > 1 ? "Needed only for teams that run " + esc(h) + " on " + k.provider + " models." : unsigned.length ? "Without it nothing can run " + esc(h) + " on a worker that is not signed in to it: " + unsigned.join(" and ") + (unsigned.length === 1 ? " is one." : " are.") : "Every worker with " + esc(h) + " is signed in, so nothing waits for it.")) + "</span></div>";
      }).join("") + "</div>";
    }).join("") +
    '<p class="faint" style="font-size:12px">A key is stored encrypted and is not shown again; to change it, replace it. Limits are what the provider last reported. A limited login never falls back to a key by itself. Only owners and admins see this page.</p>';
}
Dialogs["api-key"] = function (arg) {
  var p = String(arg || "Codex CLI/OpenAI").split("/"), k = DATA.orgKeys.filter(function (x) { return x.harness === p[0] && x.provider === p[1]; })[0], on = k && keySet(k);
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="ak-h"><div class="dlg-h"><h2 id="ak-h">' + (on ? "Replace" : "Add") + " the " + esc(p[1]) + " key for " + esc(p[0]) + '</h2></div><div class="dlg-b">' +
    '<label for="ak-v" style="font-weight:600">API key</label><input id="ak-v" class="input mono" type="password" autocomplete="off" placeholder="sk-…"><p class="help">Stored encrypted on this instance and not shown again.</p>' +
    '<p class="muted" style="font-size:12.5px">Workers that are not signed in to ' + esc(p[0]) + " use it from their next run, and the provider bills it per token. A worker that is signed in keeps using its login.</p></div>" +
    '<div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><button class="btn btn-primary"' + act("api-key-save", p[0] + "/" + p[1]) + ">Save the key</button></div></div>";
};
Actions["api-key-save"] = function (id) { state.keys[id] = true; state.dialog = null; state.moveSigned = true; toast("Key saved for " + id.split("/")[0]); };
Actions["api-key-remove"] = function (id) { var was = state.keys[id]; state.keys[id] = false; toast("Key removed. Workers that are not signed in to " + id.split("/")[0] + " cannot run it.", function () { state.keys[id] = was; }); };

// ---- Usage: the credentials that paid ----
function UsageCredentials() {
  var row = function (name, sub, mid, right) { return '<div class="setrow" style="grid-template-columns:minmax(0,1fr) minmax(120px,200px) auto"><span class="col"><b style="font-weight:600">' + name + '</b><span class="muted" style="font-size:12px">' + sub + "</span></span>" + mid + '<span class="faint" style="font-size:12px">' + right + "</span></div>"; };
  var rows = "";
  Object.keys(DATA.workers).forEach(function (n) {
    var w = DATA.workers[n];
    w.harnesses.forEach(function (h) {
      var st = loginState(w, h), l = h.login || {};
      if (st !== "signed" && st !== "limited") return;
      var used = st === "limited" ? 100 : l.used;
      rows += row(esc(n) + " · " + esc(loginLabel(w, h)), esc(h.name) + " · this worker's login", '<span class="col" style="gap:4px"><span class="meter' + (used >= 100 ? " bad" : "") + '"><i style="width:' + (used == null ? 0 : used) + '%"></i></span><span class="faint num" style="font-size:12px">' + (used == null ? "No limit seen yet" : st === "limited" ? "Limited until " + l.resets : used + "% of the 5-hour window · resets " + l.resets) + "</span></span>", l.seen ? "seen " + l.seen : "");
    });
  });
  var seen = {};
  DATA.orgKeys.filter(keySet).forEach(function (k) {
    if (seen[k.provider]) return; seen[k.provider] = true;
    var hs = DATA.orgKeys.filter(function (x) { return x.provider === k.provider && keySet(x); }).map(function (x) { return x.harness; });
    rows += row("Organization · " + k.provider + " API key", esc(hs.join(" and ")) + " · billed by the provider", '<span class="faint" style="font-size:12px">' + (k.limit || "No limit seen yet") + "</span>", '<a class="link" href="' + href("settings/api-keys") + '">API keys</a>');
  });
  return '<section><div class="sec-h">Credentials</div><div class="block">' + rows + "</div>" +
    '<p class="faint" style="font-size:12px;margin-top:8px">Limits are what the harness last reported. An account used outside Gremlet moves without Gremlet seeing it.</p></section>';
}
// The one ask that names a missing credential: either fix clears it, for whoever manages the worker's logins.
function SigninActs() { return '<a class="btn btn-outline" href="' + href("settings/api-keys") + '">Set the key</a><button class="btn btn-primary"' + act("dialog", "signin") + ' data-arg2="Codex CLI|atlas">Sign in</button>'; }
