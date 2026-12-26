import { el } from "./dom.ts";
import { type Send, copyButton } from "./markdown-view.ts";
import { clock, fully } from "./time.ts";

export class Stamp {
  readonly el: HTMLElement;
  #time = el("time");
  #copy: HTMLButtonElement;
  #said = "";
  #work: HTMLButtonElement;
  #seq: number | null = null;

  constructor(send: Send) {
    this.#copy = copyButton(() => send({ call: "copy", text: this.#said }), "Copy message");
    this.#work = el("button", { class: "link show-work", onclick: () => send({ call: "openTranscript", atSeq: this.#seq }) }, "Show work");
    this.el = el("div", { class: "stamp" }, this.#time, this.#copy);
  }

  show(at: number, said: string, seq: number | null = null) {
    this.#seq = seq;
    if (seq !== null) this.el.append(this.#work);
    else this.#work.remove();
    this.#said = said;
    this.#copy.hidden = !said;
    this.#time.textContent = clock(at);
    this.#time.title = fully(at);
  }
}
