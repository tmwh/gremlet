import type { Team } from "./queries";

export function reportingOrder(teams: Team[]): { team: Team; depth: number }[] {
  const ids = new Set(teams.map((team) => team.id));
  const children = new Map<string | null, Team[]>();
  for (const team of teams) {
    const parent = team.parent_team_id && ids.has(team.parent_team_id) ? team.parent_team_id : null;
    const siblings = children.get(parent) ?? [];
    siblings.push(team);
    children.set(parent, siblings);
  }
  const seen = new Set<string>();
  const rows: { team: Team; depth: number }[] = [];
  function visit(team: Team, depth: number) {
    if (seen.has(team.id)) return;
    seen.add(team.id);
    rows.push({ team, depth });
    for (const child of children.get(team.id) ?? []) visit(child, depth + 1);
  }
  for (const root of children.get(null) ?? []) visit(root, 0);
  for (const team of teams) visit(team, 0);
  return rows;
}
