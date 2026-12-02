import { mkdir, writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { expect, test } from "./fixtures.mjs";
import { signIn, startRunWorker } from "./runs.mjs";

export async function checkMemberCli({ page, platform, stub, scratch }) {
  test.skip(process.platform !== "linux", "Uses an isolated Linux credential store fixture");
  test.setTimeout(120_000);
  const cliHome = resolve(scratch, "member-cli");
  await mkdir(cliHome, { mode: 0o700 });
  const secret = resolve(cliHome, "secret-tool");
  await writeFile(
    secret,
    [
      "#!/bin/sh",
      "umask 077",
      'case "$1" in',
      '  store) cat > "$HOME/fixture-sign-in";;',
      '  lookup) [ -f "$HOME/fixture-sign-in" ] && cat "$HOME/fixture-sign-in";;',
      '  clear) rm -f "$HOME/fixture-sign-in";;',
      "  *) exit 2;;",
      "esac",
      "",
    ].join("\n"),
    { mode: 0o700 },
  );
  const cli = (...args) =>
    platform.memberCli(args, { HOME: cliHome, PATH: `${cliHome}:/usr/bin:/bin` });
  const result = async (child, status = 0) => {
    await expect.poll(() => child.status, { timeout: 15_000 }).toBe(status);
    return child.stdout;
  };

  const api = await platform.setup();
  await signIn(page, platform);
  const login = cli("login", platform.origin, "--no-browser");
  const shortCode = () => login.stderr.match(/and enter code ([A-Z0-9]{4}-[A-Z0-9]{4})\./)?.[1];
  await expect.poll(() => Boolean(shortCode())).toBe(true);
  expect(login.status).toBeUndefined();
  await page.goto(`${platform.origin}/device`);
  await page.getByLabel("Code from your terminal").fill(shortCode());
  await page.getByRole("button", { name: "Continue", exact: true }).click();
  const review = page.locator('[data-device-state="review"]');
  await expect(review.locator("[data-scope]")).toHaveCount(2);
  await expect(review.locator('[data-scope="read"]')).toBeChecked();
  await expect(review.locator('[data-scope="issues"]')).toBeChecked();
  await review.getByRole("button", { name: "Approve", exact: true }).click();
  await expect(page.locator('[data-device-state="approved"]')).toBeVisible();
  await result(login);
  const organization = login.stderr.match(/Signed in to (org_[0-9a-f]{32})\./)?.[1];
  expect(Boolean(organization)).toBe(true);
  const authorizations = async () => (await api("/v1/oauth-authorizations")).items;
  const signedIn = await authorizations();
  expect(signedIn).toHaveLength(1);
  expect([...signedIn[0].scopes].sort()).toEqual(["issues", "read"]);
  await result(cli("project", "create", "--name", "Not permitted", "--key", "NO", "--json"), 4);

  const title = "CLI live steer";
  const start = "cli-follow-start";
  const steer = "cli-steer-delivery";
  const { team } = await startRunWorker({ platform, api, stub, scratch }, [
    {
      when: title,
      steps: [
        { do: "say", text: start },
        { do: "tool", name: "shell", input: { command: "sleep 25" } },
        { do: "say", text: "cli-follow-end {{steers}}" },
      ],
    },
  ]);
  const issue = JSON.parse(
    await result(cli("issue", "create", "--title", title, "--assignee-team-id", team.id, "--json")),
  );
  const follow = cli("issue", "follow", issue.id, "--json");
  const transcript = () =>
    follow.stdout
      .slice(0, Math.max(0, follow.stdout.lastIndexOf("\n")))
      .split("\n")
      .filter(Boolean)
      .map((line) => JSON.parse(line))
      .filter((frame) => frame.event === "transcript")
      .map((frame) => frame.data);
  const message = (text) =>
    transcript().find((event) => event.kind === "message" && event.payload.text === text);
  try {
    await expect.poll(() => Boolean(message(start)), { timeout: 20_000 }).toBe(true);
    const receipt = JSON.parse(
      await result(cli("issue", "steer", issue.id, "--body", steer, "--json")),
    );
    expect(receipt.comment.delivery).toBe("steer");
    const end = `cli-follow-end ${steer}`;
    await expect.poll(() => Boolean(message(end)), { timeout: 35_000 }).toBe(true);
    const accepted = transcript().find(
      (event) => event.kind === "steer.accepted" && event.payload.comment_id === receipt.comment.id,
    );
    expect(accepted?.seq).toBeGreaterThan(message(start).seq);
    expect(message(end).seq).toBeGreaterThan(accepted.seq);
  } finally {
    await follow.stop();
  }
  await result(cli("logout"));
  expect(await authorizations()).toHaveLength(0);
  await result(cli("issue", "list", "--json"), 3);

  const { token, api_token } = await api("/v1/api-tokens", {
    method: "POST",
    status: 201,
    data: { name: "Read-only CLI fixture", audiences: ["api"], scopes: ["read"] },
  });
  const file = resolve(cliHome, "pat");
  await writeFile(file, token, { mode: 0o600 });
  const headless = ["--instance", platform.origin, "--org", organization, "--token-file", file];
  const listing = JSON.parse(await result(cli("issue", "list", ...headless, "--json")));
  expect(listing.items.some((item) => item.id === issue.id)).toBe(true);
  await result(cli("issue", "create", "--title", "Not permitted", ...headless, "--json"), 4);
  await api("/v1/api-tokens/revoke", { method: "POST", data: { id: api_token.id } });
  await result(cli("issue", "list", ...headless, "--json"), 3);
}
