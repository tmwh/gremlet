// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { RunModel } from "./run-model";

afterEach(cleanup);

const i18n = setupI18n({ locale: "en", messages: { en: {} } });

const team = {
  id: "team_1",
  name: "Development",
  harness: "oh_my_pi",
  agents: [
    {
      id: "agt_1",
      kind: "lead",
      name: "Pip",
      handle: "lead",
      model: "anthropic/claude-sonnet-5-5",
      effort: "medium",
    },
  ],
} as unknown as Parameters<typeof RunModel>[0]["team"];

const issue = (extra: Record<string, unknown> = {}) =>
  ({
    id: "iss_1",
    key: "GRM-1",
    title: "One",
    status: "todo",
    assignee_team_id: "team_1",
    model: null,
    effort: null,
    ...extra,
  }) as unknown as Parameters<typeof RunModel>[0]["issue"];

const show = (props: { issue?: ReturnType<typeof issue>; team?: typeof team } = {}) => {
  const onSave = vi.fn(async () => undefined as string | undefined);
  render(
    <I18nProvider i18n={i18n}>
      <RunModel
        issue={props.issue ?? issue()}
        team={props.team === undefined ? team : props.team}
        onSave={onSave}
      />
    </I18nProvider>,
  );
  return onSave;
};

test("an issue without its own model shows the team lead's", () => {
  show();
  expect(document.querySelector("[data-run-model-value]")?.textContent).toBe(
    "anthropic/claude-sonnet-5-5 · medium",
  );
  expect(screen.getByText("The team's, until this issue sets one.")).toBeTruthy();
});

test("an issue with its own model says so", () => {
  show({ issue: issue({ model: "anthropic/claude-opus-5-5", effort: "high" }) });
  expect(document.querySelector("[data-run-model-value]")?.textContent).toBe(
    "anthropic/claude-opus-5-5 · high",
  );
  expect(screen.getByText("Set on this issue only.")).toBeTruthy();
});

test("saving sends the model and the effort for this issue alone", async () => {
  const onSave = show();
  fireEvent.click(screen.getByRole("button", { name: "Change" }));
  fireEvent.change(screen.getByLabelText("Model"), {
    target: { value: "anthropic/claude-opus-5-5" },
  });
  fireEvent.change(screen.getByLabelText("Effort"), { target: { value: "high" } });
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  await waitFor(() => expect(onSave).toHaveBeenCalledWith("anthropic/claude-opus-5-5", "high"));
  await waitFor(() => expect(screen.queryByLabelText("Model")).toBeNull());
});

test("an empty pair puts the issue back on the team's", async () => {
  const onSave = show({ issue: issue({ model: "anthropic/claude-opus-5-5", effort: "high" }) });
  fireEvent.click(screen.getByRole("button", { name: "Change" }));
  fireEvent.change(screen.getByLabelText("Model"), { target: { value: " " } });
  fireEvent.change(screen.getByLabelText("Effort"), { target: { value: "" } });
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  await waitFor(() => expect(onSave).toHaveBeenCalledWith(null, null));
});

test("a model the harness cannot take is refused in place", async () => {
  const onSave = vi.fn(
    async () => "oh_my_pi takes a model written provider/model; gpt-6-luna names no provider",
  );
  render(
    <I18nProvider i18n={i18n}>
      <RunModel issue={issue()} team={team} onSave={onSave} />
    </I18nProvider>,
  );
  fireEvent.click(screen.getByRole("button", { name: "Change" }));
  fireEvent.change(screen.getByLabelText("Model"), { target: { value: "gpt-6-luna" } });
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  expect((await screen.findByRole("alert")).textContent).toContain("provider/model");
  expect(screen.getByLabelText("Model")).toBeTruthy();
});
