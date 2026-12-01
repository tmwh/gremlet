import { expect, test } from "vitest";
import { presetIntake } from "./project-setup-step";

test("the intake team is preset to the managing team, else the only team, else nobody", () => {
  const management = { id: "team_mgmt", parent_team_id: null };
  const development = { id: "team_dev", parent_team_id: "team_mgmt" };
  const writing = { id: "team_writing", parent_team_id: "team_mgmt" };
  expect(presetIntake([development, management, writing])).toBe("team_mgmt");
  expect(presetIntake([development])).toBe("team_dev");
  expect(presetIntake([{ ...development, parent_team_id: null }, writing])).toBe("");
  expect(presetIntake([])).toBe("");
});
