import assert from "node:assert/strict";
import { test } from "node:test";
import { delivered, failed, finished, log, queued, said, started, step, you } from "../log-of.ts";
import { NOW, calls, frame, hostForTests, teller } from "./host.ts";
import { atRest } from "./rest.ts";

const host = hostForTests();

test("only answers have Show work and only the late answer quotes its question", async () => {
  const { tab, scene } = await host.open("coordinator");
  const late = scene.events.find((event) => event.kind === "replied")!;
  assert.deepEqual(await tab.run(`
    const all = (selector) => document.querySelectorAll(selector).length;
    return [all(".log .turn"), all(".log .turn:empty"), all(".fold, .steps, .going li"), all(".show-work"), all(".reply-quote"),
      document.querySelector(".reply-quote").textContent, document.querySelector(".working").innerText,
      document.querySelector(".child-blocker").innerText, document.body.innerText.includes("Nothing for you.")];
  `), [4, 0, 0, 2, 1, "Can you fix the race when two tabs refresh at once?", "Working on 2 things", "Deploy to staging · Needs approval · Run the database migration", false]);
  await tab.run(`
    document.querySelector(".reply-quote").click();
    document.querySelectorAll(".show-work")[1].click();
    document.querySelector(".working").click();
    document.querySelector(".child-blocker").click();
  `);
  assert.equal(await tab.run('return document.querySelector(".jump-target").dataset.key'), "race");
  const requests = await calls(tab);
  assert.deepEqual(requests.flatMap((request) => request.call === "openTranscript" ? [request.atSeq] : []), [late.seq, null]);
  assert.ok(requests.some((call) => call.call === "openPanel" && call.name === "thread" && call.detail === "deploy"));
  const append = teller(tab, scene);
  await append(started);
  await append(step("check", "run", "cargo test", { status: "running" }));
  assert.equal(await tab.run('return document.querySelectorAll(".reply-quote").length'), 1);
  assert.match(await tab.run<string>('return document.querySelector(".working").innerText'), /Running/);
  await append({ ...finished, answer_pending: true }, { working_count: 0, child_blockers: [] });
  assert.equal(await tab.run('return document.querySelector(".answer-status").hidden'), true);
  assert.deepEqual(tab.errors, []);
});

test("on a phone Show work is in the answer menu", async () => {
  const { tab, scene } = await host.open("coordinator", { platform: "mobile", width: 375 });
  const answer = scene.events.find((event) => event.kind === "replied")!;
  assert.deepEqual(await tab.run(`
    const message = document.querySelector('[data-key="fixed"] .words');
    message.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true }));
    const choices = [...document.querySelectorAll(".menu button")];
    choices.at(-1).click();
    return [document.querySelectorAll(".show-work").length, ...choices.map((button) => button.innerText)];
  `), [0, "Copy message", "Show work"]);
  assert.ok((await calls(tab)).some((call) => call.call === "openTranscript" && call.atSeq === answer.seq));
  assert.deepEqual(tab.errors, []);
});

test("a quote requests contiguous history and updates its excerpt on arrival", async () => {
  const older = log(you("first", "Edited text"), started, finished);
  const { tab } = await host.open("coordinator", { edit(scene) {
    const events = log(you("next"), started, { kind: "answering", messages: [{ message_id: "first", message_seq: 1, excerpt: "Original" }] }, said("a"), finished);
    scene.events = events.map((event) => ({ ...event, seq: event.seq + older.length }));
    scene.summary.seq = scene.events.at(-1)!.seq;
  } });
  assert.equal(await tab.run('const quote = document.querySelector(".reply-quote"); quote.click(); return quote.innerText'), "Original");
  assert.ok((await calls(tab)).some((call) => call.call === "needOlder" && call.before === 4 && !call.automatic));
  assert.deepEqual(await tab.run(`meh.hear({ tell: "older", events: ${JSON.stringify(older)} }); ${frame}
    return [document.querySelector(".jump-target").dataset.key, document.querySelector(".reply-quote").innerText]`), ["first", "Edited text"]);
  assert.deepEqual(tab.errors, []);
});

