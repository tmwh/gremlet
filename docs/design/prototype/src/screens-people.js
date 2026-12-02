// ---- people and access: sign in, first-run setup, an invitation, members, who sees a private project or team ----
var HOST = "gremlet.example.org";
// People beyond the three of DATA.people, so that there is somebody to give access to.
var MORE_PEOPLE = { ilse: { name: "Ilse Brandt", initials: "IB", role: "Member" }, kofi: { name: "Kofi Mensah", initials: "KM", role: "Member" } };
function pp(id) { return DATA.people[id] || MORE_PEOPLE[id]; }
function ppAv(id, size) { return '<span class="person" style="--s:' + (size || 24) + 'px" aria-hidden="true">' + esc(pp(id).initials) + "</span>"; }
function everyone() { return Object.keys(DATA.people).concat(Object.keys(MORE_PEOPLE)); }
function first(id) { return pp(id).name.split(" ")[0]; }
function viewer() { return state.q.as === "member" ? "wen" : state.q.as === "admin" ? "tomas" : "mira"; }
function manages() { return pp(viewer()).role !== "Member"; }
function names(ids) { var n = ids.map(function (id) { return esc(pp(id).name); }); return n.length < 2 ? n.join("") : n.slice(0, -1).join(", ") + " and " + n[n.length - 1]; }

// ---- outside the shell: one card ----
function AuthPage(title, sub, inner, foot) {
  return '<div class="auth"><div class="auth-brand">' + Gremlin.svg("Gremlet", { size: 34, hue: "lime" }) + "<b>Gremlet</b></div>" +
    '<div class="auth-card"><div class="col" style="gap:4px"><h1>' + title + "</h1>" + (sub ? '<p class="muted">' + sub + "</p>" : "") + "</div>" + (inner || "") + "</div>" +
    '<p class="auth-foot faint">' + (foot || HOST) + "</p></div>";
}
function authField(id, label, type, val, hint, more) {
  return '<div class="auth-f"><label for="' + id + '">' + label + '</label><input id="' + id + '" class="input" type="' + type + '"' + (val != null ? ' value="' + esc(val) + '"' : "") + (more || "") + ">" + (hint ? "<small" + (hint.bad ? ' class="bad"' : "") + ">" + (hint.bad || hint) + "</small>" : "") + "</div>";
}
function authErr(text) { return '<p class="auth-err" role="alert">' + icon("alert", "sm") + "<span>" + text + "</span></p>"; }
function authWait(text) { return '<p class="row muted" role="status" style="gap:8px">' + statusIcon("working") + "<span>" + text + "</span></p>"; }
function authLink(path, label) { return '<a class="link" href="' + href(path) + '">' + label + "</a>"; }

Screens["sign-in"] = {
  title: "Sign in",
  bare: true,
  render: function () {
    var st = state.q.st || "";
    if (st === "checking") return AuthPage("Gremlet", "", authWait("Checking your session"));
    if (st === "offline") return AuthPage("Could not reach the instance", "", '<button class="btn btn-outline" style="align-self:flex-start"' + act("go", "sign-in") + ">Try again</button>");
    if (st === "desk") return AuthPage("Sign in", "Browser sign-in is not available inside the desktop app.", authLink("inbox", "Go to inbox"));
    return AuthPage("Sign in", "",
      authField("si-email", "Email", "email", st ? "mira@example.org" : null, null, ' autocomplete="username"') +
      authField("si-pass", "Password", "password", st ? "correct horse" : null, null, ' autocomplete="current-password"') +
      (st === "wrong" ? authErr("The email or password is incorrect.") : st === "many" ? authErr("Too many attempts. Wait before trying again.") : "") +
      '<button class="btn btn-primary auth-go"' + act("go", "inbox") + ">Sign in</button>");
  },
};

Screens.setup = {
  title: "Set up Gremlet",
  bare: true,
  render: function () {
    var st = state.q.st || "", filled = !!st;
    if (st === "done") return AuthPage("Set up Gremlet", "This instance has already been set up.", authLink("sign-in", "Sign in"));
    return AuthPage("Set up Gremlet", "Use the one-time code from the server log to create the first administrator and organization.",
      authField("su-code", "Setup code", "text", filled ? "4F7K-92QM" : null, null, ' autocomplete="off" spellcheck="false"') +
      '<fieldset><legend>Organization</legend>' +
      authField("su-org", "Organization name", "text", filled ? "Gremlet HQ" : null) +
      authField("su-slug", "Organization slug", "text", st === "fields" ? "Gremlet HQ" : filled ? "gremlet-hq" : null, st === "fields" ? { bad: "Use lowercase letters, numbers, and hyphens." } : "Use lowercase letters, numbers, and hyphens.", st === "fields" ? ' aria-invalid="true"' : "") +
      authField("su-key", "Issue key prefix", "text", filled ? "GRM" : null, "Start with a capital letter, like OPS.") + "</fieldset>" +
      '<fieldset><legend>Administrator</legend>' +
      authField("su-name", "Full name", "text", filled ? "Mira Kovač" : null, null, ' autocomplete="name"') +
      authField("su-email", "Email", "email", filled ? "mira@example.org" : null, null, ' autocomplete="username"') +
      authField("su-pass", "Password", "password", filled ? "correct horse" : null, "Use at least 10 characters.", ' autocomplete="new-password"') + "</fieldset>" +
      (st === "code" ? authErr("The request was rejected. For first-run setup, check the current setup code in the server log.") : st === "fields" ? authErr("Check the fields and try again.") : "") +
      '<button class="btn btn-primary auth-go"' + act("go", "welcome") + ">Create workspace</button>");
  },
};

