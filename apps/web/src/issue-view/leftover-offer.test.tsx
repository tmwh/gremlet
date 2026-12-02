// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { LeftoverOffer } from "./leftover-offer";

afterEach(cleanup);

const i18n = setupI18n({ locale: "en", messages: { en: {} } });
const leftover = {
  id: "ckpt_1",
  worker_id: "wrk_1",
  run_id: "run_1",
  attempt: 1,
  size: 2_400_000,
  created_at: "2026-12-01T10:00:00Z",
  superseded: false,
};
const show = (
  props: Partial<Parameters<typeof LeftoverOffer>[0]> = {},
  onDecide = vi.fn(async () => undefined as string | undefined),
) => {
  render(
    <I18nProvider i18n={i18n}>
      <LeftoverOffer
        leftovers={[leftover]}
        workerName={(id) => (id === "wrk_1" ? "laptop" : undefined)}
        onDecide={onDecide}
        {...props}
      />
    </I18nProvider>,
  );
  return onDecide;
};

test("an issue without a leftover offers nothing", () => {
  show({ leftovers: [] });
  expect(document.querySelector("[data-leftover-offer]")).toBeNull();
});

test("a leftover names its worker and its size, and the next run can start from it", () => {
  const onDecide = show();
  expect(screen.getByText(/laptop came back after its run was ended/)).toBeTruthy();
  expect(screen.getByText(/2\.4 MB/)).toBeTruthy();
  expect(screen.getByText(/The next run can start from it\./)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Start from it" }));
  expect(onDecide).toHaveBeenCalledWith("ckpt_1", true);
});

test("a superseded leftover says that starting from it sets newer work aside", () => {
  show({ leftovers: [{ ...leftover, superseded: true }] });
  expect(screen.getByText(/newer work since/)).toBeTruthy();
});

test("a refused decision shows why", async () => {
  const onDecide = show(
    {},
    vi.fn(async () => "the issue has a run under way: stop it or let it end first"),
  );
  fireEvent.click(screen.getByRole("button", { name: "Discard" }));
  expect(onDecide).toHaveBeenCalledWith("ckpt_1", false);
  await waitFor(() => expect(screen.getByRole("alert").textContent).toContain("run under way"));
});
