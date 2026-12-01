import { mkdirSync, writeFileSync } from "node:fs";
import { writeReport } from "./report.mjs";

export default class AcceptanceReport {
  results = new Map();

  onTestEnd(test, result) {
    this.results.set(test.title.split(" ", 1)[0], result.status);
  }

  onEnd() {
    const directory = new URL("../target/e2e/", import.meta.url);
    mkdirSync(directory, { recursive: true });
    writeFileSync(
      new URL("browser-results.json", directory),
      `${JSON.stringify(Object.fromEntries(this.results), null, 2)}\n`,
    );
    writeReport(this.results, null);
  }
}
