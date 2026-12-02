// Which parts of a team's context a harness loads itself and which arrive through the Gremlet
// toolset, in the words the adapters' own context flags support. Every harness Gremlet drives
// lists no native rule index today, so index rules and memory always reach an agent through the
// toolset; a path-triggered rule reaches it through the worker's watcher as a steer, after the
// step that touched the file. What does differ is the repository's own instruction files: the
// harness reads those natively, and the adapter hides them from agents they are not addressed
// to either once per session or per subagent.
export type ContextDelivery = {
  natively: string[];
  throughToolset: string[];
  files: string;
};

export function contextDelivery(harness: string): ContextDelivery {
  const natively = ["Always rules, in the system text of the run."];
  const files =
    harness === "claude_code"
      ? "Repository files are read by the harness itself, and hidden per subagent: a subagent the files are not addressed to does not see them."
      : "Repository files are read by the harness itself, and hidden per session: the lead's session reads them once, so a subagent that is not the addressee still shares what that session read.";
  return {
    natively,
    throughToolset: [
      "Index rules and memory: the agent gets a one-line description and opens the full text with the toolset's rule_read or memory_get.",
      "Trigger rules: the worker's watcher notices the matched label or path and sends the rule as a steer, so it can arrive one step after the agent touched the file.",
    ],
    files,
  };
}
