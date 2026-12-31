// Every backticked `module::name` in the rule files and the architecture doc names something that exists in
// crates/ (PR-F04 of #108): `node --test scripts/`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";

const root = new URL("..", import.meta.url).pathname;

function walk(dir, out = []) {
  for (const e of readdirSync(dir)) {
    const p = join(dir, e);
    if (e === "target" || e === "node_modules") continue;
    if (statSync(p).isDirectory()) walk(p, out);
    else out.push(p);
  }
  return out;
}

const rust = walk(join(root, "crates")).filter((p) => p.endsWith(".rs"));
const source = rust.map((p) => readFileSync(p, "utf8")).join("\n");
const stems = new Set(rust.flatMap((p) => p.slice(join(root, "crates").length).split("/").map((s) => s.replace(/\.rs$/, ""))));

const defines = (name) =>
  new RegExp(`\\b(fn|struct|enum|const|static|type|trait|mod|macro_rules!|union)\\s+${name}\\b|\\b${name}\\s*=>|\\bpub\\s+${name}\\s*:|^\\s*${name}\\s*[,(:{]`, "m").test(source);

// Names that are not code in this repository: other crates, the standard library, other languages.
const SKIP_FIRST = new Set(["std", "core", "tokio", "serde", "serde_json", "rusqlite", "chrono", "rustix", "anyhow", "tracing", "clippy", "cargo", "TransactionBehavior", "SystemTime"]);

const files = ["AGENTS.md", "docs/architecture.md", ...readdirSync(join(root, ".agents/rules")).map((f) => `.agents/rules/${f}`)];

test("every backticked module::name in the rules and the architecture doc exists in crates/", () => {
  const missing = [];
  for (const f of files) {
    const text = readFileSync(join(root, f), "utf8");
    for (const m of text.matchAll(/`([A-Za-z_][A-Za-z0-9_]*(?:::[A-Za-z_][A-Za-z0-9_]*)+)(?:\(\))?`/g)) {
      const parts = m[1].split("::");
      if (SKIP_FIRST.has(parts[0]) || parts.includes("self") || parts.includes("Self")) continue;
      const bad = parts.filter((p) => !/^hangar_/.test(p)).filter((p) => !stems.has(p) && !defines(p));
      if (bad.length) missing.push(`${f}: \`${m[1]}\` (no ${bad.join(", ")})`);
    }
  }
  assert.deepEqual(missing, []);
});
