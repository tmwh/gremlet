import { expect, test } from "vitest";
import { addressOf, parseAddress } from "./drive-address";

test("an address names the Drive, and a trailing slash names a folder", () => {
  expect(parseAddress("/drive/organization/")).toEqual({
    scope: "organization",
    path: "",
    folder: true,
  });
  expect(parseAddress("/drive/project/prj_1/reports/plan.md")).toEqual({
    scope: "project",
    scopeId: "prj_1",
    path: "reports/plan.md",
    folder: false,
  });
  expect(parseAddress("/drive/team/")).toBeNull();
  expect(parseAddress("/drive/other/")).toBeNull();
});

test("an address round-trips a path with characters that need escaping", () => {
  const target = { scope: "member" as const };
  const address = addressOf(target, "notes/a b#1.md", false);
  expect(address).toBe("/drive/member/notes/a%20b%231.md");
  expect(parseAddress(address)).toMatchObject({ path: "notes/a b#1.md", folder: false });
});
