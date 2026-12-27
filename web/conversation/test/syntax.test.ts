import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { highlightLine, languageOf } from "../src/syntax.ts";

describe("syntax", () => {
  test("recognizes language aliases and strips rust doc-test attributes", () => {
    assert.equal(languageOf("rust"), "rust");
    assert.equal(languageOf("rust,ignore"), "rust");
    assert.equal(languageOf("tsx"), "js");
    assert.equal(languageOf("bash"), "sh");
    assert.equal(languageOf("unknown"), null);
  });

  test("highlights rust keywords, types, numbers, strings, comments, and preserves lifetimes", () => {
    const state = { inBlockComment: false, inTemplate: false, fence: null };
    const line = "pub fn price<'a>(view: &View) -> u64 { /* note */ 42 } // end";
    const tokens = highlightLine("rust", line, state).map((t) => [t.kind, line.slice(t.start, t.end)]);
    assert.deepEqual(tokens, [
      ["kw", "pub"],
      ["kw", "fn"],
      ["typ", "View"],
      ["cmt", "/* note */"],
      ["num", "42"],
      ["cmt", "// end"],
    ]);
  });

  test("highlights json keys as numbers and values as strings, numbers, and keywords", () => {
    const state = { inBlockComment: false, inTemplate: false, fence: null };
    const line = '  "cache_read": 0.30, "ok": true, "name": "opus"';
    const tokens = highlightLine("json", line, state).map((t) => [t.kind, line.slice(t.start, t.end)]);
    assert.deepEqual(tokens, [
      ["num", '"cache_read"'],
      ["num", "0.30"],
      ["num", '"ok"'],
      ["kw", "true"],
      ["num", '"name"'],
      ["str", '"opus"'],
    ]);
  });

  test("tracks multi-line block comments across lines", () => {
    const state = { inBlockComment: false, inTemplate: false, fence: null };
    assert.deepEqual(highlightLine("js", "/* start", state), [{ start: 0, end: 8, kind: "cmt" }]);
    assert.equal(state.inBlockComment, true);
    assert.deepEqual(highlightLine("js", "still comment */ const x = 1;", state).map((t) => t.kind), ["cmt", "kw", "num"]);
    assert.equal(state.inBlockComment, false);
  });

  test("ignores /* inside multiline js template literals", () => {
    const state = { inBlockComment: false, inTemplate: false, fence: null };
    assert.deepEqual(highlightLine("js", "const s = `line 1", state).map((t) => t.kind), ["kw", "str"]);
    assert.equal(state.inTemplate, true);
    assert.deepEqual(highlightLine("js", "/*", state).map((t) => t.kind), ["str"]);
    assert.equal(state.inBlockComment, false);
    assert.deepEqual(highlightLine("js", "end`; const n = 7;", state).map((t) => t.kind), ["str", "kw", "num"]);
    assert.equal(state.inTemplate, false);
  });
});
