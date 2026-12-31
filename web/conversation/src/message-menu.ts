import { el, icon } from "./dom.ts";
import type { Send } from "./markdown-view.ts";
import { type MessageView, messageAt } from "./message-view.ts";
import { open } from "./motion.ts";
import type { Host } from "./proto.ts";

type Excerpt = { message: MessageView; text: string };

function excerpt(): Excerpt | null {
  const selection = getSelection();
  if (!selection?.rangeCount || selection.isCollapsed) return null;
  const range = selection.getRangeAt(0);
  const node = range.commonAncestorContainer;
  const at = node instanceof Element ? node : node.parentElement;
  const message = messageAt(at);
  if (!message?.said || !at?.closest(".words")) return null;
  const text = selection.toString();
  return text.trim() ? { message, text } : null;
}

const HAS_ITS_OWN_MENU = "a, img, input, textarea";
const COPIED_MS = 700;
const FROM_THE_EDGE = 8;

export class MessageMenu {
  readonly el = el("div", { class: "menu", hidden: true });
  #send: Send;
  #changed: () => void;
  #host: () => Host;
  #hadSelection = false;
  #selected: Excerpt | null = null;
  #swipe: { message: MessageView; x: number; y: number; hold?: number } | null = null;
  #closing: ReturnType<typeof setTimeout> | undefined;

  constructor(send: Send, changed: () => void, host: () => Host) {
    this.#send = send;
    this.#host = host;
    this.#changed = changed;
    this.el.setAttribute("role", "menu");
    document.addEventListener("pointerdown", ({ target }) => {
      if (this.el.contains(target as Node)) return;
      this.#hadSelection = !getSelection()?.isCollapsed;
      this.#selected = this.#hadSelection && this.#host().canQuote ? excerpt() : null;
      this.close();
    }, { capture: true, passive: true });
    document.addEventListener("selectionchange", () => {
      if (this.#host().platform === "mobile" && this.#host().canQuote && !getSelection()?.isCollapsed) this.#selected = excerpt();
    });
    document.addEventListener("pointerup", (event) => {
      if (!this.#host().canQuote || this.#host().platform === "mobile" || event.button !== 0 || this.el.contains(event.target as Node)) return;
      const selected = excerpt();
      if (selected) this.#show(selected.message, event.clientX, event.clientY, selected.text);
    });
    document.addEventListener("touchstart", (event) => {
      this.#swipe = null;
      const at = event.target as Element;
      if (!this.#host().canQuote || this.#host().platform !== "mobile" || event.touches.length !== 1 || !getSelection()?.isCollapsed ||
        (at.closest(HAS_ITS_OWN_MENU + ", button, pre, .wide") && !at.closest(".tile, .file"))) return;
      const touch = event.touches[0]!;
      const message = messageAt(at);
      if (!message?.quote || touch.clientX <= 24) return;
      const hold = at.closest(".tile, .file") ? event.timeStamp : undefined;
      this.#swipe = { message, x: touch.clientX, y: touch.clientY, hold };
    }, { passive: true });
    document.addEventListener("touchmove", (event) => {
      if (this.#swipe && Math.abs(event.touches[0]!.clientY - this.#swipe.y) > 36) this.#swipe = null;
    }, { passive: true });
    document.addEventListener("touchcancel", () => { this.#swipe = null; });
    document.addEventListener("touchend", (event) => {
      const swipe = this.#swipe;
      this.#swipe = null;
      const touch = event.changedTouches[0]!;
      if (!swipe || !getSelection()?.isCollapsed || Math.abs(touch.clientY - swipe.y) > 36) return;
      const dx = touch.clientX - swipe.x;
      if (dx >= 64) this.#quote(swipe.message);
      else if (swipe.hold !== undefined && event.timeStamp - swipe.hold >= 500 && Math.abs(dx) < 10) {
        event.preventDefault();
        this.#show(swipe.message, swipe.x, swipe.y);
      }
    }, { passive: false });
    document.addEventListener("contextmenu", (event) => this.#asked(event));
    document.addEventListener("scroll", () => this.close(), { capture: true, passive: true });
    window.addEventListener("resize", () => this.close());
    window.addEventListener("blur", () => this.close());
  }

  get isOpen(): boolean {
    return !this.el.hidden;
  }

  close() {
    clearTimeout(this.#closing);
    if (!this.isOpen) return;
    this.el.hidden = true;
    this.#changed();
  }

  reset() {
    this.#swipe = null;
    this.#hadSelection = false;
    this.#selected = null;
    this.close();
  }

  quoteSelection(selection: boolean) {
    const selected = getSelection()?.isCollapsed ? this.#selected : excerpt();
    if (selected && this.#host().canQuote) return this.#quote(selected.message, selection ? selected.text : undefined);
    this.reset();
    const reason = this.#host().canQuote ? "Select text in one message to reply" : "This thread has expired";
    this.el.replaceChildren(el("div", { class: "when" }, reason));
    this.#place(12, innerHeight);
    this.#closing = setTimeout(() => this.close(), 3000);
  }

  #quote(message: MessageView, text?: string) {
    this.#send({ call: "quote", yours: message.el.classList.contains("you"), selection: text !== undefined, text: text ?? message.quote });
    this.reset();
    getSelection()?.removeAllRanges();
  }

  #asked(event: MouseEvent) {
    const at = event.target as Element;
    if (this.el.contains(at)) return event.preventDefault();
    if (this.#host().platform === "mobile" && this.#host().canQuote) return;
    if (at.closest(HAS_ITS_OWN_MENU) && !(this.#host().canQuote && at.closest(".tile"))) return;
    const selected = this.#selected;
    if (selected && selected.message === messageAt(at)) {
      event.preventDefault();
      return this.#show(selected.message, event.clientX, event.clientY, selected.text);
    }
    if (this.#hadSelection) return;
    const message = messageAt(at);
    if (message?.said || this.#host().platform !== "mobile") event.preventDefault();
    if (!message?.said && !(this.#host().canQuote && message?.quote)) return this.close();
    getSelection()?.removeAllRanges();
    this.#show(message, event.clientX, event.clientY);
  }

  #show(message: MessageView, x: number, y: number, text?: string) {
    const reply = el("button", { onclick: () => this.#quote(message, text) }, icon("reply"), "Reply");
    reply.setAttribute("role", "menuitem");
    const copy = el("button", { onclick: () => this.#copy(text ?? message.said, copy) }, icon("copy"), text ? "Copy" : "Copy message");
    copy.setAttribute("role", "menuitem");
    this.el.replaceChildren();
    if (message.said) this.el.append(copy);
    if (this.#host().canQuote) this.el.append(reply);
    if (!text) this.el.append(el("div", { class: "when" }, message.when));
    this.#place(x, y);
    if (!text) (message.said ? copy : reply).focus({ preventScroll: true });
  }

  #place(x: number, y: number) {
    this.el.hidden = false;
    const { offsetWidth, offsetHeight } = this.el;
    this.el.style.left = `${Math.max(FROM_THE_EDGE, Math.min(x, innerWidth - offsetWidth - FROM_THE_EDGE))}px`;
    this.el.style.top = `${Math.max(FROM_THE_EDGE, Math.min(y, innerHeight - offsetHeight - FROM_THE_EDGE))}px`;
    open(this.el);
    this.#changed();
  }

  #copy(text: string, button: HTMLButtonElement) {
    this.#send({ call: "copy", text });
    button.replaceChildren(icon("done"), "Copied");
    clearTimeout(this.#closing);
    this.#closing = setTimeout(() => this.close(), COPIED_MS);
  }
}