test("a jump resumes stopped history even when clicked during automatic loading", async () => {
  const events = log(queued("first"), started, delivered("first"), you("next"), started,
    { kind: "answering", messages: [{ message_id: "first", message_seq: 1, excerpt: "Original" }] }, said("a"), finished);
  const stop = `meh.hear({ tell: "older", events: [] }); ${frame}`;
  const click = 'document.querySelector(".reply-quote").click();';
  const find = 'meh.hear({ tell: "find", seq: 1, words: [] });';
  for (const jump of [stop + click, click + stop, stop + find]) {
    const { tab } = await host.open("coordinator", { edit(scene) {
      scene.events = events.slice(1);
      scene.summary.seq = events.length;
    } });
    await tab.run(jump);
    assert.deepEqual((await calls(tab)).flatMap((call) => call.call === "needOlder" ? [[call.before, call.automatic]] : []), [[2, true], [2, false]]);
    assert.equal(await tab.run(`meh.hear({ tell: "older", events: ${JSON.stringify(events.slice(0, 1))} }); ${frame}
      return document.querySelector(".jump-target").dataset.key`), "first");
    assert.deepEqual(tab.errors, []);
  }
});

test("a jump without search words releases the highlight even with reduced motion", async () => {
  const { tab } = await host.open("running", { edit(scene) {
    scene.events = log(you("first"), started, said("answer"), finished);
    scene.summary.seq = scene.events.length;
  } });
  await tab.wantsLessMotion();
  await tab.until("return matchMedia('(prefers-reduced-motion: reduce)').matches");
  assert.equal(await tab.run(`meh.hear({ tell: "find", seq: 1, words: [] });
    return document.querySelector(".jump-target").dataset.key`), "first");
  assert.equal(await tab.run(`${atRest} return document.querySelector(".jump-target") === null`), true);
  assert.deepEqual(tab.errors, []);
});

test("a pull request card is drawn with the answer", async () => {
  const { tab } = await host.open("coordinator", { edit(scene) {
    const url = "https://x.test/1";
    scene.events = log(started, { kind: "pr_changed", note: "", pr: { number: 1, url, state: "open", checks: "failing", changes_requested: false, status: "checks_fail" } }, said("answer"), finished);
    scene.summary.seq = scene.events.length;
    scene.made = [{ names: [url], title: "Report", icon: "git-merge", tone: "merged", says: "", more: null, facts: [], link: url }];
  } });
  assert.equal(await tab.run('return document.querySelector(".log .made .thing .title").innerText'), "Report");
  assert.deepEqual(tab.errors, []);
});

test("a quote brings a distant message into view across virtualized turns", async () => {
  const { tab } = await host.open("coordinator", { width: 500, height: 400, edit(scene) {
    const history = Array.from({ length: 90 }, (_, i) => [you(`q${i}`), started, said(`a${i}`), finished]).flat();
    scene.events = log(...history, started, { kind: "answering", messages: [{ message_id: "q10", message_seq: 41, excerpt: "Earlier" }] }, said("last"), finished);
    scene.summary.seq = scene.events.length;
  } });
  const top = await tab.run<number>(`${atRest}
    document.querySelector(".reply-quote").click();
    ${atRest}
    return document.querySelector('[data-key="q10"]')?.getBoundingClientRect().top ?? -1`);
  assert.ok(Math.abs(top - 100) < 2, String(top));
  assert.equal(await tab.run('return document.querySelector(".jump-target")'), null);
  assert.deepEqual(tab.errors, []);
});

