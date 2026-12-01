import { expect, test } from "vitest";
import { notificationFromPush } from "./push";

const origin = "https://gremlet.example";

test("a push names the issue and opens it", () => {
  expect(
    notificationFromPush(
      JSON.stringify({ kind: "ask", issue: "GRM-142", title: "Rivet asks: which retry limit?" }),
      origin,
    ),
  ).toMatchObject({
    title: "Rivet asks: which retry limit?",
    options: { body: "GRM-142", tag: "issue:GRM-142", data: { url: "/issues?issue=GRM-142" } },
  });
});

test("a deep link on the instance wins, and a link elsewhere is ignored", () => {
  const open = (url: string) =>
    notificationFromPush(JSON.stringify({ issue: "GRM-7", url }), origin).options.data.url;
  expect(open("/issues?issue=GRM-7&dialog=palette")).toBe("/issues?issue=GRM-7&dialog=palette");
  expect(open(`${origin}/inbox#asks`)).toBe("/inbox#asks");
  expect(open("https://elsewhere.example/issues?issue=GRM-7")).toBe("/issues?issue=GRM-7");
  expect(open("javascript:alert(1)")).toBe("/issues?issue=GRM-7");
  expect(open(`${origin}//elsewhere.example/x`)).toBe("/issues?issue=GRM-7");
});

test("an empty or broken payload still opens the inbox", () => {
  for (const body of [undefined, "", "not json", "[]", "null"]) {
    expect(notificationFromPush(body, origin)).toMatchObject({
      title: "Gremlet",
      options: { data: { url: "/inbox" } },
    });
  }
});