Screens.invite = {
  title: "Join Gremlet HQ",
  bare: true,
  render: function () {
    var st = state.q.st || "", org = esc(DATA.org.name);
    if (st === "desk") return AuthPage("Accept an invitation", "Open the invitation link in a browser to accept it.");
    if (st === "gone") return AuthPage("This invitation link no longer works", "A link works once and lasts seven days. Ask whoever invited you for a new one.", authLink("sign-in", "Sign in"));
    var bound = st === "bound" || st === "existing", typed = st === "existing" || st === "other" || st === "member";
    var err = { existing: "This email already has an account here. Enter that account's password to join with it.", other: "This invitation is for another email address.", member: "You are already a member of this organization. Sign in instead." }[st];
    return AuthPage("Join " + org, "Mira Kovač invited you to join as " + (st === "other" ? "an admin" : "a member") + '. <span class="nowrap">The link works until 8 December.</span>',
      authField("iv-email", "Email", "email", bound ? "ilse@example.org" : typed ? "ilse.brandt@example.com" : null, null, bound ? " readonly" : ' autocomplete="username"') +
      authField("iv-name", "Name", "text", typed || st === "bound" ? "Ilse Brandt" : null, "For a new account. An existing account keeps its name.", ' autocomplete="name"') +
      authField("iv-pass", "Password", "password", typed ? "correct horse" : null, "At least 10 characters. If this email already has an account here, its password.", ' autocomplete="new-password"') +
      (err ? authErr(err) : "") +
      '<button class="btn btn-primary auth-go"' + act("go", "inbox") + ">Join</button>" + (st === "member" ? authLink("sign-in", "Sign in") : ""));
  },
};

// ---- the page a reset-password link opens: /reset?token=… ----
// The link is made by an owner or admin in Members and handed over by them. A link that is unknown, used or run out gets
// one answer, so the page has one state for the three and says nothing about the account.
Screens.reset = {
  title: "Set a new password",
  bare: true,
  render: function () {
    var st = state.q.st || "";
    if (st === "checking") return AuthPage("Gremlet", "", authWait("Checking the link"));
    if (st === "gone") return AuthPage("This link does not work", "It was used already, ran out after its hour, or is not a link Gremlet made. Ask an owner or admin of your organization for a new one.", authLink("sign-in", "Sign in"));
    if (st === "done") return AuthPage("Your password is changed", "Sign in with the new one. The link is used up.", authLink("sign-in", "Sign in"));
    return AuthPage("Set a new password", "The link works once. Afterwards you sign in with the new password.",
      authField("rs-pass", "New password", "password", st ? (st === "short" ? "horse" : "correct horse") : null, st === "short" ? { bad: "Use at least 10 characters." } : "At least 10 characters.", ' autocomplete="new-password"' + (st === "short" ? ' aria-invalid="true"' : "")) +
      (st === "many" ? authErr("Too many attempts. Wait before trying again.") : st === "fail" ? authErr("Could not set the password. Try again.") : "") +
      '<button class="btn btn-primary auth-go"' + act("go", "password-reset?st=done") + ">Set password</button>");
  },
};

Screens["password-reset"] = Screens.reset;

