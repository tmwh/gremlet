import { expect, test } from "vitest";
import { addressOf, parseAddress } from "./drive-address";
import { crumbs, type DriveFile, downloadBlob, entriesOf, formatSize } from "./drive-model";

const file = (path: string): DriveFile =>
  ({ path, size: 1, version: 1, media_type: "text/plain" }) as DriveFile;

test("a folder's address ends with a slash and a file's does not", () => {
  expect(parseAddress("/drive/organization/")).toEqual({
    scope: "organization",
    path: "",
    folder: true,
  });
  expect(parseAddress("/drive/organization/reports/")).toEqual({
    scope: "organization",
    path: "reports/",
    folder: true,
  });
  expect(parseAddress("/drive/project/prj_1/reports/plan.md")).toEqual({
    scope: "project",
    scopeId: "prj_1",
    path: "reports/plan.md",
    folder: false,
  });
  expect(parseAddress("/drive/member")).toEqual({ scope: "member", path: "", folder: true });
});

test("a project or team address without its id, and an unknown scope, name no Drive", () => {
  expect(parseAddress("/drive")).toBeNull();
  expect(parseAddress("/drive/project")).toBeNull();
  expect(parseAddress("/drive/team/")).toBeNull();
  expect(parseAddress("/drive/shared/a.md")).toBeNull();
});

test("an address round-trips, with each part of the path encoded", () => {
  const target = { scope: "team", scopeId: "team_1" } as const;
  const address = addressOf(target, "my notes/plan #1.md");
  expect(address).toBe("/drive/team/team_1/my%20notes/plan%20%231.md");
  expect(parseAddress(address)).toMatchObject({ path: "my notes/plan #1.md", folder: false });
  expect(addressOf({ scope: "member" }, "reports/")).toBe("/drive/member/reports/");
  expect(addressOf({ scope: "organization" })).toBe("/drive/organization/");
});

test("a listing is folded into the folders and files under a prefix", () => {
  const files = [
    file("readme.md"),
    file("reports/b.md"),
    file("reports/a.md"),
    file("reports/2025/q1.md"),
    file("research/x.md"),
  ];
  const root = entriesOf(files, "");
  expect(root.folders).toEqual([
    { name: "reports", prefix: "reports/", count: 3 },
    { name: "research", prefix: "research/", count: 1 },
  ]);
  expect(root.files.map((f) => f.path)).toEqual(["readme.md"]);
  const reports = entriesOf(files, "reports/");
  expect(reports.folders).toEqual([{ name: "2025", prefix: "reports/2025/", count: 1 }]);
  expect(reports.files.map((f) => f.path)).toEqual(["reports/a.md", "reports/b.md"]);
});

test("sizes use units of 1024 and the page's own words", () => {
  expect(formatSize(900)).toBe("900 B");
  expect(formatSize(2150)).toBe("2.1 KB");
  expect(formatSize(184 * 1024)).toBe("184 KB");
  expect(formatSize(3 * 1024 * 1024)).toBe("3 MB");
});

test("a breadcrumb names each folder with its prefix", () => {
  expect(crumbs("reports/2025/")).toEqual([
    { name: "reports", prefix: "reports/" },
    { name: "2025", prefix: "reports/2025/" },
  ]);
  expect(crumbs("")).toEqual([]);
});

test("a download is never typed as a page or a script", async () => {
  const content = (media_type: string) =>
    ({ text: "<svg/>", file: { media_type } }) as Parameters<typeof downloadBlob>[0];
  expect(downloadBlob(content("text/html")).type).toBe("application/octet-stream");
  expect(downloadBlob(content("image/svg+xml")).type).toBe("application/octet-stream");
  expect(downloadBlob(content("text/plain,text/html")).type).toBe("application/octet-stream");
  expect(downloadBlob(content("image/png")).type).toBe("image/png");
  expect(await downloadBlob(content("text/plain")).text()).toBe("<svg/>");
});
