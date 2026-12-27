import assert from "node:assert/strict";
import { test } from "node:test";
import { Turns } from "../src/turns.ts";
import type { EventKind } from "../src/proto.ts";
import { delivered, failed, finished, hadNothing, interrupted, log, queued, replied, said, started, step, you } from "./log-of.ts";

const target = { message_id: "first", message_seq: 1, excerpt: "Original question" };
const answering: EventKind = { kind: "answering", messages: [target] };
const pending = { ...finished, answer_pending: true };
const silent = said("silent", "Nothing for you.");
const work = step("run", "run", "npm test");
const answers = (...kinds: EventKind[]) => {
  const turns = new Turns("answers_only");
  log(...kinds).forEach((event) => turns.apply(event));
  return turns;
};
const keys = (turns: Turns) => turns.visible.map(({ items }) => items.map(({ key }) => key));
const quotes = (turns: Turns) => turns.visible.flatMap(({ answerQuotes }) => [...answerQuotes!.values()].flat());

test("a pending answer suppresses only the work, even across queue delivery", () => {
  const turns = answers(you("first"), started, work, queued("queued"), silent, pending,
    started, delivered("queued"), said("later"), hadNothing,
    you("internal", "report", { device: null }), started, work, silent, pending);
  assert.equal(turns.all.length, 3);
  assert.deepEqual(keys(turns), [["first"], ["queued"]]);
  assert.equal(turns.news, 2);
  const waiting = answers(started, queued("waiting"), pending);
  assert.equal(waiting.queue[0]?.from, "you");
  assert.deepEqual(waiting.visible, []);
});

test("hidden activity and live text do not become answers or news", () => {
  const turns = answers(started, { kind: "plan", items: [] }, work,
    { kind: "subthread_started", thread: "test", title: "Tests" },
    { kind: "thread_read", thread: "test", title: "Tests" },
    { kind: "subthread_finished", thread: "test", title: "Tests", end: "finished", summary: "OK" },
    { kind: "wait_over", id: "w", end: "cancelled", note: "Done" });
  turns.hear({ live: "text", message: "silent", append: "Nothing for you." }, 100);
  assert.equal(turns.news, 0);
  assert.deepEqual(turns.visible, []);
  assert.ok(turns.last!.items.length > 3);
});

test("questions, answers, secret requests and failures survive filtering", () => {
  const turns = answers(started,
    { kind: "asked", id: "q", question: "Deploy?", choices: [], pick: null },
    { kind: "answered", id: "q", answer: "Yes", device: "phone" },
    { kind: "secret_asked", id: "s", name: "TOKEN", minutes: 5, why: "Deploy" },
    { kind: "secret_declined", id: "s", name: "TOKEN", device: "phone" }, failed,
    { kind: "sign_in_needed", text: "Sign in", told: false });
  assert.deepEqual(turns.visible.flatMap(({ items }) => items.map(({ is }) => is)), ["message", "secret", "failed", "pause"]);
  const question = answers(started, { kind: "asked", id: "q", question: "Which?", choices: [], pick: null }, pending);
  assert.deepEqual(keys(question), [["q"]]);
});

test("only a structured failure note replaces the final text", () => {
  const fallback = answers(started, answering, silent, { kind: "note", text: "No response", is_failure: true },
    { kind: "note", text: "Another notice" }, finished);
  assert.deepEqual(keys(fallback), [["4"]]);
  assert.deepEqual(quotes(fallback), [{ seq: 1, text: target.excerpt }]);
  const notice = { kind: "note", text: "The coordinator ended without answering." } as const;
  assert.deepEqual(keys(answers(started, notice, finished)), []);
  assert.deepEqual(keys(answers(started, said("a"), { ...notice, is_failure: false }, finished)), [["a"]]);
});

test("a finished answer keeps shown files, pictures, screens and pull requests without the work", () => {
  const pr = { number: 1, url: "https://x.test/1", state: "open", checks: "failing", changes_requested: false, status: "checks_fail" } as const;
  const events: EventKind[] = [started, answering, work, { kind: "plan", items: [] },
    step("internal", "run", "build", {
      files: [{ path: "internal.rs", added: 3, removed: 1 }],
      result: [{ type: "resource_link", uri: "file:///debug.log", name: "debug.log", bytes: 5 }],
    }),
    { kind: "thread_told", thread: "test", title: "Tests", message: "Run" },
    { kind: "thread_stopped", thread: "test", title: "Tests" },
    { kind: "shown", by: "file_show", content: [
      { type: "resource", uri: "file:///report.csv", mime: "text/csv", data: { base64: "" } },
      { type: "image", mime: "image/png", data: { base64: "" } },
    ] },
    { kind: "screen_used", by: "browser", id: "one", title: "Report", content: [] },
    { kind: "pr_changed", pr, note: "Opened #1" }, said("answer")];
  const turns = answers(...events, finished);
  turns.showMade([{ names: [pr.url], title: "Report", icon: "git-merge", tone: "merged", says: "", more: null, facts: [], link: pr.url }]);
  assert.deepEqual(turns.visible[0]?.items.map(({ is }) => is), ["card", "gallery", "screen", "pr", "said"]);
  assert.equal(turns.visible[0]?.card?.link, pr.url);
  assert.equal(turns.all[0]?.files.size, 1);
  assert.equal(turns.visible[0]?.files.size, 0);
  assert.deepEqual(quotes(answers(you("first"), ...events, finished)), []);
  assert.deepEqual(quotes(answers(you("first"), you("later"), ...events, finished)), [{ seq: 1, text: "Do it" }]);
  for (const end of [failed, interrupted]) {
    assert.deepEqual(answers(...events, end).visible[0]?.items.map(({ is }) => is), [end === failed ? "failed" : "stopped"]);
  }
  assert.deepEqual(answers(...events).visible, []);
  assert.deepEqual(answers(...events, pending).visible, []);
  assert.deepEqual(answers(...events, hadNothing).visible, []);
});

