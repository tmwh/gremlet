// The demo bar: jump to a screen, and put the screen in a state.
var JUMP = [["issue/GRM-142", "Issue with a live run"], ["inbox", "Inbox"], ["issues", "Issues"], ["team/core", "Team: chat"], ["team/core/issues", "Team: queue"], ["team/core/roster", "Team: roster"], ["team/core/context", "Team: context"], ["team/mgmt", "Team: free, chat-first"], ["org", "Organization: chart"], ["projects", "Organization: by project"], ["project/GRM", "Project: teams"], ["project/GRM/issues", "Project: issues"], ["project/GRM/context", "Project: context"], ["project/GRM/workspace", "Project: workspace"], ["project/GRM/settings", "Project: settings"], ["issue/GRM-120", "Issue: hire request, refused write"], ["settings/hiring", "Hiring policy"], ["settings/guards", "Run guards"], ["team/launch", "Team: needs you"], ["team/mgmt/settings", "Team: staffing"], ["team/core2", "Team: hired on demand"], ["settings/templates", "Team templates"], ["workers", "Workers"], ["worker/atlas", "Worker"], ["usage", "Usage and budgets"], ["settings/notifications", "Settings"], ["welcome", "Empty instance"], ["desktop", "Desktop tray"]];
var RUNS = [["live", "Live run"], ["needs", "Needs you"], ["stopped", "Stopped"], ["worker-offline", "Worker offline"], ["limit", "Waiting on a limit"], ["budget", "Paused by budget"], ["reseeded", "Session re-seeded"], ["checkout", "Waiting for the checkout"], ["disk", "Held: disk full"], ["capped", "Holding triggers"], ["noprogress", "Held: no progress"], ["recovery", "Needs recovery"], ["ended", "Ended without its worker"]];
var SCEN = [["normal", "Loaded"], ["loading", "Loading"], ["empty", "Empty"], ["error", "Error"], ["offline", "You are offline"]];
function demoControls() {
  var cur = [state.route.name].concat(state.route.args).join("/");
  var sel = function (id, list, val) { return '<select id="' + id + '" aria-label="' + id + '">' + list.map(function (o) { return '<option value="' + o[0] + '"' + (o[0] === val ? " selected" : "") + ">" + o[1] + "</option>"; }).join("") + "</select>"; };
  return '<span class="muted">Screen</span>' + sel("demo-jump", JUMP, cur) + (state.route.name === "issue" || state.route.name === "inbox" || state.route.name === "issues" || state.route.name === "usage" || (state.route.name === "project" && state.route.args[1] === "workspace") || (state.route.name === "team" && state.route.args[0] === "core") ? '<span class="muted">Run</span>' + sel("demo-run", RUNS, state.run) : "") + '<span class="muted">State</span>' + sel("demo-scen", SCEN, state.scenario);
}
document.addEventListener("change", function (ev) {
  if (ev.target.id === "demo-jump") go(ev.target.value);
  if (ev.target.id === "demo-run") { state.run = ev.target.value; state.stick = true; render(); }
  if (ev.target.id === "demo-scen") { state.scenario = ev.target.value; render(); }
  if (ev.target.id === "demo-theme") { Actions["set-theme"](ev.target.value); render(); }
});
