import type { Id, Sending } from "./proto.ts";
import { el, setIcon } from "./dom.ts";
import type { ViewContext } from "./item-view.ts";
import type { ItemOf } from "./items.ts";
import { MessageView } from "./message-view.ts";
import { arrive } from "./motion.ts";
import { type Queued, withoutIntroduction } from "./turns.ts";

const SLOW_MS = 1000;

export class SendingView {
  readonly el = el("section", { class: "turn sending", label: "Sending", hidden: true });
  #context: ViewContext;
  #views = new Map<Id, { seq: number; view: MessageView }>();
  #said = el("div");
  #line: HTMLElement;
  #slow: ReturnType<typeof setTimeout> | undefined;

  constructor(context: ViewContext) {
    this.#context = context;
    const mark = el("span", { class: "mark" });
    setIcon(mark, "running");
    this.#line = el("div", { class: "entry line", hidden: true }, mark, this.#said);
    this.el.append(this.#line);
  }

  update(messages: readonly Sending[], sentNow: readonly SentNow[], isStarting: boolean) {
    const all = [...sentNow, ...messages.map(itsWords)];
    const ids = new Set(all.map(({ id }) => id));
    for (const [id, { view }] of this.#views) {
      if (ids.has(id)) continue;
      view.el.remove();
      this.#views.delete(id);
    }
    this.el.hidden = !all.length;
    for (const [index, message] of all.entries()) {
      const cached = this.#views.get(message.id);
      if (cached && (!this.#context.readOnly || cached.seq === message.seq)) {
        if (this.#context.readOnly && this.el.children[index] !== cached.view.el) this.el.insertBefore(cached.view.el, this.el.children[index]!);
        continue;
      }
      cached?.view.el.remove();
      const view = new MessageView(itemOf(message), this.#context);
      this.#views.set(message.id, { seq: message.seq, view });
      arrive(view.el);
      this.el.insertBefore(view.el, this.#context.readOnly ? this.el.children[index]! : this.#line);
      view.placed();
    }
    if (this.#context.readOnly) {
      clearTimeout(this.#slow);
      this.#line.hidden = true;
      return;
    }
    this.#said.textContent = isStarting ? "Setting up its worktree." : "Sending.";
    this.#tellWhenSlow(all, isStarting);
  }

  #tellWhenSlow(messages: readonly SentNow[], isStarting: boolean) {
    clearTimeout(this.#slow);
    this.#line.hidden = true;
    if (!messages.length) return;
    if (isStarting) {
      this.#line.hidden = false;
      return;
    }
    const left = SLOW_MS - (Date.now() - Math.min(...messages.map((message) => message.at_ms)));
    if (left <= 0) this.#line.hidden = false;
    else this.#slow = setTimeout(() => (this.#line.hidden = false), left);
  }
}

const whose = ({ from, content }: Sending) => ({
  from: from ? "thread" : "you",
  ...(from && { sender: from }),
  content: withoutIntroduction(content, from ?? undefined),
}) as const;

export type SentNow = Pick<Queued, "id" | "from" | "sender" | "content" | "seq"> & { at_ms: number };

const itsWords = (message: Sending): SentNow => ({ id: message.id, at_ms: message.at_ms, seq: 0, ...whose(message) });

const itemOf = ({ id, from, sender, content, seq, at_ms }: SentNow): ItemOf<"message"> => ({
  key: `sending ${id}`,
  from,
  ...(sender && { sender }),
  at: at_ms,
  rev: 0,
  is: "message",
  workedMs: 0,
  content: content.map((block, index) => ({ block, ref: { seq, index } })),
});

export const goesInTray = ({ queued, waits_for: who, not_sent, held }: Sending) => queued || who !== null || not_sent !== null || held;

export const inTray = (message: Sending): Queued => {
  const { id, content: _, from: __, held, ...unsent } = message;
  return { id, ...whose(message), seq: 0, held, unsent };
};
