import { expect, test } from "vitest";
import { repositoryLabel } from "./format";

test("a repository is named by its remote, never by its id", () => {
  const name = (remote: string) => repositoryLabel(remote, "rep_fallback");
  expect(name("https://git.example.test/acme/atlas.git")).toBe("git.example.test/acme/atlas.git");
  expect(name("git@github.com:acme/atlas.git")).toBe("github.com/acme/atlas.git");
  expect(name("file:///srv/git/acme/atlas.git")).toBe("acme/atlas.git");
  expect(name("/srv/git/atlas")).toBe("git/atlas");
  expect(name("")).toBe("rep_fallback");
});