// ---- Settings → Members ----
var EMAILS = { mira: "mira@example.org", tomas: "tomas@example.org", wen: "wen@example.org", noor: "noor@example.org" };
// A deactivated member, as member.list answers one to an owner or admin who asks for them.
var GONE_PEOPLE = { noor: { name: "Noor Haddad", initials: "NH", role: "Member", since: "28 Nov" } };
// What a person is responsible for, as member.responsibilities answers it: each line is a kind, what it is, and where it is
// handed over.
var DUTIES = {
  tomas: [["Responsible for a team", "Web team", "team/web/settings", "Team settings"], ["A team reports to", "Launch team", "team/launch/settings", "Team settings"], ["Responsible for 3 open issues", "GRM-131, GRM-139 and GRM-150", "issues", "Show them"], ["Assigned 1 open issue", "GRM-147", "issues", "Show it"], ["A run is going", "GRM-131, run 2", "issue/GRM-131", "Open the issue"], ["Owns a personal worker", "tomas-mbp", "worker/tomas-mbp", "Open the worker"], ["Approves hires", "the hiring policy of Gremlet", "settings/hiring", "Hiring policy"]],
  wen: [["Assigned 2 open issues", "GRM-144 and GRM-152", "issues", "Show them"]],
  noor: [["Responsible for 2 open issues", "GRM-118 and GRM-126, both held", "issues", "Show them"]],
};
function mName(id) { return esc((pp(id) || GONE_PEOPLE[id]).name); }
function isGone(id) { var d = (state.deact || {})[id]; return d != null ? d : !!GONE_PEOPLE[id] && state.q.dm !== "0"; }
function dutyList(id) {
  var d = state.q.dx === "none" ? [] : DUTIES[id] || [];
  return d.length ? '<div class="duty">' + d.map(function (x) { return '<div class="duty-r"><span class="col"><span class="muted">' + x[0] + "</span><b>" + x[1] + '</b></span><a class="link" href="' + href(x[2]) + '">' + x[3] + "</a></div>"; }).join("") + "</div>" : "";
}
function MemberActs(id) {
  var p = pp(id), mine = pp(viewer()).role === "Owner";
  if (p.role === "Owner" && !mine) return "";
  return (typeof EndAccessBtn === "function" ? EndAccessBtn(id) : "") + '<button class="btn btn-ghost btn-sm"' + act("open-dlg", "reset-link|" + id) + '>Make a reset-password link</button><button class="btn btn-ghost btn-sm"' + act("open-dlg", "member-deactivate|" + id) + ">Deactivate…</button>";
}
function GoneBlock() {
  var ids = Object.keys(GONE_PEOPLE).concat(Object.keys(DATA.people)).filter(isGone);
  if (!ids.length) return "";
  return '<div class="block"><div class="block-h"><h3>Deactivated</h3></div><p class="sx-note muted mem-lead">They cannot sign in to ' + esc(DATA.org.name) + " or act in it. Nothing of theirs is deleted.</p>" + ids.map(function (id) {
    var p = pp(id) || GONE_PEOPLE[id], left = (DUTIES[id] || []).length;
    return '<div class="mrow mem-gone"><span class="person" style="--s:32px" aria-hidden="true">' + esc(p.initials) + '</span><span class="col"><b style="font-weight:600">' + esc(p.name) + '</b><span class="muted" style="font-size:12.5px">' + EMAILS[id] + " · " + p.role + " · deactivated " + (p.since || "today") + "</span>" +
      (left ? '<span class="mem-acts"><button class="btn btn-ghost btn-sm"' + act("open-dlg", "member-duties|" + id) + ">Left to hand over: " + left + "</button></span>" : "") + "</span>" +
      '<button class="btn btn-outline btn-sm"' + act("open-dlg", "member-reactivate|" + id) + ">Reactivate</button></div>";
  }).join("") + "</div>";
}
function memErr(k, text) { return state.q.dx === k ? '<p class="auth-err" role="alert">' + icon("alert", "sm") + "<span>" + text + "</span></p>" : ""; }
Dialogs["member-deactivate"] = function (arg) {
  var id = pp(arg) ? arg : viewer() === "tomas" ? "wen" : "tomas", n = mName(id), org = esc(DATA.org.name), dx = state.q.dx || "";
  if (isGone(id) || dx === "done") return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="md-h"><div class="dlg-h"><h2 id="md-h">' + n + ' is deactivated</h2></div><div class="dlg-b col" style="gap:10px"><p>' + n + " can no longer use " + org + ", and the tokens, connected apps and CLI sign-ins of " + n + " are revoked.</p>" +
    (dutyList(id) ? '<div class="sec-h" style="margin:0">Left to hand over</div>' + dutyList(id) + '<p class="faint" style="font-size:12px">A run that is going finishes. An issue ' + n + " is responsible for is held until someone else is. This list stays on the row under Deactivated.</p>" : "<p>" + n + " was responsible for nothing, so there is nothing to hand over.</p>") +
    '</div><div class="dlg-f"><span class="grow"></span><button class="btn btn-primary"' + act("close-dialog", "force") + ">Done</button></div></div>";
  return '<div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="md-h"><div class="dlg-h"><h2 id="md-h">Deactivate ' + n + '?</h2></div><div class="dlg-b col" style="gap:10px"><p>' + n + " can no longer sign in to " + org + " or act in it, from the next request. The personal access tokens, connected apps and CLI sign-ins of " + n + " are revoked, and reactivating does not bring them back. Nothing is deleted.</p>" +
    '<div class="sec-h" style="margin:0">What ' + n + " is responsible for</div>" +
    (dx === "loading" ? '<p class="muted" role="status">Reading what ' + n + " is responsible for…</p>" : dx === "readfail" ? '<p class="muted" role="alert">Could not read it. You get the list after deactivating.</p>' : dutyList(id) ? dutyList(id) + "<p>Deactivating hands none of it over. A run that is going finishes. An issue " + n + " is responsible for is then held, and says why, until someone else is responsible for it. You get this list again afterwards.</p>" : "<p>Nothing: no team, no open issue, no run, no worker and no approvals.</p>") +
    memErr("fail", "Could not deactivate " + n + ". Try again.") + memErr("last", org + " would be left without an owner. Make someone else an owner first.") +
    '</div><div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><span class="grow"></span><button class="btn btn-solid"' + act("mem-deact", id) + ">Deactivate " + n + "</button></div></div>";
};
Actions["mem-deact"] = function (id) { state.deact = state.deact || {}; state.deact[id] = true; };
Dialogs["member-duties"] = function (arg) {
  var id = GONE_PEOPLE[arg] || pp(arg) ? arg : "noor", n = mName(id);
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="mu-h"><div class="dlg-h"><h2 id="mu-h">What ' + n + ' still holds</h2></div><div class="dlg-b col" style="gap:10px">' + (dutyList(id) || "<p>Nothing is left to hand over.</p>") +
    '<p class="faint" style="font-size:12px">Each is handed over where it lives. A line leaves this list when it is.</p></div><div class="dlg-f"><span class="grow"></span><button class="btn btn-primary"' + act("close-dialog", "force") + ">Done</button></div></div>";
};
Dialogs["member-reactivate"] = function (arg) {
  var id = GONE_PEOPLE[arg] || pp(arg) ? arg : "noor", p = pp(id) || GONE_PEOPLE[id], n = esc(p.name), org = esc(DATA.org.name);
  return '<div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="mr-h"><div class="dlg-h"><h2 id="mr-h">Reactivate ' + n + '?</h2></div><div class="dlg-b col" style="gap:10px"><p>' + n + " can sign in to " + org + " again, as " + (p.role === "Member" ? "a member" : p.role === "Admin" ? "an admin" : "an owner") + ". The tokens, connected apps and CLI sign-ins that were revoked stay revoked: " + n + " signs in again and makes new ones.</p><p>The issues that are held because " + n + " was deactivated start again where " + n + " is still the responsible member. An issue that was given to someone else stays as it is.</p>" +
    memErr("fail", "Could not reactivate " + n + ". Try again.") +
    '</div><div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><span class="grow"></span><button class="btn btn-primary"' + act("mem-react", id) + ">Reactivate</button></div></div>";
};
Actions["mem-react"] = function (id) { state.deact = state.deact || {}; state.deact[id] = false; state.dialog = null; toast((pp(id) || GONE_PEOPLE[id]).name + " can sign in again."); };
// The link is shown once, in the dialog that made it. It is refused, with no name, when the person is also active in an
// organization the reader does not manage: a password is the account's, for every organization the person is in.
Dialogs["reset-link"] = function (arg) {
  var id = pp(arg) ? arg : "wen", n = mName(id), rl = state.rlMade ? "made" : state.q.rl || "";
  if (rl === "made") return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="rl-h"><div class="dlg-h"><h2 id="rl-h">Reset-password link for ' + n + '</h2></div><div class="dlg-b col" style="gap:10px"><div class="inv-link" style="padding:0"><div class="cmd"><code aria-label="Reset-password link">https://' + HOST + '/reset/r7Jm2QpX9LwZ4tVb</code><button class="btn btn-ghost btn-sm"' + act("toast", "Link copied") + ">" + icon("copy", "sm") + "Copy</button></div></div>" +
    "<p>Shown only now. It works once, until 15:12. Give it to " + n + " yourself, over a channel you trust: whoever opens it sets the password. If it is lost, make another; that ends this one.</p>" +
    '</div><div class="dlg-f"><span class="grow"></span><button class="btn btn-primary"' + act("rl-close") + ">Done</button></div></div>";
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="rl-h"><div class="dlg-h"><h2 id="rl-h">Make a reset-password link for ' + n + '?</h2></div><div class="dlg-b col" style="gap:10px"><p>Whoever opens the link sets a new password for the account of ' + n + ". It works once and for one hour. Nothing is sent: you give " + n + " the link. Making another ends the one before.</p>" +
    (rl === "other" ? '<p class="auth-err" role="alert">' + icon("alert", "sm") + "<span>A link cannot be made here. " + n + " also belongs to another organization on this instance, and you are not an owner or admin of it. The password is the account’s, in every organization.</span></p>" : rl === "fail" ? '<p class="auth-err" role="alert">' + icon("alert", "sm") + "<span>Could not make the link. Try again.</span></p>" : "") +
    '</div><div class="dlg-f"><button class="btn btn-ghost"' + act("rl-close") + '>Cancel</button><span class="grow"></span><button class="btn btn-primary' + (rl === "other" ? " disabled" : "") + '"' + (rl === "other" ? ' aria-disabled="true"' : act("rl-make")) + ">Make a link</button></div></div>";
};
Actions["rl-make"] = function () { state.rlMade = true; };
Actions["rl-close"] = function () { state.rlMade = false; state.dialog = null; };
var RESP = { mira: "Management, Core team, Core team 2 and Launch team", tomas: "Web team" };
var INVITES = [
  { id: "i1", role: "Member", email: "ilse@example.org", by: "mira", until: "8 Dec" },
  { id: "i2", role: "Admin", email: null, by: "tomas", until: "5 Dec" },
];
function invites() { return state.q.pend === "0" ? [] : INVITES.filter(function (i) { return !(state.revoked || {})[i.id]; }); }
function MembersSettings() {
  var me = viewer(), can = manages(), owner = pp(me).role === "Owner";
  var roles = ["Member", "Admin"].concat(owner ? ["Owner"] : []);
  var rows = Object.keys(DATA.people).filter(function (id) { return !isGone(id); }).map(function (id) {
    var p = pp(id), role = (state.roles || {})[id] || p.role;
    var why = !can ? "" : id === me ? "Nobody changes their own role or deactivates themselves" : role === "Owner" && !owner ? "Only an owner changes an owner's role, deactivates an owner or resets an owner's password" : "";
    var edit = can && !why;
    return '<div class="mrow">' + ppAv(id, 32) + '<span class="col"><span class="row" style="gap:6px"><b style="font-weight:600">' + esc(p.name) + "</b>" + (id === me ? '<span class="chip line">You</span>' : "") + '</span><span class="muted" style="font-size:12.5px">' + (can ? '<span class="mem-mail">' + EMAILS[id] + "</span> · " : "") + (RESP[id] ? "Responsible for " + RESP[id] : "Responsible for no team") + "</span>" + (can && id !== me && MemberActs(id) ? '<span class="mem-acts">' + MemberActs(id) + "</span>" : "") + "</span>" +
      (edit ? '<select class="select" style="width:118px" aria-label="Role of ' + esc(p.name) + '" data-change="role-set" data-arg="' + id + '">' + roles.map(function (r) { return "<option" + (r === role ? " selected" : "") + ">" + r + "</option>"; }).join("") + "</select>"
        : '<span class="muted"' + (why ? ' title="' + why + '"' : "") + ">" + role + "</span>") + "</div>";
  }).join("");
  var made = state.invMade != null ? state.invMade : state.q.inv === "made";
  var inviteBlock = !can ? "" : '<div class="block"><div class="block-h"><h3>Invite by link</h3></div><div class="inv-form">' +
    '<div class="auth-f"><label for="inv-role">Role</label><select id="inv-role" class="select">' + roles.map(function (r) { return "<option>" + r + "</option>"; }).join("") + "</select></div>" +
    '<div class="auth-f"><label for="inv-email">Email (optional)</label><input id="inv-email" class="input" type="email"' + (state.q.inv === "fail" ? ' value="ilse@example" aria-invalid="true"' : "") + "></div>" +
    '<button class="btn btn-primary"' + act("inv-make") + ">Make a link</button></div>" +
    '<p class="inv-note muted">The link works once and lasts 7 days. With an email, only that address can accept it. Nothing is sent: give the person the link.</p>' +
    (made ? '<div class="inv-link"><div class="cmd"><code aria-label="Invitation link">https://' + HOST + '/invite/k3Qz8vT1nYb7</code><button class="btn btn-ghost btn-sm"' + act("toast", "Link copied") + ">" + icon("copy", "sm") + 'Copy</button></div><span class="muted" style="font-size:12.5px">Shown only now. If it is lost, revoke the invitation and make another.</span></div>' : "") +
    (state.q.inv === "fail" ? '<p class="inv-err" role="alert">' + icon("alert", "sm") + "<span>Could not make the invitation. Check the email address.</span></p>" : "") + "</div>";
  var pend = invites();
  var pending = !can || !pend.length ? "" : '<div class="block"><div class="block-h"><h3>Pending invitations</h3></div>' + pend.map(function (i) {
    return '<div class="mrow">' + '<span class="person ghost" style="--s:32px" aria-hidden="true">' + icon("user", "sm") + '</span><span class="col"><b style="font-weight:600">' + i.role + " · " + (i.email ? esc(i.email) : "anyone with the link") + '</b><span class="muted" style="font-size:12.5px">' + first(i.by) + " made it · works until " + i.until + '</span></span><button class="btn btn-outline btn-sm"' + act("inv-revoke", i.id) + ">Revoke</button></div>";
  }).join("") + "</div>";
  return '<h2 class="h2">Members</h2><p class="lead">Owners and admins invite people, change roles, deactivate a person and make a reset-password link. Only an owner does any of it to an owner, and nobody does it to themselves.</p>' +
    '<div class="block">' + rows + (state.q.role === "fail" ? '<p class="inv-err" role="alert">' + icon("alert", "sm") + "<span>Could not change the role.</span></p>" : "") + "</div>" + (can ? GoneBlock() : "") + inviteBlock + pending;
}
Actions["inv-make"] = function () { state.invMade = true; };
Actions["inv-revoke"] = function (id) { state.revoked = state.revoked || {}; state.revoked[id] = true; toast("Revoked. The link no longer works."); };
Actions["role-set"] = function (id, el) { state.roles = state.roles || {}; state.roles[id] = el.value; toast(first(id) + " is " + (el.value === "Member" ? "a member" : el.value === "Admin" ? "an admin" : "an owner") + " now."); };

