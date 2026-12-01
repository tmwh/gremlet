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
    var body = state.scenario === "empty" ? '<div class="empty">' + gremlinAv("Gremlet", 56, { mood: "asleep" }) + "<h2>No workers yet</h2><p>A worker is a machine your gremlins live in. Pair this computer, a server, or both. Workers call out to Gremlet; nothing has to be opened to the internet.</p><button class=\"btn btn-primary\"" + act("dialog", "pair") + ">Add worker</button></div>" :
      '<div class="page"><table class="tbl cards"><thead><tr><th>Worker</th><th>State</th><th>Load</th><th>Harnesses</th><th class="only-desk">Pool</th></tr></thead><tbody>' + rows + "</tbody></table></div>";
    return ScenarioBanner() + '<header class="vh"><h1>Workers</h1><span class="grow"></span><button class="btn btn-primary"' + act("dialog", "pair") + ">" + icon("plus", "sm") + "Add worker</button></header>" + body;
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

