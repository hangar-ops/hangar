// Outside strings (an event's id, the draft check's reason, a deadline a run reported) go into log lines with `{:?}`,
// so a line break in them cannot forge another line (OT-F01 of #108): `node --test scripts/`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const root = new URL("..", import.meta.url).pathname;
const read = (f) => readFileSync(`${root}${f}`, "utf8");

// [file, a tracing line's start, what it names that is outside text]
const cases = [
  ["crates/engine/src/triggers.rs", "a run of {id} for event", "{event_id:?}"],
  ["crates/engine/src/triggers.rs", "a run of {id} for event", "e.to_string()"],
  ["crates/engine/src/draft_check.rs", "the draft check of run {} could not be done", "{why:?}"],
  ["crates/engine/src/runner.rs", "reported a deadline that is not RFC 3339", "({:?})"],
];

test("log lines that name outside text print it escaped", () => {
  for (const [file, start, want] of cases) {
    const line = read(file)
      .split("\n")
      .find((l) => l.includes("tracing::") && l.includes(start));
    assert.ok(line, `${file}: no tracing line with "${start}"`);
    assert.ok(line.includes(want), `${file}: ${line.trim()} should contain ${want}`);
  }
});
