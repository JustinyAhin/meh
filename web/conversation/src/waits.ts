import { el, icon } from "./dom.ts";
import { drawThread } from "./item-view.ts";
import { type Going, waitsForShown } from "./items.ts";
import type { Send } from "./markdown-view.ts";
import type { BackgroundTask, Id, Wait, WakeUp } from "./proto.ts";
import { goesOn, waiting } from "./words.ts";

function lineOf(...said: (string | HTMLElement)[]): HTMLElement {
  return el("div", { class: "entry line" }, el("span", { class: "mark" }, icon("later")), el("div", {}, ...said));
}

type DrawnWait = { line: HTMLElement; body: HTMLElement; cancel: HTMLButtonElement; shown: string };

export class Waits {
  readonly el = el("div", { class: "waits", hidden: true });
  #send: Send;
  #drawn = new Map<Id, DrawnWait>();
  #wakeUps = el("div");

  constructor(send: Send) {
    this.#send = send;
    this.el.append(this.#wakeUps);
  }

  update(waits: readonly Wait[], wakeUps: readonly WakeUp[], going: readonly Going[] = [], tasks: readonly BackgroundTask[] = []) {
    const ids = new Set(waits.map((wait) => wait.id));
    for (const [id, entry] of this.#drawn) {
      if (ids.has(id)) continue;
      entry.line.remove();
      this.#drawn.delete(id);
    }
    const now = Date.now();
    for (const wait of waits) {
      const isShown = waitsForShown(wait, going, tasks);
      const key = `${isShown} ${wait.text} ${wait.until_ms}`;
      const existing = this.#drawn.get(wait.id);
      if (existing) {
        if (existing.shown === key) continue;
        const said = waiting(wait, now, isShown).map((part) => (typeof part === "string" ? part : drawThread(part, this.#send)));
        while (existing.body.firstChild && existing.body.firstChild !== existing.cancel) existing.body.firstChild.remove();
        existing.cancel.before(...said, " ");
        existing.cancel.title = `Stop waiting for ${wait.text}`;
        existing.shown = key;
        continue;
      }
      const cancel = el("button", { class: "link", title: `Stop waiting for ${wait.text}`, onclick: () => {
        this.#send({ call: "cancelWait", wait: wait.id });
        cancel.disabled = true;
        setTimeout(() => (cancel.disabled = false), 10_000);
      } }, "Cancel");
      const said = waiting(wait, now, isShown).map((part) => (typeof part === "string" ? part : drawThread(part, this.#send)));
      const body = el("div", {}, ...said, " ", cancel);
      const line = el("div", { class: "entry line" }, el("span", { class: "mark" }, icon("later")), body);
      this.#drawn.set(wait.id, { line, body, cancel, shown: key });
      this.#wakeUps.before(line);
    }
    this.#wakeUps.replaceChildren(...wakeUps.map((one) => lineOf(goesOn(one, now))));
    this.el.hidden = !waits.length && !wakeUps.length;
  }
}
