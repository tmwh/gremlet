import { expect, test } from "./fixtures.mjs";
import { createIssue, runs, signIn, startRunWorker } from "./runs.mjs";

const gremlet = (name, input) => ({ do: "tool", server: "gremlet", name, input });

// Signs the worker in to oh-my-pi with the subscription the development template's lead model
// names, through the sign-in terminal, typing the stub's code.
async function signInToOhMyPi(platform, api, workerId) {
  const named = { worker_id: workerId, harness: "oh_my_pi", provider: "openai-codex" };
  const notice = await api(`/v1/workers/logins/notice?${new URLSearchParams(named)}`);
  await api("/v1/workers/logins/acknowledge", {
    method: "POST",
    data: {
      ...named,
      notice_version: notice.version,
      ...(notice.confirmation ? { confirmation: notice.confirmation } : {}),
    },
  });
  const terminal = await api("/v1/workers/logins/sign-in", {
    method: "POST",
    status: 201,
    data: named,
  });
  const socket = new WebSocket(platform.origin.replace(/^http/, "ws") + terminal.stream_path, [
    "gremlet-terminal.v1",
    terminal.ticket,
  ]);
  socket.binaryType = "arraybuffer";
  return new Promise((resolve, reject) => {
    let seen = "";
    socket.onerror = () =>
      reject(new Error(`the sign-in terminal failed after: ${JSON.stringify(seen)}`));
    socket.onmessage = ({ data }) => {
      if (typeof data === "string") return resolve(JSON.parse(data));
      seen += Buffer.from(data).toString();
      if (seen.includes("paste the code here") && !seen.includes("\u0000typed")) {
        seen += "\u0000typed";
        socket.send(Buffer.from("4321\r"));
      }
    };
  });
}

test("smoke/on-demand-hiring a team hired on demand by the managing team's lead shows who hired it and for which issue", async ({
  page,
  platform,
  stub,
  scratch,
}) => {
  test.setTimeout(180_000);
  const api = await platform.setup();
  const { project } = await startRunWorker({ platform, api, stub, scratch }, [
    {
      when: "Staff the checkout",
      steps: [
        gremlet("hire_draft", { child_key: "development", issue: "SHOP-2" }),
        gremlet("hire_submit", { hire_request_id: "{{last_id}}" }),
        { do: "say", text: "asked for a hire" },
      ],
    },
  ]);
  await api("/v1/organization/keys", {
    method: "POST",
    data: { harness: "claude_code", api_key: "e2e-not-a-real-key" },
  });
  const [worker] = (await api("/v1/workers")).items;
  expect(await signInToOhMyPi(platform, api, worker.id)).toMatchObject({ exit_code: 0 });
  const preview = await api("/v1/templates/gremlet/instantiate-preview", {
    method: "POST",
    data: { project_id: project.id },
  });
  await api("/v1/templates/gremlet/instantiate", {
    method: "POST",
    data: { project_id: project.id, preview_hash: preview.hash },
  });
  const teams = (await api(`/v1/teams?project_id=${project.id}`)).items;
  const management = teams.find((team) => team.name === "Management");
  const development = teams.find((team) => team.name === "Development");
  await createIssue(api, { title: "Keep Development busy", assignee_team_id: development.id });
  const issue = await createIssue(api, {
    title: "Staff the checkout",
    assignee_team_id: management.id,
  });
  expect(issue.key).toBe("SHOP-2");
  await expect
    .poll(async () => (await runs(api, issue))[0]?.state, { timeout: 60_000 })
    .toBe("ended");
  const [hire] = (await api(`/v1/hires?team_id=${management.id}`)).items;
  expect(hire).toMatchObject({
    state: "pending",
    requested_by_agent: "lead",
    approval_id: expect.any(String),
  });

  await signIn(page, platform);
  await page.goto(`${platform.origin}/settings/approvals`);
  const waiting = page.getByRole("region", { name: "Waiting for a decision" });
  const card = waiting.locator('[data-request="approval"]', { hasText: "Gaffer asks to hire" });
  await card.getByRole("button", { name: "Approve" }).click();
  await expect(card).toContainText("This cannot be undone. Press the action again to approve it.");
  await card
    .getByRole("button", {
      name: "Hire development (development-oh-my-pi@1) on demand under this team",
    })
    .click();
  let hired;
  await expect
    .poll(
      async () => {
        hired = (await api(`/v1/teams?project_id=${project.id}`)).items.find(
          (team) => team.origin === "on_demand",
        );
        return hired?.parent_team_id;
      },
      { timeout: 30_000 },
    )
    .toBe(management.id);

  await page.goto(`${platform.origin}/teams/${hired.id}`);
  const banner = page.getByRole("status", { name: "Hired on demand" });
  await expect(banner).toContainText("Gaffer of Management hired this team");
  await expect(banner.getByRole("link", { name: "SHOP-2" })).toBeVisible();
  await expect(banner.getByRole("button", { name: "Keep this team" })).toBeVisible();
  await expect(banner.getByRole("button", { name: "Dismiss" })).toBeVisible();

  await banner.getByRole("button", { name: "Keep this team" }).click();
  const keep = page.getByRole("dialog", { name: `Keep ${hired.name}?` });
  await keep.getByRole("button", { name: `Keep ${hired.name}`, exact: true }).click();
  await expect(banner).toBeHidden();
  await expect.poll(async () => (await api(`/v1/teams/${hired.id}`)).origin).toBe("standing");
});