// ---- who sees a private project or team ----
// Sample grants. Kofi has the team without its project, which counts for nothing while the project is private.
var GRANTS = { "project:GRM": [["wen", "mira", "28 Nov"], ["ilse", "tomas", "30 Nov"]], "team:web": [["wen", "mira", "28 Nov"], ["kofi", "tomas", "1 Dec"]] };
function accKey(kind, id) { return kind + ":" + id; }
function accState(kind, id) {
  var k = accKey(kind, id), s = (state.acc || {})[k];
  if (s) return s;
  var priv = kind === "project" ? state.q.vis === "private" && id === "GRM" : state.q.tvis === "private" && id === "web";
  return { priv: priv, grants: priv ? (GRANTS[k] || []).slice() : [] };
}
function accSet(kind, id, s) { state.acc = state.acc || {}; state.acc[accKey(kind, id)] = s; }
function isPrivate(kind, id) { return accState(kind, id).priv; }
function accName(kind, id) { return kind === "project" ? DATA.projects[id].name : team(id).name; }
function plainMembers() { return everyone().filter(function (id) { return pp(id).role === "Member"; }); }
function seesProject(k, id) { return pp(id).role !== "Member" || !isPrivate("project", k) || accState("project", k).grants.some(function (g) { return g[0] === id; }); }
function PrivateMark(kind, id, small) {
  if (!isPrivate(kind, id)) return "";
  return small ? '<span class="lockm" title="Private">' + icon("lock", "sm") + '<span class="sr">private</span></span>' : '<span class="chip line">' + icon("lock", "sm") + "Private</span>";
}
function SeenByBlock(kind, id) {
  var s = accState(kind, id), name = esc(accName(kind, id)), org = esc(DATA.org.name), can = manages(), arg = accKey(kind, id);
  var pk = kind === "team" ? team(id).project : null, pname = pk ? esc(DATA.projects[pk].name) : "";
  var all = kind === "project" ? "Everyone in " + org : "Everyone who sees " + pname;
  var opt = function (priv, title, sub) {
    var on = s.priv === priv;
    return '<button class="pick tight acc-opt" role="radio" aria-checked="' + on + '" aria-pressed="' + on + '"' + (!can ? " disabled" : on ? "" : priv ? act("open-dlg", "make-private|" + arg) : act("acc-open", arg)) + '><span class="radio" aria-hidden="true"></span><span class="col"><b style="font-weight:600">' + title + "</b><small>" + sub + "</small></span><span></span></button>";
  };
  var choice = '<div class="acc-choice" role="radiogroup" aria-label="Who can see ' + name + '">' +
    opt(false, all, kind === "project" ? "Every member, and anyone who joins later." : "The same people as its project.") +
    opt(true, "Only people given access", "Owners and admins, and the members listed here.") + "</div>";
  var over = pk && isPrivate("project", pk) ? '<div class="callout" style="margin:0 14px 12px">' + icon("lock") + "<span><b>" + pname + " is private</b>, so only the " + (everyone().filter(function (p) { return seesProject(pk, p); }).length) + " people who see it can see this team.</span></div>" : "";
  var list = "";
  if (s.priv) {
    var byRole = everyone().filter(function (p) { return pp(p).role !== "Member"; }).map(function (p) {
      return '<div class="mrow">' + ppAv(p, 28) + '<span class="col"><b style="font-weight:600">' + esc(pp(p).name) + '</b><span class="muted" style="font-size:12.5px">' + pp(p).role + " · sees every private project and team</span></span><span></span></div>";
    }).join("");
    var given = s.grants.map(function (g) {
      var blind = pk && !seesProject(pk, g[0]);
      return '<div class="mrow' + (blind ? " warn" : "") + '">' + ppAv(g[0], 28) + '<span class="col"><b style="font-weight:600">' + esc(pp(g[0]).name) + '</b><span class="muted" style="font-size:12.5px">' + (blind ? icon("alert", "sm") + " Has access to this team, but not to " + pname + ", so does not see it yet." : "Given by " + first(g[1]) + " · " + g[2]) + "</span></span>" +
        (can ? '<span class="row" style="gap:6px;flex-wrap:wrap;justify-content:flex-end">' + (blind ? '<button class="btn btn-outline btn-sm"' + act("acc-give-project", pk + "|" + g[0]) + ">Give access to " + pname + "</button>" : "") + '<button class="btn btn-ghost btn-sm"' + act("acc-remove", arg + "|" + g[0]) + ">Remove access</button></span>" : "<span></span>") + "</div>";
    }).join("");
    list = '<div class="sec-h" style="margin:4px 14px 0">Who has access</div>' + byRole + given +
      (can ? '<div class="mrow"><span></span><span class="muted" style="font-size:12.5px">' + (s.grants.length ? "" : "No member has been given access yet.") + '</span><button class="btn btn-outline btn-sm"' + act("open-dlg", "give-access|" + arg) + ">" + icon("plus", "sm") + "Give access</button></div>" : "") +
      '<p class="acc-foot muted">' + (kind === "project" ? "Its teams and issues are seen by the same people, and a private team in it by fewer." : "An issue given to this team is seen only by people who see the team.") + "</p>";
  } else if (s.grants.length && (state.acc || {})[arg]) {
    list = '<p class="acc-foot muted">' + s.grants.length + (s.grants.length === 1 ? " person keeps" : " people keep") + " their access for when it is private again.</p>";
  }
  return '<div class="block"><div class="block-h"><h3 class="grow">Who can see it</h3>' + PrivateMark(kind, id) + "</div>" +
    (can ? "" : '<p class="acc-foot muted" style="padding-top:0">Owners and admins choose who sees this.</p>') + over + choice + list + "</div>";
}
Actions["acc-open"] = function (arg) {
  var p = arg.split(":"), s = accState(p[0], p[1]);
  accSet(p[0], p[1], { priv: false, grants: s.grants });
  toast((p[0] === "project" ? "Everyone in " + DATA.org.name : "Everyone who sees " + DATA.projects[team(p[1]).project].name) + " sees " + accName(p[0], p[1]) + " again.");
};
Actions["acc-remove"] = function (a) {
  var x = a.split("|"), p = x[0].split(":"), s = accState(p[0], p[1]);
  accSet(p[0], p[1], { priv: s.priv, grants: s.grants.filter(function (g) { return g[0] !== x[1]; }) });
  toast(first(x[1]) + " stops seeing " + accName(p[0], p[1]) + " from the next request.");
};
Actions["acc-give-project"] = function (a) {
  var x = a.split("|"), s = accState("project", x[0]);
  accSet("project", x[0], { priv: s.priv, grants: s.grants.concat([[x[1], viewer(), "today"]]) });
  toast(first(x[1]) + " sees " + DATA.projects[x[0]].name + " now.");
};
Actions["acc-tick"] = function (id) { state.accTick = state.accTick || {}; state.accTick[id] = !accTicked(id); };
function accTicked(id) { var t = (state.accTick || {})[id]; return t != null ? t : id === "wen" && state.q.resp === "1"; }
function tickRow(id, sub) {
  var on = accTicked(id);
  return '<button class="pick tight" role="checkbox" aria-checked="' + on + '" aria-pressed="' + on + '"' + act("acc-tick", id) + ">" + ppAv(id, 28) + '<span class="col"><b style="font-weight:600">' + esc(pp(id).name) + "</b><small>" + sub + '</small></span><span class="tick" aria-hidden="true">' + (on ? icon("check", "sm") : "") + "</span></button>";
}
Dialogs["make-private"] = function (arg) {
  var p = (arg || "project:GRM").split(":"), kind = p[0], id = p[1], name = esc(accName(kind, id)), s = accState(kind, id);
  var pk = kind === "team" ? team(id).project : id;
  var lose = plainMembers().filter(function (m) { return !s.grants.some(function (g) { return g[0] === m; }) && (kind === "project" || seesProject(pk, m)); });
  var kept = lose.filter(accTicked), gone = lose.filter(function (m) { return !accTicked(m); });
  var resp = state.q.resp === "1";
  // access=roles: the platform as it is, where a private project or team is seen by owners and admins and by nobody else.
  var roles = state.q.access === "roles";
  if (roles) { gone = lose; kept = []; }
  return '<div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="mp-h"><div class="dlg-h"><h2 id="mp-h">Make ' + name + ' private?</h2></div><div class="dlg-b col" style="gap:12px">' +
    "<p>" + (gone.length ? gone.length + (gone.length === 1 ? " member stops" : " members stop") + " seeing it" + (kind === "project" ? ", its teams and its issues" : " and the issues given to it") + " from their next request: " + names(gone) + "." : "Nobody stops seeing it.") + " Owners and admins keep seeing it." + (roles ? " Access cannot be given to one member yet, so nobody else will see it." : "") + "</p>" +
    (lose.length && !roles ? '<div class="col" style="gap:6px" role="group" aria-label="Give access to"><div class="sec-h" style="margin:0">Give access to</div>' + lose.map(function (m) { return tickRow(m, m === "wen" && resp ? "Responsible for Core team 2, and would stop seeing it" : "Sees it now"); }).join("") + "</div>" : "") +
    (resp ? '<div class="callout warn">' + icon("alert") + "<span><b>Wen Liu is responsible for " + (kind === "team" ? name : "Core team 2") + ".</b> " + (roles ? "She stops seeing the team she answers for. Choose another responsible member first, or leave it open." : "Without access she stops seeing the team she answers for, and what it asks her.") + "</span></div>" : "") +
    '<p class="faint" style="font-size:12px">' + (roles ? "Making it open again asks nothing." : "You can give and take access afterwards in this block. Making it open again asks nothing and keeps the list.") + "</p>" +
    '</div><div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><span class="grow"></span><button class="btn btn-primary"' + act("acc-private", kind + ":" + id) + ">Make private" + (kept.length ? " and give access to " + kept.length : "") + "</button></div></div>";
};
Actions["acc-private"] = function (arg) {
  var p = arg.split(":"), s = accState(p[0], p[1]);
  var add = state.q.access === "roles" ? [] : plainMembers().filter(function (m) { return accTicked(m) && !s.grants.some(function (g) { return g[0] === m; }); }).map(function (m) { return [m, viewer(), "today"]; });
  accSet(p[0], p[1], { priv: true, grants: s.grants.concat(add) });
  state.dialog = null; state.accTick = null;
  toast(accName(p[0], p[1]) + " is private now." + (add.length ? " " + add.length + (add.length === 1 ? " person was" : " people were") + " given access." : ""));
};
Dialogs["give-access"] = function (arg) {
  var p = (arg || "project:GRM").split(":"), kind = p[0], id = p[1], name = esc(accName(kind, id)), s = accState(kind, id);
  var pk = kind === "team" ? team(id).project : null;
  var rest = plainMembers().filter(function (m) { return !s.grants.some(function (g) { return g[0] === m; }); });
  var n = rest.filter(accTicked).length;
  return '<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="ga-h"><div class="dlg-h"><h2 id="ga-h">Give access to ' + name + '</h2><span class="grow"></span><button class="btn btn-ghost btn-icon" autofocus aria-label="Close"' + act("close-dialog", "force") + ">" + icon("x") + '</button></div><div class="dlg-b col" style="gap:12px">' +
    (rest.length ? '<div class="col" style="gap:6px" role="group" aria-label="Members without access">' + rest.map(function (m) { return tickRow(m, pk && !seesProject(pk, m) ? "Does not see " + esc(DATA.projects[pk].name) + ", so this alone shows nothing" : "Member"); }).join("") + "</div>" : '<p class="muted">Every member already has access.</p>') +
    '<p class="faint" style="font-size:12px">Owners and admins are not listed: they see every private project and team. A person who joins later is not added by itself.</p>' +
    '</div><div class="dlg-f"><button class="btn btn-ghost"' + act("close-dialog", "force") + '>Cancel</button><span class="grow"></span><button class="btn btn-primary"' + (n ? act("acc-give", kind + ":" + id) : " disabled") + ">" + (n ? "Give access to " + n + (n === 1 ? " person" : " people") : "Choose people") + "</button></div></div>";
};
Actions["acc-give"] = function (arg) {
  var p = arg.split(":"), s = accState(p[0], p[1]);
  var add = plainMembers().filter(function (m) { return accTicked(m) && !s.grants.some(function (g) { return g[0] === m; }); });
  accSet(p[0], p[1], { priv: s.priv, grants: s.grants.concat(add.map(function (m) { return [m, viewer(), "today"]; })) });
  state.dialog = null; state.accTick = null;
  toast(names(add).replace(/&amp;/g, "&") + (add.length === 1 ? " sees " : " see ") + accName(p[0], p[1]) + " now.");
};

// A link to something the reader cannot see. The page never says whether it is missing or private.
Screens.nothing = {
  title: "Nothing here",
  render: function () {
    return '<div class="empty">' + gremlinAv("Gremlet", 56, { mood: "asleep" }) + "<h2>Nothing here that you can see</h2><p>It does not exist, or it is private and you have not been given access. An owner or an admin can give it.</p>" + '<a class="btn btn-outline" href="' + href("inbox") + '">Go to the inbox</a></div>';
  },
};
document.addEventListener("change", function (ev) { var el = ev.target; if (el.getAttribute && el.getAttribute("data-change") === "role-set") { Actions["role-set"](el.getAttribute("data-arg"), el); render(); } });
