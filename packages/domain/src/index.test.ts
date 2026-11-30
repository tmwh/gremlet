import { expect, test } from "vitest";
import { productName } from "./index";

test("the product has a name", () => {
  expect(productName).toBe("Gremlet");
});
