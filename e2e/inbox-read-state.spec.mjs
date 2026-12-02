import { expect, test } from "./fixtures.mjs";
import { createIssue, runs, signIn, startRunWorker } from "./runs.mjs";

const gremlet = (name, input) => ({ do: "tool", server: "gremlet", name, input });

test("smoke/US-21.1 the inbox lists an ask, a failed run and a mention, and a read mark follows its member to every client and no one else", async ({
  browser,
  page,
  platform,
  stub,
  scratch,
}) => {
  test.setTimeout(240_000);
  const api = await platform.setup();
  const organization = await api("/v1/organization");
  const owner = (await api("/v1/members")).items.find((member) => member.role === "owner");
  const member = await platform.addMember(organization.id);
  const { team } = await startRunWorker({ platform, api, stub, scratch }, [
    {
      when: "Tune the cache",
      steps: [
        gremlet("comment_add", {
          issue: "SHOP-1",
          body: "Both of you, look at the eviction numbers.",
          mentions: [owner.id, member.memberId],
        }),
        gremlet("ask_question", {
          prompt: "Which eviction policy?",
          options: [
            { label: "LRU", effect: "Evicts the least recently used entry" },
            { label: "LFU", effect: "Evicts the least frequently used entry" },
          ],
        }),
        { do: "say", text: "asked" },
      ],
    },
    {
      when: "Port the parser",
      steps: [
        gremlet("run_report", { outcome: "failed", note: "The grammar is ambiguous" }),
        { do: "say", text: "cannot" },
      ],
    },
  ]);
  const cache = await createIssue(api, { title: "Tune the cache", assignee_team_id: team.id });
  const parser = await createIssue(api, { title: "Port the parser", assignee_team_id: team.id });
  for (const issue of [cache, parser]) {
    await expect
      .poll(async () => (await runs(api, issue))[0]?.state, { timeout: 60_000 })
      .toBe("ended");
  }

  await signIn(page, platform);
  const other = await browser.newContext();
  const second = await other.newPage();
  await signIn(second, platform);
  const theirs = await browser.newContext();
  const memberPage = await theirs.newPage();
  await signIn(memberPage, platform, member);

  const cards = (client) => ({
    ask: client.getByRole("list", { name: "Needs you" }).locator('[data-notification="ask"]'),
    failed: client
      .getByRole("list", { name: "Needs you" })
      .locator('[data-notification="run_failed"]'),
    mention: client.locator('[data-notification="mention"]'),
  });
  for (const client of [page, second]) {
    await client.goto(`${platform.origin}/inbox`);
    await expect(cards(client).ask).toContainText("Which eviction policy?");
    await expect(cards(client).failed).toContainText("A run failed");
    await expect(cards(client).failed).toContainText(parser.key);
    await client
      .getByRole("navigation", { name: "Inbox lists" })
      .getByRole("link", { name: /^Updates/ })
      .click();
    await expect(cards(client).mention).toContainText("Both of you, look at the eviction numbers.");
    await expect(cards(client).mention).toHaveAttribute("data-unread", "true");
  }
  await memberPage.goto(`${platform.origin}/inbox?tab=updates`);
  await expect(cards(memberPage).mention).toHaveAttribute("data-unread", "true");
  const memberCount = () =>
    memberPage.evaluate(
      async (org) =>
        (
          await fetch("/v1/notifications/count", { headers: { "Gremlet-Organization": org } })
        ).json(),
      organization.id,
    );
  const before = await memberCount();

  await cards(page).mention.getByRole("button", { name: "Mark as read" }).click();
  await expect(cards(page).mention).not.toHaveAttribute("data-unread", /.*/);
  await expect(cards(second).mention).not.toHaveAttribute("data-unread", /.*/, { timeout: 10_000 });
  await second.reload();
  await expect(cards(second).mention).not.toHaveAttribute("data-unread", /.*/);

  await expect(cards(memberPage).mention).toHaveAttribute("data-unread", "true");
  await memberPage.reload();
  await expect(cards(memberPage).mention).toHaveAttribute("data-unread", "true");
  expect(await memberCount()).toEqual(before);

  await cards(second).mention.getByRole("button", { name: "Mark as unread" }).click();
  await expect(cards(page).mention).toHaveAttribute("data-unread", "true", { timeout: 10_000 });
  expect(await memberCount()).toEqual(before);
  await other.close();
  await theirs.close();
});
