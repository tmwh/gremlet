export type StepId = "worker" | "harness" | "repository" | "team" | "issue";

export type Facts = {
  workerOnline: boolean;
  harnessReady: boolean;
  repository: boolean;
  team: boolean;
  issue: boolean;
};

export const stepOrder: StepId[] = ["worker", "harness", "repository", "team", "issue"];

/** The five steps from an empty instance, each done or not; the first one not done is the current step. */
export function checklistSteps(facts: Facts) {
  const done: Record<StepId, boolean> = {
    worker: facts.workerOnline,
    harness: facts.harnessReady,
    repository: facts.repository,
    team: facts.team,
    issue: facts.issue,
  };
  const current = stepOrder.find((id) => !done[id]);
  return {
    steps: stepOrder.map((id) => ({
      id,
      state: done[id]
        ? ("done" as const)
        : id === current
          ? ("current" as const)
          : ("locked" as const),
    })),
    complete: current === undefined,
  };
}