test("an empty projection loads earlier turns until visible and redirects hidden finds", async () => {
  const events = log(you("first"), started, finished, started, step("hidden", "read", "config"), { ...finished, answer_pending: true });
  const { tab } = await host.open("coordinator", { edit(scene) {
    scene.events = events.slice(3);
    scene.summary.seq = events.length;
  } });
  assert.equal(await tab.run('return document.querySelector(".log").children.length'), 0);
  assert.match(await tab.run<string>("return document.body.innerText"), /Loading/);
  await tab.run(`meh.hear({ tell: "older", events: ${JSON.stringify(events.slice(0, 3))} });
    meh.hear({ tell: "find", seq: 5, words: [] }); ${frame}`);
  assert.equal(await tab.run('return document.querySelector(".log").children.length'), 1);
  const requests = await calls(tab);
  assert.ok(requests.some((call) => call.call === "needOlder" && call.before === 4 && call.automatic));
  assert.ok(requests.some((call) => call.call === "openTranscript" && call.atSeq === 5));
  assert.deepEqual(tab.errors, []);
});

test("a visible answer still loads the missing message that was delivered to its turn", async () => {
  const events = log(queued("before", "Before this page"), started, delivered("before"), said("answer"), finished);
  const { tab } = await host.open("coordinator", { edit(scene) {
    scene.events = events.slice(1);
    scene.summary.seq = events.length;
  } });
  assert.ok((await calls(tab)).some((call) => call.call === "needOlder" && call.before === 2 && call.automatic));
  await tab.run(`meh.hear({ tell: "older", events: ${JSON.stringify(events.slice(0, 1))} }); ${frame}`);
  assert.equal(await tab.run('return document.querySelector(".log .you").innerText'), "Before this page");
  assert.deepEqual(tab.errors, []);
});

test("a failed history request in a transcript can resume the pending jump", async () => {
  const events = log(you("earlier"), started, said("answer"), finished, you("latest"), started, finished);
  const { tab } = await host.open("transcript", { edit(scene) {
    scene.events = events.slice(4);
    scene.summary.seq = events.length;
  } });
  await tab.run(`meh.hear({ tell: "find", seq: 3, words: [] });
    meh.hear({ tell: "older", events: [] }); ${frame}`);
  assert.equal(await tab.run('return document.querySelector(".load-earlier").checkVisibility()'), true);
  await tab.run(`document.querySelector(".load-earlier").click();
    meh.hear({ tell: "older", events: ${JSON.stringify(events.slice(0, 4))} }); ${frame}`);
  assert.ok((await calls(tab)).some((call) => call.call === "needOlder" && call.before === 5 && !call.automatic));
  assert.equal(await tab.run('return document.querySelector(".jump-target").dataset.key'), "answer");
  assert.deepEqual(tab.errors, []);
});

test("transcript jumps to the answer and keeps the work and queued messages readable", async () => {
  const { tab, scene } = await host.open("transcript");
  const answer = scene.events.find((event) => event.kind === "replied")!;
  assert.equal(await tab.run(`meh.hear({ tell: "find", seq: ${answer.seq}, words: [] });
    document.querySelectorAll(".fold .act:enabled").forEach((button) => button.click());
    return document.querySelector(".jump-target").dataset.key`), "fixed");
  const append = teller(tab, scene);
  await append(started);
  await append(queued("queue", "Queued message"));
  await append({ kind: "asked", id: "ask", question: "Which build?", choices: ["First", "Last"], pick: null });
  const text = await tab.run<string>("return document.body.innerText");
  for (const expected of ["Which build?", "First", "Queued message", "Nothing for you.", "config.rs"]) assert.ok(text.includes(expected), text);
  await append({ kind: "message_edited", id: "queue", content: [{ type: "text", text: "Updated message" }] });
  assert.equal(await tab.run('return document.querySelector(".sending .words").innerText'), "Updated message");
  await append(failed);
  await append(started);
  await append({ kind: "secret_asked", id: "secret", name: "TOKEN", why: "Upload files", minutes: 10 });
  assert.match(await tab.run<string>("return document.body.innerText"), /TOKEN/);
  assert.equal(await tab.run('return document.querySelectorAll(".log input, .log textarea, .show-work, .reply-quote, .tray:not([hidden]), .log .resume, .log .button").length'), 0);
  assert.deepEqual(tab.errors, []);
});

