import { expect, test } from "vitest";
import { budgetState, formatMetric, limitFromInput, periodStart, setInputFor } from "./usage-model";
import type { Budget } from "./usage-queries";

const budget = (extra: Partial<Budget>): Budget => ({
  id: "bud_1",
  scope: "team",
  scope_id: "tem_1",
  metric: "run_seconds",
  period: "week",
  limit: 72_000,
  used: 0,
  held: false,
  thresholds: [50, 80, 100],
  carved: { count: 0, sum_of_limits: 0 },
  period_start: "2026-11-30T00:00:00Z",
  created_at: "2026-11-30T00:00:00Z",
  updated_at: "2026-11-30T00:00:00Z",
  ...extra,
});

test("a week starts on Monday and a month on the first, in UTC", () => {
  const wednesday = new Date("2026-12-02T15:30:00Z");
  expect(periodStart("week", wednesday).toISOString()).toBe("2026-11-30T00:00:00.000Z");
  expect(periodStart("month", wednesday).toISOString()).toBe("2026-12-01T00:00:00.000Z");
  expect(periodStart("week", new Date("2026-12-06T23:00:00Z")).toISOString()).toBe(
    "2026-11-30T00:00:00.000Z",
  );
});

test("a budget is within, past a threshold, or held", () => {
  expect(budgetState(budget({ used: 10_000 }))).toEqual({ kind: "within" });
  expect(budgetState(budget({ used: 40_000 }))).toEqual({ kind: "reached", percent: 50 });
  expect(budgetState(budget({ used: 60_000 }))).toEqual({ kind: "reached", percent: 80 });
  expect(budgetState(budget({ used: 72_000 }))).toEqual({ kind: "held" });
  expect(budgetState(budget({ used: 1, held: true }))).toEqual({ kind: "held" });
});

test("run time is typed and shown in hours, the platform keeps seconds", () => {
  expect(limitFromInput("run_seconds", 25)).toBe(90_000);
  expect(limitFromInput("cost", 25)).toBe(25);
  expect(formatMetric("run_seconds", 72_000)).toBe("20 h");
  expect(formatMetric("cost", 12.5)).toBe("$12.50");
});

test("setting a budget again names its scope, metric, period and thresholds", () => {
  expect(setInputFor(budget({}), 90_000)).toEqual({
    carve: false,
    metric: "run_seconds",
    period: "week",
    limit: 90_000,
    thresholds: [50, 80, 100],
    team_id: "tem_1",
  });
  expect(setInputFor(budget({ scope: "organization", scope_id: "org_1" }), 1)).not.toHaveProperty(
    "team_id",
  );
});
