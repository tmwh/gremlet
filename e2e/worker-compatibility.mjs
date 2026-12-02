import assert from "node:assert/strict";
import { constants } from "node:fs";
import { access } from "node:fs/promises";
import { expect, test } from "./fixtures.mjs";
import { createIssue, pairWorker, runs, startRunWorker } from "./runs.mjs";

test("US-28.2 the pinned 1.0 worker pairs, finishes work and checkpoints on the 1.1 platform", async ({
  platform,
  scratch,
  stub,
}) => {
  const workerBin = process.env.GREMLET_COMPAT_WORKER_BIN;
  const stubBin = process.env.GREMLET_COMPAT_STUB_BIN;
  assert.ok(workerBin && stubBin, "the pinned worker and stub harness are required");
  await access(workerBin, constants.X_OK);
  await access(stubBin, constants.X_OK);
  const api = await platform.setup();
  const { project, team, workerId } = await startRunWorker(
    { platform, api, stub: { program: stubBin }, scratch, workerBin },
    [
      {
        when: "write proof on the pinned worker",
        steps: [
          { do: "tool", name: "write", input: { path: "proof.txt", text: "checkpoint witness\n" } },
          { do: "say", text: "the pinned worker wrote the proof" },
        ],
      },
    ],
    "pinned-worker",
  );
  expect(await platform.workerProtocolMinor(workerId)).toBe(0);
  const issue = await createIssue(api, {
    title: "write proof on the pinned worker",
    project_id: project.id,
    assignee_team_id: team.id,
  });
  await expect.poll(async () => (await runs(api, issue))[0]?.state).toBe("ended");
  const [run] = await runs(api, issue);
  expect(run.outcome).toBe("finished");
  const transcript = await api(`/v1/issues/${issue.id}/transcript`);
  expect(transcript.items).toEqual(
    expect.arrayContaining([
      expect.objectContaining({
        kind: "message",
        run_id: run.id,
        payload: expect.objectContaining({ text: "the pinned worker wrote the proof" }),
      }),
    ]),
  );
  await expect
    .poll(() => platform.workerCheckpoint(run.id, workerId))
    .toMatchObject({ bytes: expect.any(Number), git_operation: "unknown" });

  const currentId = await pairWorker(platform, api, "current-worker");
  platform
    .worker("current-worker")
    .run("--stub-harness", stub.program, "--stub-script", stub.script);
  await expect.poll(() => platform.workerProtocolMinor(currentId)).toBe(1);
});
