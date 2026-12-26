import { el } from "./dom.ts";
import { runningNow, type Turn } from "./items.ts";
import type { Send } from "./markdown-view.ts";
import type { ChildBlockerReason, Summary } from "./proto.ts";
import { runningRing } from "./ring.ts";
import { dot } from "./subthread-row.ts";
import { type Mood, status } from "./words.ts";

const REASONS: Record<ChildBlockerReason, string> = {
  approval: "Needs approval",
  secret: "Needs a secret",
  sign_in: "Needs sign-in",
  unknown: "Needs you",
};

export function workStatus(count: number, turn: Turn | undefined, mood: Mood): string {
  if (turn?.state === "running" && turn.workingSince !== null) {
    const running = runningNow(turn);
    const last = turn.items.at(-1);
    if (running || mood.trouble || mood.isAway || (last?.is === "said" && last.live)) return status(turn, mood, running?.steps[0], running?.isHelper);
    count ||= 1;
  }
  if (!count) return "";
  return count === 1 ? "Working on 1 thing" : `Working on ${count} things`;
}

export class AnswerStatus {
  readonly el = el("div", { class: "answer-status", hidden: true });
  #blockers = el("div");
  #work: HTMLButtonElement;
  #text = el("span");
  #send: Send;
  #previous = "";

  constructor(send: Send) {
    this.#send = send;
    this.#work = el("button", { class: "entry line working", title: "Show work", onclick: () => send({ call: "openTranscript", atSeq: null }) }, runningRing(), this.#text);
  }

  update(summary: Summary, turn: Turn | undefined, mood: Mood) {
    if (summary.filter !== "answers_only") {
      if (this.el.firstChild) this.el.replaceChildren();
      this.el.hidden = true;
      return;
    }
    if (!this.el.firstChild) this.el.append(this.#blockers, this.#work);
    const { child_blockers: blockers = [], working_count: count = 0 } = summary;
    const text = workStatus(count, turn, mood);
    this.el.hidden = !text && !blockers.length;
    if (this.#text.textContent !== text) this.#text.textContent = text;
    this.#work.hidden = !text;
    const next = JSON.stringify(blockers);
    if (this.#previous === next) return;
    this.#previous = next;
    this.#blockers.replaceChildren(...blockers.map(({ thread_id, title, reason, detail }) => {
      const label = [REASONS[reason], detail].filter(Boolean).join(" · ");
      const open = () => this.#send({ call: "openPanel", name: "thread", detail: thread_id });
      return el("button", { class: "entry line child-blocker", onclick: open },
        el("span", { class: "mark" }, dot("needs-you", "Needs you")),
        el("span", {}, el("span", { class: "title" }, title), " · ", label));
    }));
  }
}