test("late responses to dropped and withdrawn requests need no additional history", () => {
  const question: EventKind = { kind: "asked", id: "q", question: "Which?", choices: [], pick: null };
  const secret: EventKind = { kind: "secret_asked", id: "s", name: "TOKEN", minutes: 5, why: "Deploy" };
  const answer: EventKind = { kind: "answered", id: "q", answer: "Yes", device: "desktop" };
  const decline: EventKind = { kind: "secret_declined", id: "s", name: "TOKEN", device: "phone" };
  assert.equal(answers(started, question, secret, you("new"), answer, decline).needsHistory, false);
  assert.equal(answers(started, { kind: "question_withdrawn", id: "q", question: "Which?" },
    { kind: "secret_withdrawn", id: "s", name: "TOKEN" }, answer, decline).needsHistory, false);
  assert.equal(answers(started, decline).needsHistory, true);
});

test("a notification cannot replace an answer and interrupted steps are not answers", () => {
  const notice = answers(started, said("a"), { kind: "note", text: "Tests finished" }, finished);
  assert.deepEqual(keys(notice), [["a"]]);
  const stopped = answers(started, said("progress"), work, interrupted);
  assert.deepEqual(keys(stopped), [["4"]]);
  const paused = answers(started, { kind: "paused", window: "hour", until_ms: 100, auto_resume: true, tries_again: false });
  assert.deepEqual(keys(paused), [["2"]]);
});

test("replies keep their own targets as more children finish mid-turn", () => {
  const next = { ...target, message_id: "second", message_seq: 2, excerpt: "Next" };
  const turns = answers(started, replied("initial"), answering, replied("a"), { kind: "answering", messages: [next] }, replied("b"), finished);
  assert.deepEqual(quotes(turns), [{ seq: 1, text: target.excerpt }, { seq: 2, text: next.excerpt }]);
});

test("missing questions and deliveries need earlier history even beside visible answers", () => {
  const answer: EventKind = { kind: "answered", id: "q", answer: "Yes", device: "desktop" };
  assert.equal(answers(started, answer, replied("a")).needsHistory, true);
  assert.equal(answers(started, delivered("first"), replied("a")).needsHistory, true);
  assert.equal(answers(queued("first"), started, delivered("first"), replied("a")).needsHistory, false);
});

test("only a single adjacent target is implicit, even across hidden turns", () => {
  for (const response of [said("a"), replied("a"), failed]) {
    const end = response === failed ? [] : [finished];
    const before = [you("first", "Live question"), started, pending, started, work, hadNothing];
    assert.deepEqual(quotes(answers(...before, started, answering, response, ...end)), []);
    const late = answers(...before, you("second"), started, answering, response, ...end);
    assert.deepEqual(quotes(late), [{ seq: 1, text: "Live question" }]);
    assert.deepEqual(quotes(answers(started, answering, response, ...end)), [{ seq: 1, text: target.excerpt }]);
  }
  const several = answers(you("first"), started, { kind: "answering", messages: [target, { message_id: "unknown", message_seq: 2, excerpt: "Another" }] }, said("a"), finished);
  assert.deepEqual(quotes(several), [{ seq: 1, text: "Do it" }, { seq: 2, text: "Another" }]);
});

test("quotes reflect edits and never repeat a removed message", () => {
  const turns = answers(queued("first"), { kind: "message_edited", id: "first", content: [{ type: "text", text: "Edited" }] },
    delivered("first"), you("next"), started, answering, replied("a"), finished);
  assert.deepEqual(quotes(turns), [{ seq: 1, text: "Edited" }]);
  turns.apply({ kind: "message_removed", seq: 9, at_ms: 100, id: "first" });
  assert.deepEqual(quotes(turns), [{ seq: 1, text: "Message removed" }]);
});
