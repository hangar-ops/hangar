// The Markdown renderer keeps a link's address whole (OT-F02 of #108): `node --test scripts/`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { md } from "../crates/server/ui/md.js";
import { v } from "../crates/server/ui/components.js";

const draw = (t) => v(md(t));

test("a link with * or a quote in its address is kept as written, escaped once", () => {
  assert.match(draw("[a](https://example.com/*x*/y)"), /<a href="https:\/\/example\.com\/\*x\*\/y"[^>]*>a<\/a>/);
  assert.match(draw("[a](https://example.com/?q=\"1\"&r='2')"), /href="https:\/\/example\.com\/\?q=&quot;1&quot;&amp;r=&#39;2&#39;"/);
  assert.doesNotMatch(draw("[a](https://example.com/__x__*y*)"), /<i>|<b>/);
});

test("a link's label still takes emphasis, and emphasis outside links still works", () => {
  assert.match(draw("see [**bold** label](https://example.com) and *it*"), /<a [^>]*><b>bold<\/b> label<\/a> and <i>it<\/i>/);
});

test("a stray placeholder character in the text is dropped, never read as a placeholder", () => {
  assert.doesNotThrow(() => draw("a \u0001 9 \u0001 b `c` \u0000 7 \u0000 [x](https://example.com)"));
  assert.match(draw("a \u0001 9 \u0001 b"), /a {1,2}9 {1,2}b/);
});

test("an unsafe address stays text", () => {
  assert.doesNotMatch(draw("[a](javascript:alert(1))"), /<a /);
  assert.doesNotMatch(draw("[a](//evil.example/x)"), /<a /);
  assert.doesNotMatch(draw("[a](https://x.example/&#x22; onclick=1)"), /<a [^>]*onclick/);
});
