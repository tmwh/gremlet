import { mkdirSync, writeFileSync } from "node:fs";
import { recordResult, writeReport } from "./report.mjs";

export default class AcceptanceReport {
  results = new Map();
  titles = new Map();
  problems = [];

  onTestEnd(test, result) {
    try {
      recordResult(this.results, this.titles, test.title, result.status);
    } catch (error) {
      this.problems.push(error.message);
    }
  }

  onEnd() {
    const directory = new URL("../target/e2e/", import.meta.url);
    mkdirSync(directory, { recursive: true });
    writeFileSync(
      new URL("browser-results.json", directory),
      `${JSON.stringify(Object.fromEntries(this.results), null, 2)}\n`,
    );
    writeReport(this.results, null);
    if (this.problems.length > 0) throw new Error(this.problems.join("\n"));
  }
}
