import { appendFileSync, mkdirSync, writeFileSync } from "node:fs";
import { registry } from "./registry.mjs";

export default class AcceptanceReport {
  results = new Map();

  onTestEnd(test, result) {
    this.results.set(test.title.split(" ", 1)[0], result.status);
  }

  onEnd() {
    const rows = registry.map(({ id, tag, waitsFor }) => {
      const result =
        waitsFor.length > 0
          ? `pending: ${waitsFor.join(", ")}`
          : (this.results.get(id) ?? (tag === "stub" ? "not run" : "outside stub suite"));
      return `| ${id} | ${tag} | ${result} |`;
    });
    const smoke = [...this.results]
      .filter(([id]) => id.startsWith("smoke/"))
      .map(([id, result]) => `| ${id} | smoke | ${result} |`);
    const report = [
      "## M1 acceptance — stub suite",
      "",
      "| Acceptance ID | Tag | Result |",
      "| --- | --- | --- |",
      ...rows,
      ...smoke,
      "",
    ].join("\n");
    const directory = new URL("../target/e2e/", import.meta.url);
    mkdirSync(directory, { recursive: true });
    writeFileSync(new URL("acceptance.md", directory), report);
    if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, report);
  }
}
