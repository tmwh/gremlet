// Logins belong to workers and API keys to the organization (D67, D70): the logins of a worker's page, the
// sign-in dialog, "Stop using", the organization's API keys, and the credentials block of Usage.
// The organization holds one key per harness. oh-my-pi runs several providers' models, so its key names its provider.
DATA.orgKeys = [
  { harness: "Claude Code", provider: "Anthropic", tail: "sk-ant-…4f2a", added: "Mira on 24 Nov", limit: "No limit seen" },
  { harness: "Codex CLI", provider: "OpenAI", tail: null },
  { harness: "oh-my-pi", provider: "Anthropic", named: true, tail: "sk-ant-…9d07", added: "Mira on 24 Nov", limit: "Rate limited at 11:52, cleared at 11:53" },
];
var PROVIDERS = { anthropic: "Anthropic", openai: "OpenAI", xai: "xAI", google: "Google" };
function keyFor(harness) { return DATA.orgKeys.filter(function (k) { return k.harness === harness; })[0] || null; }
// The run state "container" is the organization without a key for oh-my-pi.
function keySet(k) { var s = state.keys[k.harness]; return s == null ? !!k.tail && !(k.harness === "oh-my-pi" && state.run === "container") : s; }
function orgKey(harness) { var k = keyFor(harness); return k && keySet(k) ? k : null; }
// Who manages a worker's logins: its owner for a personal worker, an owner or admin for a shared one.
function managesLogins(w) { return w.owner ? w.owner === DATA.me : person(DATA.me).role !== "Member"; }
// Settings, Security: an admin can forbid subscription logins through clients that are not the provider's own (GOV-11).
function orgForbids() { return state.unofficial === "forbidden" || state.q.login === "forbidden"; }
function workerOnline(w) { return w.state === "online" && !(state.q.login === "offline" && state.route.name === "worker"); }
// A login is signed in, limited, found on the machine and not used yet, expired, unknown (the worker could not read it),
// blocked by the organization, or absent. ?login=expired|unknown shows those two on the worker's first signed-in harness.
function loginState(w, h) {
  var s = state.logins[w.name + "/" + h.name];
  var base = s || (!h.login ? "none" : w.name === "mira-mbp" && h.name === "oh-my-pi" && state.run === "limit" ? "limited" : h.login.state);
  if (h.name === "oh-my-pi" && orgForbids() && (base === "signed" || base === "limited")) return "blocked";
  if ((state.q.login === "expired" || state.q.login === "unknown") && base === "signed" && state.route.name === "worker" &&
    w.harnesses.filter(function (x) { return x.login && x.login.state === "signed"; })[0] === h) return state.q.login;
  return base;
}
// oh-my-pi's login cannot serve a run in a container, so a worker that runs attempts in containers runs oh-my-pi on the
// organization's key only: no sign-in, no provider step.
function keyOnly(w, harness) { return harness === "oh-my-pi" && w.isolation === "Containers"; }
function keyOnlyWorkers() { return Object.keys(DATA.workers).filter(function (n) { var w = DATA.workers[n]; return w.harnesses.some(function (x) { return keyOnly(w, x.name); }); }); }
function loginPays(st) { return st === "signed" || st === "limited"; }
// The providers of oh-my-pi on a worker: the ones it is signed in to on that machine, then the ones Gremlet can sign it in to.
var OMP_SIGNS_IN = ["Anthropic", "OpenAI"], OMP_PLANS = { Anthropic: "Claude Max", OpenAI: "ChatGPT Pro", xAI: "SuperGrok" };
function ompProviders(w) {
  var h = w.harnesses.filter(function (x) { return x.name === "oh-my-pi"; })[0], l = h && h.login, list = [];
  if (l) { list.push([l.provider || "Anthropic", l.label, true]); (l.others || []).forEach(function (o) { list.push([o[0], o[1], true]); }); }
  if (state.ompProvider[w.name] && !list.some(function (x) { return x[0] === state.ompProvider[w.name]; })) list.push([state.ompProvider[w.name], OMP_PLANS[state.ompProvider[w.name]], true]);
  OMP_SIGNS_IN.forEach(function (p) { if (!list.some(function (x) { return x[0] === p; })) list.push([p, null, false]); });
  return list;
}
function ompInUse(w) { var h = w.harnesses.filter(function (x) { return x.name === "oh-my-pi"; })[0]; return state.ompProvider[w.name] || (h && h.login && h.login.provider) || "Anthropic"; }
function ompOnMachine(w) { return ompProviders(w).filter(function (x) { return x[2]; }); }
function sayList(a) { return a.length < 2 ? a.join("") : a.slice(0, -1).join(", ") + " and " + a[a.length - 1]; }
function loginLabel(w, h) {
  if (h.name === "oh-my-pi") { var p = ompInUse(w); return p + " · " + (OMP_PLANS[p] || "subscription"); }
  return h.login ? h.login.label : h.name === "Codex CLI" ? "ChatGPT Pro" : "Claude Max";
}
function workerNeedsSignIn(w) { return w.harnesses.some(function (h) { return !keyOnly(w, h.name) && !loginPays(loginState(w, h)) && !orgKey(h.name); }); }
function workerNeedsKey(w) { return w.harnesses.some(function (h) { return keyOnly(w, h.name) && !orgKey(h.name); }); }
function HarnessLogins(w) {
  var mine = managesLogins(w), shared = !w.owner, first = w.owner ? esc(person(w.owner).name.split(" ")[0]) : "";
  var who = shared ? "An owner or admin manages the logins of this worker." : first + " manages the logins of this worker.";
  var dis = workerOnline(w) ? "" : " disabled";
  var rows = w.harnesses.map(function (h) {
    var l = h.login || {}, st = loginState(w, h), key = orgKey(h.name), arg = esc(h.name + "|" + w.name), forbid = h.name === "oh-my-pi" && orgForbids();
    var label = ' <span class="muted">· ' + esc(loginLabel(w, h)) + "</span>";
    var risk = h.name === "oh-my-pi" && st !== "none" ? ' <span class="badge warn" title="oh-my-pi is not this provider\'s official client">At own risk</span>' : "";
    var until = key ? " Until then runs use the organization's " + key.provider + " API key." : " Until then nothing can run " + esc(h.name) + " here.";
    var signBtn = '<button class="btn btn-outline btn-sm"' + dis + act("dialog", "signin") + ' data-arg2="' + arg + '">Sign in</button>';
    var stopBtn = '<button class="btn btn-outline btn-sm"' + act("dialog", "stop-login") + ' data-arg2="' + arg + '">Stop using</button>';
    var head, btn = "", d = "";
    var omp = h.name === "oh-my-pi", here = omp ? ompOnMachine(w) : [], others = here.filter(function (x) { return x[0] !== ompInUse(w); }).map(function (x) { return x[0]; });
    var moved = omp && state.ompProvider[w.name] && state.ompProvider[w.name] !== l.provider;
    if (keyOnly(w, h.name)) {
      head = key ? status("idle", "Organization key only") + ' <span class="muted">· runs use the organization\'s ' + key.provider + " API key</span>" : status("needs", "Organization key only") + ' <span class="muted">· oh-my-pi needs an organization key in a container</span>';
      d = "oh-my-pi's login cannot serve a run in a container, so " + esc(w.name) + " runs oh-my-pi on the organization's key and nobody signs in here. " + (key ? "To run it on a subscription, run the team on a personal worker without a container." : (mine ? '<a class="link" href="' + href("settings/api-keys") + '">Add an organization key for oh-my-pi</a>' : "Add an organization key for oh-my-pi") + ", or run the team on a personal worker without a container.");
    } else if (st === "signed") {
      head = status("done", "Signed in") + label + risk;
      btn = others.length ? '<span class="lbtns"><button class="btn btn-outline btn-sm"' + dis + act("dialog", "signin") + ' data-arg2="' + arg + '|use">Change provider</button>' + stopBtn + "</span>" : stopBtn;
      d = l.used != null && !moved ? l.used + "% of the 5-hour window · resets " + l.resets + " (seen " + l.seen + ")." : "In use since just now. No limit seen yet.";
      if (others.length) d += " oh-my-pi is also signed in to " + sayList(others) + " on this computer. Gremlet uses one provider's login at a time.";
      if (h.name === "oh-my-pi" && !shared) d += " oh-my-pi keeps its settings with its login, so this user's own oh-my-pi settings also apply to team sessions here.";
    } else if (st === "limited") {
      head = status("waiting", "Limited until " + l.resets) + label + risk;
      btn = stopBtn;
      d = "Runs that need this login wait and start again by themselves at " + l.resets + " (seen " + l.seen + "). The organization's key is never used in its place.";
    } else if (st === "blocked") {
      head = status("paused", "Not used") + ' <span class="muted">· this organization forbids subscription logins through unofficial clients</span>';
      btn = stopBtn;
      d = "The login stays on this computer. " + (key ? "New runs of " + esc(h.name) + " here use the organization's " + key.provider + " API key." : "Nothing new can run " + esc(h.name) + " here until the organization has a key for it.");
    } else if (st === "expired") {
      head = status("needs", "Sign-in expired") + label + risk;
      btn = signBtn;
      d = esc(h.name) + " was signed in on " + esc(w.name) + " and no longer is. Sign in again." + until;
    } else if (st === "unknown") {
      head = status("idle", "Sign-in state unknown") + label;
      btn = signBtn;
      d = esc(w.name) + " could not read this login when it last checked. Signing in again settles it." + until;
    } else if (st === "found") {
      head = status("done", "Signed in on this computer") + (omp && here.length > 1 ? ' <span class="muted">· ' + sayList(here.map(function (x) { return x[0]; })) + "</span>" : label) + risk;
      btn = forbid ? "" : '<button class="btn btn-outline btn-sm"' + dis + act("dialog", "signin") + ' data-arg2="' + arg + '|use">Use this login</button>';
      d = forbid ? "Gremlet does not use it: this organization forbids subscription logins through unofficial clients." :
        esc(h.name) + " is already signed in for the user this worker runs as. Gremlet uses the login once the notice is read." + until;
    } else {
      head = key ? status("idle", "Not signed in") + ' <span class="muted">· runs use the organization\'s ' + key.provider + " API key</span>" : status("needs", "Not signed in") + ' <span class="muted">· nothing can run</span>';
      btn = forbid ? "" : signBtn;
      d = forbid ? "A subscription login cannot be added: this organization forbids them through unofficial clients." + (key ? "" : ' <a class="link" href="' + href("settings/api-keys") + '">Set the organization\'s key for ' + esc(h.name) + "</a>.") :
        key ? "" : 'Sign this worker in, or <a class="link" href="' + href("settings/api-keys") + '">set the organization\'s key for ' + esc(h.name) + "</a>.";
    }
    if (!mine) { btn = ""; if (st === "none" && !key && !keyOnly(w, h.name)) d = "Nothing can run " + esc(h.name) + " here until this worker is signed in or the organization has a key for it."; }
    return '<div class="block-h" style="border-top:1px solid var(--border);border-bottom:0"><h3 class="grow">' + esc(h.name) + ' <span class="faint" style="font-weight:400">' + h.version + " · pinned</span></h3></div>" +
      '<div class="setrow login"><span class="row" style="flex-wrap:wrap;gap:4px 6px">' + head + "</span>" + (btn || "<span></span>") + (d ? '<span class="d">' + d + "</span>" : "") + "</div>";
  }).join("");
  return '<div class="block"><div class="block-h" style="border-bottom:0"><h3 class="grow">Harnesses and their logins</h3></div>' +
    '<p class="block-b muted" style="padding-top:0;font-size:12.5px">' + (shared ? "Every team that runs here uses this login." : "Only " + first + "'s runs are placed here, and they use these logins.") + (mine ? "" : " " + who) + (mine && dis ? " <b style=\"font-weight:600;color:var(--foreground)\">Signing in needs this worker online.</b>" : "") + "</p>" + rows + "</div>";
}

