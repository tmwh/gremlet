// @vitest-environment jsdom
import { setupI18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";

vi.mock("./queries", () => ({
  useAttachmentContent: () => ({
    url: "blob:http://app.test/abc",
    isError: false,
    isFetching: false,
  }),
}));

import { Attachments } from "./conversation";

afterEach(cleanup);

const i18n = setupI18n({ locale: "en", messages: { en: {} } });
const attachment = (id: string, filename: string, media_type: string) =>
  ({ id, filename, media_type, size: 2048 }) as Parameters<
    typeof Attachments
  >[0]["attachments"][number];

const show = (...attachments: Parameters<typeof Attachments>[0]["attachments"]) =>
  render(
    <I18nProvider i18n={i18n}>
      <Attachments attachments={attachments} />
    </I18nProvider>,
  );

test("an SVG is a download chip, never an image and never a link to a blob page", () => {
  show(attachment("a1", "logo.svg", "image/svg+xml"));
  expect(screen.getByRole("button", { name: /logo\.svg/ })).toBeTruthy();
  expect(document.querySelector("img")).toBeNull();
  expect(document.querySelector('a[target="_blank"]')).toBeNull();
  expect(document.querySelector('a[href^="blob:"]:not([download])')).toBeNull();
});

test("a png is shown in place and linked", () => {
  show(attachment("a2", "shot.png", "image/png"));
  expect(screen.getByRole("img", { name: "shot.png" })).toBeTruthy();
  expect(document.querySelector('a[target="_blank"]')?.getAttribute("href")).toBe(
    "blob:http://app.test/abc",
  );
});
