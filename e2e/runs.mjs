import { writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { admin, expect } from "./fixtures.mjs";

export async function signIn(
  page,
  platform,
  { email = admin.email, password = admin.password } = {},
) {
  await page.goto(`${platform.origin}/sign-in`);
  await page.getByLabel("Email").fill(email);
  await page.getByLabel("Password").fill(password);
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(page).toHaveURL(`${platform.origin}/issues`);
}

// Pairs `name` as the owner's personal worker, which runs attempts on the host, and returns its
// id; `data` adds fields to the confirmation, such as the pool.
export async function pairWorker(platform, api, name, data = {}, workerBin) {
  const pairing = platform.worker(name, workerBin).pair();
  await expect.poll(() => pairing.stdout.includes("Pairing code:")).toBe(true);
  const code = pairing.stdout.match(/Pairing code: (\S+)/)[1];
  const { id } = await api("/v1/worker-pairings/confirm", {
    method: "POST",
    status: 201,
    data: { code, ...data },
  });
  await expect.poll(() => pairing.status).toBe(0);
  return id;
}

// A worker that runs every harness on the stub, playing the given script, and the
// organization's codex key. Runs of a codex team then really start on it.
export async function startRunWorker(
  { platform, api, stub, scratch, workerBin },
  lead,
  name = "runner",
) {
  const script = resolve(scratch, `${name}-script.json`);
  await writeFile(script, JSON.stringify({ lead, subagents: [] }));
  await api("/v1/organization/keys", {
    method: "POST",
    data: { harness: "codex", api_key: "e2e-not-a-real-key" },
  });
  const id = await pairWorker(platform, api, name, {}, workerBin);
  platform.worker(name, workerBin).run("--stub-harness", stub.program, "--stub-script", script);
  await expect
    .poll(async () => (await api("/v1/workers")).items.find((w) => w.id === id)?.status)
    .toBe("online");
  const project = await api("/v1/projects", {
    method: "POST",
    status: 201,
    data: { name: "Shop", key: "SHOP" },
  });
  const team = await api("/v1/teams", {
    method: "POST",
    status: 201,
    data: {
      project_id: project.id,
      name: "Core team",
      harness: "codex",
      lead: { name: "Rivet", role_description: "Core team lead" },
    },
  });
  return { project, team, workerId: id };
}

export const createIssue = (api, data) => api("/v1/issues", { method: "POST", status: 201, data });

export const runs = async (api, issue) => (await api(`/v1/runs?issue=${issue.id}`)).items;
