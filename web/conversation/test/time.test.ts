import assert from "node:assert/strict";
import { test } from "node:test";
import { clock, clockOn, duration } from "../src/time.ts";

test("times", () => {
  const at = (day: number, hour: number) => new Date(2026, 2, day, hour, 30).getTime();
  const c14 = clock(at(4, 14));
  const c00 = clock(at(5, 0));
  assert.equal(c14, new Intl.DateTimeFormat(undefined, { timeStyle: "short" }).format(at(4, 14)));
  assert.equal(clockOn(at(4, 14), at(4, 9)), c14);
  assert.equal(clockOn(at(5, 0), at(4, 23)), `${c00} tomorrow`);
  assert.equal(clockOn(at(3, 14), at(4, 9)), `${c14} yesterday`);
  assert.equal(clockOn(at(8, 14), at(4, 9)), `${c14} on Sunday`);
  assert.equal(clockOn(at(24, 14), at(4, 9)), `${c14} on 24 March`);
  assert.equal(duration(20_000), "less than a minute");
});
