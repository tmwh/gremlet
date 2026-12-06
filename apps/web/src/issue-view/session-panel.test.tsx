// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { Conversation, type Names } from "./conversation";
import { type Entry, type SessionFilter, wholeSession } from "./conversation-model";
import { SessionPanel } from "./session-panel";

afterEach(cleanup);

const i18n = setupI18n({ locale: "en", messages: { en: {} } });
const at = "2026-12-01T10:00:00Z";
const entries: Entry[] = [
  {
    type: "run",
    id: "run_1",
    number: 1,
    sources: [],
    startedAt: at,
    endedAt: at,
    tokens: 1200,
    compactions: 0,
    newSession: false,
  },
  {
    type: "message",
    id: "m1",
    runId: "run_1",
    agent: "sga_lead",
    text: "hi",
    at,
    streaming: false,
  },
  {
    type: "work",
    id: "w1",
    runId: "run_1",
    startedAt: at,
    endedAt: at,
    live: false,
    steps: [
      {
        id: "r1",
        kind: "reasoning",
        agent: "sga_lead",
        name: "reasoning",
        target: "",
        text: "Weighing the plan",
        status: "done",
        at,
      },
      {
        id: "t1",
        kind: "tool",
        agent: "sga_scout",
        name: "shell",
        target: "ls",
        text: "a.ts",
        status: "ok",
        at,
      },
      {
        id: "t2",
        kind: "tool",
        agent: "sga_scout",
        name: "read",
        target: "b.ts",
        text: "b",
        status: "ok",
        at,
      },
    ],
  },
];
const isAgent = (selected: string) => (agent: string | null) => agent === selected;
const names: Names = {
  agent: (id) => ({ name: id ?? "", role: "", seed: id ?? "", lead: id === "sga_lead" }),
  member: () => "",
};

const panel = (filter: SessionFilter, onFilter = vi.fn(), onShowCompactions = vi.fn()) =>
  render(
    <I18nProvider i18n={i18n}>
      <SessionPanel
        agents={[
          { id: "sga_lead", name: "Rivet", role: "Lead", lead: true },
          { id: "sga_scout", name: "Scout", role: "Subagent", lead: false },
        ]}
        entries={entries}
        isAgent={isAgent}
        filter={filter}
        onFilter={onFilter}
        tokens={1200}
        compactions={2}
        onShowCompactions={onShowCompactions}
      />
    </I18nProvider>,
  );

test("the session pane lists each agent with its runs and steps, and choosing one filters to its session", () => {
  const onFilter = vi.fn();
  panel(wholeSession, onFilter);
  expect(screen.getByLabelText("Everyone on this issue")).toHaveProperty("checked", true);
  const scout = document.querySelector("[data-session-agent=sga_scout]");
  expect(scout?.textContent).toContain("1 run · 2 steps");
  expect(document.querySelector("[data-session-agent=sga_lead]")?.textContent).toContain(
    "1 run · 1 step",
  );
  fireEvent.click(screen.getByLabelText(/Scout/));
  expect(onFilter).toHaveBeenLastCalledWith({ ...wholeSession, agent: "sga_scout" });
  fireEvent.click(screen.getByLabelText("Reasoning summaries"));
  expect(onFilter).toHaveBeenLastCalledWith({ ...wholeSession, reasoning: true });
});

test("US-20.4 the session pane counts the issue's compactions and opens them", () => {
  const onShowCompactions = vi.fn();
  panel(wholeSession, vi.fn(), onShowCompactions);
  expect(screen.getByText("1,200 tokens")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "2 compactions" }));
  expect(onShowCompactions).toHaveBeenCalled();
});

const conversation = (filter: SessionFilter) =>
  render(
    <I18nProvider i18n={i18n}>
      <Conversation
        entries={entries}
        opening={null}
        attachments={new Map()}
        names={names}
        live={false}
        filter={filter}
      />
    </I18nProvider>,
  );
const opened = (text: string) => screen.getByText(text).closest("details")?.open;

test("a run that began a new session says so on its divider, with what the session starts from and why", () => {
  const reason = "the adapter failed: this harness cannot resume a session begun elsewhere";
  render(
    <I18nProvider i18n={i18n}>
      <Conversation
        entries={[
          {
            type: "run",
            id: "run_2",
            number: 2,
            sources: [],
            startedAt: at,
            tokens: 0,
            compactions: 0,
            newSession: true,
          },
          { type: "notice", id: "n1", level: "info", code: "session_reseeded", text: reason, at },
        ]}
        opening={null}
        attachments={new Map()}
        names={names}
        live={false}
        filter={{ ...wholeSession, agent: "sga_scout" }}
      />
    </I18nProvider>,
  );
  expect(document.querySelector("[data-run-new-session]")?.textContent).toBe("new session");
  const line = document.querySelector("[data-new-session]");
  expect(line?.textContent).toContain("The team starts a new session here");
  expect(line?.textContent).toContain("not from the whole earlier conversation");
  expect(document.querySelector("[data-new-session-reason]")?.textContent).toContain(reason);
  cleanup();
  conversation(wholeSession);
  expect(document.querySelector("[data-run-new-session]")).toBeNull();
  expect(document.querySelector("[data-new-session]")).toBeNull();
});

test("reasoning text and full tool output stay closed until the session filter shows them", () => {
  conversation(wholeSession);
  expect(screen.queryByText("Weighing the plan")).toBeNull();
  cleanup();
  conversation({ ...wholeSession, reasoning: true });
  expect(opened("Weighing the plan")).toBe(true);
  expect(opened("a.ts")).toBe(false);
  cleanup();
  conversation({ ...wholeSession, output: true });
  expect(opened("Weighing the plan")).toBe(false);
  expect(opened("a.ts")).toBe(true);
});
