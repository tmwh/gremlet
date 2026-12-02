import { expect, test } from "vitest";
import { blobType, isInlineImage } from "./attachment-type";

test("only png, jpeg, gif and webp are pictures, whatever the case or parameters", () => {
  for (const type of ["image/png", "IMAGE/JPEG", "image/gif; charset=binary", " image/webp"])
    expect(isInlineImage(type), type).toBe(true);
  for (const type of [
    "image/svg+xml",
    "image/svg+xml; charset=utf-8",
    "image/x-icon",
    "image/avif",
    "text/html",
    "application/xhtml+xml",
    "text/xml",
    "application/javascript",
    "",
  ])
    expect(isInlineImage(type), type).toBe(false);
});

test("a blob is never given a type a browser would run as a page", () => {
  expect(blobType("image/png")).toBe("image/png");
  expect(blobType("IMAGE/PNG; q=1")).toBe("image/png");
  for (const type of [
    "image/svg+xml",
    "text/html",
    "application/xhtml+xml",
    "text/xml",
    "text/plain",
  ])
    expect(blobType(type), type).toBe("application/octet-stream");
});
