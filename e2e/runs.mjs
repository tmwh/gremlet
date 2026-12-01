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

// A worker that runs every harness on the stub, playing the given script, and a codex API key
// account for the organization. Runs of a codex team then really start on it.
export async function startRunWorker({ platform, api, stub, scratch }, lead, name = "runner") {
  const script = resolve(scratch, `${name}-script.json`);
  await writeFile(script, JSON.stringify({ lead, subagents: [] }));
  await api("/v1/accounts", {
    method: "POST",
    status: 201,
    data: { harness: "codex", kind: "api_key", label: "Stub key", api_key: "e2e-not-a-real-key" },
  });
  const { token } = await api("/v1/enrollment-tokens", { method: "POST", status: 201, data: {} });
  const worker = platform.worker(name);
  await worker.enroll(token);
  worker.run("--stub-harness", stub.program, "--stub-script", script);
  await expect
    .poll(async () => (await api("/v1/workers")).items.find((w) => w.status === "online")?.id)
    .toBeTruthy();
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
  return { project, team };
}

export const createIssue = (api, data) => api("/v1/issues", { method: "POST", status: 201, data });

export const runs = async (api, issue) => (await api(`/v1/runs?issue=${issue.id}`)).items;