test("switching the same thread to read-only removes question and suggestion actions", async () => {
  const { tab, scene } = await host.open("suggested");
  const append = teller(tab, scene);
  await append(started);
  await append({ kind: "asked", id: "q", question: "Go ahead?", choices: ["Yes"], pick: null });
  const events = [...scene.events, ...log(started, { kind: "asked", id: "q", question: "Go ahead?", choices: ["Yes"], pick: null }).map((event) => ({ ...event, seq: event.seq + scene.events.length }))];
  assert.ok(await tab.run('return !!document.querySelector(".suggestions .acts")'));
  await tab.run(`meh.hear(${JSON.stringify({ tell: "load", thread: scene.thread, summary: { ...scene.summary, seq: events.length, read_only: true }, events, place: null, sending: [], picturesHere: [] })}); ${frame}`);
  assert.equal(await tab.run('return document.querySelectorAll(".suggestions button, .question, .log textarea").length'), 0);
  assert.match(await tab.run<string>("return document.body.innerText"), /Go ahead/);
  assert.deepEqual(tab.errors, []);
});

test("only work in progress gets a running ring, and the history limit leaves a way to load more", async () => {
  const { tab, scene } = await host.open("coordinator", { edit(scene) {
    scene.events = [{ kind: "turn_started", seq: 30, at_ms: NOW }];
    Object.assign(scene.summary, { seq: 30, working_count: 0, child_blockers: [] });
  } });
  assert.equal(await tab.run('return document.querySelector(".working:has(.is-running)").innerText'), "Working on 1 thing");
  await tab.run(`meh.hear({ tell: "older", events: [] }); ${frame}`);
  assert.equal(await tab.run('return document.querySelector(".load-earlier").hidden'), false);
  await tab.run(`document.querySelector(".load-earlier").click();
    meh.hear({ tell: "older", events: [{ seq: 29, at_ms: 0, kind: "user_message", device: "me", id: "mine", content: [{ type: "text", text: "What changed?" }] }] });
    meh.hear({ tell: "append", event: { ...${JSON.stringify(finished)}, seq: 31, at_ms: 1 }, summary: ${JSON.stringify({ ...scene.summary, seq: 31 })} });
    ${frame}`);
  assert.equal(await tab.run('return document.querySelector(".working").hidden'), true);
  assert.deepEqual((await calls(tab)).flatMap((call) => call.call === "needOlder" ? [call.automatic] : []), [true, false]);
  assert.deepEqual(tab.errors, []);
});

test("a transcript has no resume, cancel, stop, or sign-in actions", async () => {
  const { tab, scene } = await host.open("transcript", { edit(scene) {
    const extra = log(started, { kind: "turn_finished", outcome: "interrupted", usage: finished.usage }, { kind: "sign_in_needed", told: false, text: "Sign-in expired" });
    const offset = scene.events.length;
    scene.events.push(...extra.map((event) => ({ ...event, seq: event.seq + offset })));
    scene.summary.seq = scene.events.length;
    scene.summary.background = [{ id: "job", subject: "Build" }];
    scene.summary.waits = [{ id: "wait", text: "Build", for: { what: "time" }, until_ms: NOW + 60_000 }];
  } });
  assert.equal(scene.summary.read_only, true);
  const buttons = await tab.run<string[]>(`document.querySelector(".task .title").click(); ${frame}
    return [...document.querySelectorAll("main button")].map((button) => button.textContent)`);
  for (const action of ["Resume", "Sign in", "Stop", "Cancel"]) assert.ok(!buttons.includes(action));
  assert.deepEqual(tab.errors, []);
});