// ---- sign a worker in to a harness: the provider where a harness has several, the notice, then a terminal that runs one command ----
var NOTICE_VERSION = 3;
function signCommand(h, provider) { return h === "Claude Code" ? "claude auth login" : h === "oh-my-pi" ? "omp login " + (provider === "OpenAI" ? "openai-codex" : String(provider || "anthropic").toLowerCase()) : "codex login --device-auth"; }
Dialogs.signin = function (arg) {
  var p = String(arg || "").split("|"), picked = !!p[0];
  var h = picked ? p[0] : state.signHarness || "Codex CLI", wn = p[1] || "atlas", use = p[2] === "use";
  var forKey = h + "|" + wn + "|" + (use ? "use" : "");
  if (state.signFor !== forKey) { state.signFor = forKey; state.signStep = 1; state.signOk = false; state.signErr = false; state.signProvider = p[3] || null; state.signPick = ""; }
  var w = DATA.workers[wn] || DATA.workers.atlas, shared = !w.owner, s = state.signStep || 1, omp = h === "oh-my-pi";
  var provider = omp ? state.signProvider : h === "Codex CLI" ? "OpenAI" : "Anthropic", plan = OMP_PLANS[provider] || "Subscription";
  // For oh-my-pi a provider that is already signed in on the machine is taken into use; any other is signed in through the terminal.
  var change = omp && use;
  if (omp && provider) use = ompOnMachine(w).some(function (x) { return x[0] === provider; });
  var noticeName = (omp ? "Risk warning" : "Provider terms") + " · version " + NOTICE_VERSION;
  // The harness and the worker: fixed when the dialog was opened for one, a choice when it was opened from pairing.
  var where = function (notice) {
    return picked ? '<dl class="facts"><dt>Harness</dt><dd>' + esc(h) + "</dd><dt>Worker</dt><dd>" + esc(wn) + (shared ? " · shared by the organization" : " · " + esc(person(w.owner).name.split(" ")[0]) + "'s computer") + "</dd>" + (notice ? "<dt>Notice</dt><dd>" + noticeName + "</dd>" : "") + "</dl>" :
      '<div class="form"><label for="s-h">Harness</label><select id="s-h" class="select">' + ["Codex CLI", "Claude Code", "oh-my-pi"].map(function (x) { return "<option" + (x === h ? " selected" : "") + ">" + x + "</option>"; }).join("") + '</select><span class="lab">Worker</span><span style="padding-top:6px">' + esc(wn) + (shared ? " · shared by the organization" : "") + "</span>" + (notice ? '<span class="lab">Notice</span><span style="padding-top:6px">' + noticeName + "</span>" : "") + "</div>";
  };
  var cmd = signCommand(h, provider), b, f;
  if (s === 1 && keyOnly(w, h)) {
    b = where(false) + '<div class="callout warn">' + icon("alert") + "<span><b>oh-my-pi cannot use the worker's login in a container.</b> " + esc(wn) + " runs teams in containers, so there is nothing to sign in here. Add an organization key for oh-my-pi, or run the team on a personal worker without a container.</span></div>";
    f = '<button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><a class="btn btn-primary" href="' + href("settings/api-keys") + '">Add an organization key</a>';
  } else if (s === 1 && omp && !provider) {
    // oh-my-pi signs in to several providers, and each has its own notice: the provider comes first.
    var inUse = loginPays(loginState(w, w.harnesses.filter(function (x) { return x.name === "oh-my-pi"; })[0] || {})) ? ompInUse(w) : null;
    b = where(false) + '<div class="sec-h" style="margin:4px 0 0" id="s-prov-l">Provider</div><div class="col" style="gap:6px" role="group" aria-labelledby="s-prov-l">' + ompProviders(w).map(function (x) {
      return '<button class="opt" aria-pressed="' + (state.signPick === x[0]) + '"' + act("sign-pick", x[0]) + "><span>" + x[0] + "<small>" + (x[2] ? "Signed in on this computer" + (x[1] ? " · " + x[1] : "") + (inUse === x[0] ? " · in use now" : "") : "Not signed in here · the terminal signs it in") + "</small></span>" + (state.signPick === x[0] ? icon("check", "sm") : "") + "</button>";
    }).join("") + "</div>" +
      '<p class="help">oh-my-pi keeps several providers\' logins. ' + esc(wn) + " uses one of them at a time, and each has its own notice to read first.</p>";
    f = '<button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><button class="btn btn-primary"' + (state.signPick ? act("sign-provider") : " disabled") + ">Read the notice</button>";
  } else if (s === 1) {
    b = where(true) +
      (omp ?
        '<div class="callout bad">' + icon("alert") + "<span><b>oh-my-pi is not " + provider + "'s official client.</b> " + (provider === "OpenAI" ? "With a ChatGPT plan it signs in under Codex CLI's identity, not through OpenAI's program for other tools." : provider === "Anthropic" ? "With a Claude subscription it identifies itself to Anthropic as Claude Code, which Anthropic prohibits and has enforced against." : "It uses your " + provider + " subscription from a client that " + provider + " did not make.") + " <b>" + provider + " may restrict or ban this account</b>, and that affects every use of it, not only Gremlet. " + (/^[AEIOUx]/.test(provider) ? "An " : "A ") + provider + " API key carries none of this.</span></div>" :
        '<div class="callout">' + icon("shield") + "<span><b>" + (h === "Claude Code" ? "Anthropic's terms for Claude subscriptions" : "OpenAI's terms for ChatGPT plans") + ".</b> " + (use ? "This is the login already on this computer, in the unmodified " + esc(h) + "." : "You sign in yourself, into the unmodified " + esc(h) + ".") + " Plan limits assume ordinary, individual use. For heavy unattended use the provider recommends an API key.</span></div>") +
      (shared ? '<div class="callout warn">' + icon("alert") + "<span><b>Every member's teams that run on " + esc(wn) + " will use this login.</b> The provider treats a subscription as one person's. An API key is recommended for shared workers. <a class=\"link\" href=\"" + href("settings/api-keys") + '">Set the organization\'s key instead</a></span></div>' : "") +
      '<p class="muted" style="font-size:12.5px">Gremlet never sees, stores, or moves this login. It lives where ' + esc(h) + " always keeps it on this computer, and it also works outside Gremlet. You are asked again when the notice changes.</p>" +
      '<label class="check"><input type="checkbox" id="s-terms"' + (state.signOk ? " checked" : "") + act("sign-ok") + "><span>I have read the provider's terms.</span></label>" +
      (omp ? '<label for="s-ack" style="font-weight:600">Type <span class="mono">' + provider + '</span> to accept this risk for the account that is signed in</label><input id="s-ack" class="input" autocomplete="off" autocapitalize="off" spellcheck="false" placeholder="' + provider + '">' + (state.signErr ? '<div class="err" role="alert">' + icon("alert", "sm") + "Type the provider's name exactly to continue.</div>" : "") + '<p class="help">Your acceptance is recorded in the audit log with this text.</p>' : "");
    f = '<button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><button class="btn btn-primary"' + (state.signOk ? act("sign-ack", (use ? "use|" : "go|") + h + "|" + wn) : " disabled") + ">" + (use ? "Use this login" : "Continue to sign-in") + "</button>";
  } else if (s === 2) {
    b = '<div class="row" style="font-size:12.5px;align-items:flex-start"><span class="status st-working">' + icon("st-working") + '</span><span class="muted">Connected to ' + esc(wn) + '. This terminal runs one command, <span class="mono">' + cmd + "</span>, and closes when it exits.</span></div>" +
      '<div class="term" role="log" aria-label="Sign-in terminal">' + '<span class="d">$ ' + cmd + '</span>\n\nTo sign in, open this page in your browser:\n\n  <a href="#" onclick="return false">https://auth.example.com/device</a>\n\nand enter the code  <span class="g">WDJB-MJHT</span>\n\n<span class="d">Waiting for you to finish in the browser…</span> <span class="cur"></span></div>' +
      '<div class="row" style="flex-wrap:wrap"><button class="btn btn-outline btn-sm"' + act("toast", "Code copied") + ">" + icon("copy", "sm") + 'Copy the code</button><button class="btn btn-outline btn-sm"' + act("toast", "Opens the provider's page in your browser") + ">" + icon("external", "sm") + 'Open the page</button><span class="grow"></span><span class="faint" style="font-size:12px">Nothing typed here is recorded. Closing the dialog ends the command.</span></div>';
    f = '<button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel sign-in</button><button class="btn btn-outline"' + act("sign-step", "3") + ">I finished in the browser</button>";
  } else {
    b = '<div class="empty" style="padding:16px 0">' + icon("st-done") + "<h2>" + esc(wn) + " is signed in to " + esc(h) + "</h2><p>" + plan + ". " + (shared ? "Every team that runs on " + esc(wn) + " uses this login for " + esc(h) + " from its next run." : "Runs placed on " + esc(wn) + " use it from their next start.") + " It also works on that computer outside Gremlet.</p></div>";
    f = '<button class="btn btn-primary"' + act("sign-done", h + "|" + wn) + ">Done</button>";
  }
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="si-h"><div class="dlg-h"><h2 id="si-h">' + (picked && keyOnly(w, h) ? "oh-my-pi cannot be signed in on " + esc(wn) : change && s === 1 ? "Choose the oh-my-pi login " + esc(wn) + " uses" : use ? "Use the " + esc(h) + " login on " + esc(wn) : picked ? "Sign " + esc(wn) + " in to " + esc(h) : "Sign a worker in to a harness") + "</h2>" +
    (use || keyOnly(w, h) ? "" : '<span class="grow"></span><span class="steps"><span class="' + (s === 1 ? "on" : "") + '">' + (omp ? "Risk" : "Terms") + "</span>" + icon("right", "sm") + '<span class="' + (s >= 2 ? "on" : "") + '">Sign in</span></span>') + '</div><div class="dlg-b">' + b + '</div><div class="dlg-f">' + f + "</div></div>";
};
document.addEventListener("change", function (ev) {
  if (ev.target.id === "s-h") { state.signHarness = ev.target.value; state.signOk = false; state.signProvider = null; state.signPick = ""; render(); }
  if (ev.target.id === "sec-unofficial") { state.unofficial = ev.target.value === "Forbidden" ? "forbidden" : "allowed"; toast(state.unofficial === "forbidden" ? "Forbidden. Such logins are not used for new runs." : "Allowed again. Logins that were signed in are used from the next run."); render(); }
});
Actions["sign-pick"] = function (p) { state.signPick = p; };
Actions["sign-provider"] = function () { state.signProvider = state.signPick; state.signOk = false; };
Actions["sign-step"] = function (n) { state.signStep = Number(n); state.signErr = false; };
Actions["sign-ok"] = function (a, el) { state.signOk = el.checked; };
Actions["sign-ack"] = function (arg) {
  var p = arg.split("|"), ack = document.getElementById("s-ack");
  if (ack && ack.value.trim().toLowerCase() !== String(state.signProvider).toLowerCase()) { state.signErr = true; return; }
  state.signErr = false;
  if (p[0] !== "use") { state.signStep = 2; return; }
  state.logins[p[2] + "/" + p[1]] = "signed"; state.dialog = null; state.signOk = false; state.signFor = null;
  if (p[1] === "oh-my-pi") state.ompProvider[p[2]] = state.signProvider;
  toast("Gremlet now uses the " + p[1] + " login on " + p[2] + (p[1] === "oh-my-pi" ? ", for " + state.signProvider : ""));
};
Actions["sign-done"] = function (arg) {
  var p = arg.split("|");
  if (p[0] === "oh-my-pi") state.ompProvider[p[1]] = state.signProvider;
  state.logins[p[1] + "/" + p[0]] = "signed"; state.dialog = null; state.signStep = 1; state.signOk = false; state.signHarness = null; state.signFor = null; state.moveSigned = true;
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

// ---- the organization's API keys: one per harness ----
function keyWorkers(h) { return Object.keys(DATA.workers).filter(function (n) { var w = DATA.workers[n]; return w.harnesses.some(function (x) { return x.name === h && !keyOnly(w, h) && !loginPays(loginState(w, x)); }); }); }
function ApiKeysSettings() {
  return '<h2 class="h2">API keys</h2><p class="lead">A worker that is not signed in to a harness uses the organization\'s key for it. Workers created on demand use only these.</p>' +
    DATA.orgKeys.map(function (k) {
      var h = k.harness, on = keySet(k), id = esc(h), fresh = state.keys[h] === true && !k.tail, unsigned = keyWorkers(h), box = h === "oh-my-pi" ? keyOnlyWorkers() : [];
      return '<div class="block"><div class="block-h"><h3 class="grow">' + esc(h) + '</h3></div><div class="setrow"><span class="col"><b style="font-weight:600">' + (on ? esc(k.provider) + " key" : "No key") + "</b>" + (on ? '<span class="muted mono" style="font-size:12px">' + (fresh ? "sk-…7c1e" : k.tail) + "</span>" : "") + "</span>" +
        '<span class="row">' + (on ? '<button class="btn btn-outline btn-sm"' + act("dialog", "api-key") + ' data-arg2="' + id + '">Replace key</button><button class="btn btn-ghost btn-sm"' + act("dialog", "remove-key") + ' data-arg2="' + id + '">Remove key</button>' : '<button class="btn btn-outline btn-sm"' + act("dialog", "api-key") + ' data-arg2="' + id + '">Add key</button>') + "</span>" +
        '<span class="d">' + (on ? (fresh ? "Set by you just now. No limit seen yet." : "Set by " + k.added + ". " + k.limit + ".") + (unsigned.length ? " " + unsigned.join(" and ") + (unsigned.length === 1 ? " runs " : " run ") + esc(h) + " on this key." : box.length ? "" : " Every worker with " + esc(h) + " is signed in, so only workers created on demand use it.") :
          (unsigned.length ? "Without it nothing can run " + esc(h) + " on a worker that is not signed in to it: " + unsigned.join(" and ") + (unsigned.length === 1 ? " is one." : " are.") : box.length ? "" : "Every worker with " + esc(h) + " is signed in, so nothing waits for it.")) +
        (box.length ? " " + sayList(box) + (box.length === 1 ? " runs" : " run") + " teams in containers, where oh-my-pi cannot use the worker's login, " + (on ? "so oh-my-pi runs there on this key only." : "so its runs wait with “oh-my-pi needs an organization key in a container”.") : "") +
        (k.named ? " oh-my-pi runs several providers' models, so its key names its provider." : "") + "</span></div></div>";
    }).join("") +
    '<p class="faint" style="font-size:12px">One key per harness. A key is stored encrypted and is not shown again; to change it, replace it. Limits are what the provider last reported. A limited login never falls back to a key by itself. Only owners and admins see this page.</p>';
}
Dialogs["api-key"] = function (arg) {
  var h = String(arg || "Codex CLI").split("/")[0], k = keyFor(h) || DATA.orgKeys[1], on = keySet(k);
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="ak-h"><div class="dlg-h"><h2 id="ak-h">' + (on ? "Replace the " + esc(h) + " key" : (/^[aeio]/i.test(h) ? "Add an " : "Add a ") + esc(h) + " key") + '</h2></div><div class="dlg-b">' +
    (k.named ? '<label for="ak-p" style="font-weight:600">Provider</label><input id="ak-p" class="input mono" autocomplete="off" autocapitalize="off" spellcheck="false" placeholder="openai" value="' + (on ? esc(k.provider.toLowerCase()) : "") + '">' + (state.keyErr === "p" ? '<div class="err" role="alert">' + icon("alert", "sm") + "Enter a provider using 1 to 40 lowercase letters, digits, or hyphens, starting with a letter.</div>" : '<p class="help">The provider this key is for, as oh-my-pi names it: anthropic, openai, xai.</p>') :
      '<dl class="facts"><dt>Provider</dt><dd>' + esc(k.provider) + "</dd></dl>") +
    '<label for="ak-v" style="font-weight:600">API key</label><input id="ak-v" class="input mono" type="password" autocomplete="off" placeholder="sk-…">' + (state.keyErr === "v" ? '<div class="err" role="alert">' + icon("alert", "sm") + "Enter the key.</div>" : '<p class="help">Stored encrypted. Gremlet never shows it again.</p>') +
    '<p class="muted" style="font-size:12.5px">Workers that are not signed in to ' + esc(h) + " use it from their next run, and the provider bills it per token. A worker that is signed in keeps using its login.</p></div>" +
    '<div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><button class="btn btn-primary"' + act("api-key-save", h) + ">Save key</button></div></div>";
};
Actions["api-key-save"] = function (h) {
  var k = keyFor(h), p = document.getElementById("ak-p"), v = document.getElementById("ak-v");
  if (p && !/^[a-z][a-z0-9-]{0,39}$/.test(p.value.trim())) { state.keyErr = "p"; return; }
  if (v && !v.value) { state.keyErr = "v"; return; }
  if (p) k.provider = PROVIDERS[p.value.trim()] || p.value.trim();
  var freed = h === "oh-my-pi" && state.run === "container";
  if (freed) { state.run = "live"; state.stick = true; }
  state.keyErr = null; state.keys[h] = true; state.dialog = null; state.moveSigned = true; toast(freed ? "Key saved for oh-my-pi. Run 4 started on atlas." : "Key saved for " + h);
};
// Removing a key can stop teams, so it asks first.
Dialogs["remove-key"] = function (arg) {
  var h = String(arg || "Claude Code"), unsigned = keyWorkers(h), box = h === "oh-my-pi" ? keyOnlyWorkers() : [];
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="rk-h"><div class="dlg-h"><h2 id="rk-h">Remove the ' + esc(h) + ' key?</h2></div><div class="dlg-b">' +
    "<p>Workers that are not signed in to " + esc(h) + " can no longer run its teams.</p>" +
    '<dl class="facts">' + (unsigned.length || !box.length ? "<dt>Now</dt><dd>" + (unsigned.length ? unsigned.join(" and ") + (unsigned.length === 1 ? " runs " : " run ") + esc(h) + " on this key. Runs that need it wait until a key is set or the worker is signed in." : "Every worker with " + esc(h) + " is signed in. Only workers created on demand used this key.") + "</dd>" : "") +
    (box.length ? "<dt>In containers</dt><dd>" + sayList(box) + (box.length === 1 ? " runs" : " run") + " oh-my-pi on this key only, because oh-my-pi cannot use the worker's login in a container. " + (box.length === 1 ? "Its" : "Their") + " runs will wait with “oh-my-pi needs an organization key in a container” until a key is set.</dd>" : "") +
    "<dt>To undo</dt><dd>Add the key again. Gremlet does not keep a removed key.</dd></dl></div>" +
    '<div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><button class="btn btn-danger"' + act("api-key-remove", h) + ">Remove key</button></div></div>";
};
Actions["api-key-remove"] = function (h) { state.keys[h] = false; state.dialog = null; toast("Key removed. Workers that are not signed in to " + h + " cannot run it."); };

// ---- Usage: the credentials that paid ----
function UsageCredentials() {
  var row = function (name, sub, mid, right) { return '<div class="setrow" style="grid-template-columns:minmax(0,1fr) minmax(120px,200px) auto"><span class="col"><b style="font-weight:600">' + name + '</b><span class="muted" style="font-size:12px">' + sub + "</span></span>" + mid + '<span class="faint" style="font-size:12px">' + right + "</span></div>"; };
  var rows = "";
  Object.keys(DATA.workers).forEach(function (n) {
    var w = DATA.workers[n];
    w.harnesses.forEach(function (h) {
      var st = loginState(w, h), l = h.login || {};
      if (!loginPays(st)) return;
      var used = st === "limited" ? 100 : l.used;
      rows += row(esc(n) + " · " + esc(loginLabel(w, h)), esc(h.name) + " · this worker's login", '<span class="col" style="gap:4px"><span class="meter' + (used >= 100 ? " bad" : "") + '"><i style="width:' + (used == null ? 0 : used) + '%"></i></span><span class="faint num" style="font-size:12px">' + (used == null ? "No limit seen yet" : st === "limited" ? "Limited until " + l.resets : used + "% of the 5-hour window · resets " + l.resets) + "</span></span>", l.seen ? "seen " + l.seen : "");
    });
  });
  DATA.orgKeys.filter(keySet).forEach(function (k) {
    rows += row("Organization · " + esc(k.harness) + " key", esc(k.provider) + " · billed by the provider", '<span class="faint" style="font-size:12px">' + (k.limit || "No limit seen yet") + "</span>", '<a class="link" href="' + href("settings/api-keys") + '">API keys</a>');
  });
  return '<section><div class="sec-h">Credentials</div><div class="block">' + rows + "</div>" +
    '<p class="faint" style="font-size:12px;margin-top:8px">Limits are what the harness last reported. An account used outside Gremlet moves without Gremlet seeing it.</p></section>';
}
// The one ask that names a missing credential: either fix clears it, for whoever manages the worker's logins.
function SigninActs() { return '<a class="btn btn-outline" href="' + href("settings/api-keys") + '">Set the key</a><button class="btn btn-primary"' + act("dialog", "signin") + ' data-arg2="Codex CLI|atlas">Sign in</button>'; }
