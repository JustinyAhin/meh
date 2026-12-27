import { clock, clockElsewhere } from "./clock.ts";
import { el, icon, setIcon } from "./dom.ts";
import { TaskRow } from "./going/task-row.ts";
import type { ViewContext } from "./item-view.ts";
import type { Going, PlacedStep } from "./items.ts";
import { open as opens, slide } from "./motion.ts";
import { ARE_SHOWN, Rest, isMany } from "./rest.ts";
import { type Mark, SubthreadRow, dot } from "./subthread-row.ts";
import type { BackgroundTask, Printed, WorkflowProgress } from "./proto.ts";
import { beside, goingSummary, running } from "./words.ts";

const IS_OPEN = "going";
const IS_URGENT_OPEN = "going-urgent";
const IS_OTHER_OPEN = "going-other";
const IS_MID_TURN_OPEN = "going-mid-turn";

function markOf({ state, is_working, is_away }: Going): Mark {
  if (state === "needs_you") return is_working ? "needsYouAndRuns" : "needsYou";
  if (state === "later") return "later";
  return is_working || is_away ? "running" : "background";
}

export class GoingBox {
  readonly el = el("div", { class: "going-box", hidden: true });
  #context: ViewContext;
  #subthreads: { now: Going; row: SubthreadRow }[] = [];
  #tasks: TaskRow[] = [];
  #isInATurn = false;
  #urgent = el("ul", { class: "going", label: "Needs you" });
  #urgentRest = new Rest(() => this.#toggle(IS_URGENT_OPEN, this.#urgentRest));
  #summaryMark = el("span", { class: "mark" });
  #summaryText = el("span");
  #summaryButton: HTMLButtonElement;
  #summary: HTMLElement;
  #list = el("ul", { class: "going", label: "Still going" });
  #rest = new Rest(() => this.#toggle(this.#isInATurn ? IS_OTHER_OPEN : IS_OPEN, this.#rest));

  constructor(context: ViewContext) {
    this.#context = context;
    this.#summaryButton = el("button", { class: "act", onclick: () => this.#toggleSummary() }, this.#summaryText, icon("opens"));
    this.#summary = el("div", { class: "entry line going-summary" }, this.#summaryMark, this.#summaryButton);
  }

  clear() {
    this.#subthreads = [];
    this.#tasks = [];
    this.#isInATurn = false;
    this.#urgent.replaceChildren();
    this.#list.replaceChildren();
    this.el.replaceChildren();
    this.el.hidden = true;
  }

  update(going: readonly Going[], tasks: readonly BackgroundTask[], isInATurn = false) {
    const wasInATurn = this.#isInATurn;
    const subthreads = this.#subthreads;
    this.#subthreads = going.map((now) => ({ now, row: subthreads.find((one) => one.now.thread === now.thread)?.row ?? new SubthreadRow(now.thread, this.#context) }));
    this.#tasks = this.#tasks.filter(({ id }) => tasks.some((task) => task.id === id));
    for (const task of tasks) {
      const known = this.#tasks.find(({ id }) => id === task.id);
      if (known) known.take(task);
      else this.#tasks.push(new TaskRow(task, this.#context));
    }
    const hasOpenTask = this.#tasks.some((task) => task.isOpen);
    if (!isInATurn && wasInATurn) {
      this.#context.opened.delete(IS_MID_TURN_OPEN);
      this.#context.opened.delete(IS_OTHER_OPEN);
      if (hasOpenTask && isMany(this.#subthreads.length + this.#tasks.length)) this.#context.opened.add(IS_OPEN);
    }
    if (isInATurn && !wasInATurn && hasOpenTask) {
      this.#context.opened.add(IS_MID_TURN_OPEN);
      const nonUrgent = this.#subthreads.filter(({ now }) => now.state !== "needs_you").length + this.#tasks.length;
      if (isMany(nonUrgent)) this.#context.opened.add(IS_OTHER_OPEN);
    }
    this.#isInATurn = isInATurn;
    this.#arrange();
    this.tick(clock());
  }

  showSteps(latestOf: (helper: string) => readonly PlacedStep[]) {
    for (const row of this.#tasks) row.show(latestOf);
  }

  hear(task: string, printed: Printed) {
    this.#tasks.find(({ id }) => id === task)?.hear(printed);
  }

  setWorkflow(task: string, progress: WorkflowProgress) {
    this.#tasks.find(({ id }) => id === task)?.setWorkflow(progress);
  }

  tick(now: number) {
    for (const { now: one, row } of this.#subthreads) {
      const isWaiting = one.state === "needs_you";
      const time = one.is_away ? "offline" : isWaiting ? "" : running(clockElsewhere() - one.began_ms);
      row.show({ title: one.title, mark: markOf(one), said: (isWaiting && one.asks) || "", project: one.project ?? "", device: one.device ?? "", facts: beside(one, time), pr: one.pr, isAway: one.is_away });
    }
    for (const row of this.#tasks) row.tick(now);
  }

  #arrange() {
    const focused = document.activeElement instanceof HTMLElement && this.el.contains(document.activeElement) ? document.activeElement : null;
    const urgent = this.#subthreads.filter(({ now }) => now.state === "needs_you");
    const working = this.#subthreads.filter(({ now }) => now.state !== "needs_you" && now.state !== "later");
    const later = this.#subthreads.filter(({ now }) => now.state === "later");
    const taskRows = this.#tasks.map(({ el }) => el);
    const children: HTMLElement[] = [];
    if (!this.#isInATurn) {
      const all = [...urgent.map(({ row }) => row.el), ...working.map(({ row }) => row.el), ...taskRows, ...later.map(({ row }) => row.el)];
      this.#arrangeList(this.#list, all, IS_OPEN, this.#rest, urgent.length);
      this.#urgent.replaceChildren();
      if (all.length) children.push(this.#list);
    } else {
      const urgentRows = urgent.map(({ row }) => row.el);
      this.#arrangeList(this.#urgent, urgentRows, IS_URGENT_OPEN, this.#urgentRest, urgent.length);
      if (urgentRows.length) children.push(this.#urgent);
      const other = [...working.map(({ row }) => row.el), ...taskRows, ...later.map(({ row }) => row.el)];
      if (!other.length) {
        this.#list.replaceChildren();
        this.#context.opened.delete(IS_MID_TURN_OPEN);
        this.#context.opened.delete(IS_OTHER_OPEN);
      } else {
        const workingOnline = working.filter(({ now }) => !now.is_away).length;
        const laterOnline = later.filter(({ now }) => !now.is_away).length;
        const offline = working.length + later.length - workingOnline - laterOnline;
        const summaryMark = workingOnline > 0 || taskRows.length > 0 ? "running" : laterOnline > 0 ? "later" : "background";
        setIcon(this.#summaryMark, summaryMark);
        const text = goingSummary(workingOnline, laterOnline, offline, taskRows.length);
        if (this.#summaryText.textContent !== text) this.#summaryText.textContent = text;
        const isSummaryOpen = this.#context.opened.has(IS_MID_TURN_OPEN);
        this.#summaryButton.setAttribute("aria-expanded", String(isSummaryOpen));
        children.push(this.#summary);
        if (isSummaryOpen) {
          this.#arrangeList(this.#list, other, IS_OTHER_OPEN, this.#rest, 0);
          children.push(this.#list);
        } else {
          this.#list.replaceChildren();
        }
      }
    }
    for (const node of [...this.el.children] as HTMLElement[]) if (!children.includes(node)) node.remove();
    children.forEach((node, i) => this.el.children[i] !== node && this.el.insertBefore(node, this.el.children[i] ?? null));
    this.el.hidden = !children.length;
    if (focused && this.el.contains(focused) && document.activeElement !== focused) focused.focus({ preventScroll: true });
  }

  #arrangeList(list: HTMLElement, all: HTMLElement[], openKey: string, rest: Rest, needYou: number) {
    const { opened } = this.#context;
    if (!isMany(all.length)) opened.delete(openKey);
    const isOpen = opened.has(openKey);
    const cap = needYou === ARE_SHOWN + 1 ? needYou : ARE_SHOWN;
    const shown = isMany(all.length) && !isOpen ? all.slice(0, cap) : all;
    if (isMany(all.length)) rest.show(`${all.length - shown.length} more`, isOpen, needYou > shown.length ? dot("needs-you", "Needs you") : null);
    const next = isMany(all.length) ? [...shown, rest.el] : shown;
    const now = [...list.children] as HTMLElement[];
    if (next.length === now.length && next.every((node, i) => node === now[i])) return;
    slide(now.filter((node) => next.includes(node)), () => {
      for (const node of now) if (!next.includes(node)) node.remove();
      next.forEach((node, i) => list.children[i] !== node && list.insertBefore(node, list.children[i] ?? null));
    });
  }

  #toggle(openKey: string, rest: Rest) {
    const { opened, keep } = this.#context;
    const isOpening = !opened.has(openKey);
    keep(rest.el, () => {
      if (isOpening) opened.add(openKey);
      else opened.delete(openKey);
      this.#arrange();
    }, isOpening);
    rest.focus();
  }

  #toggleSummary() {
    const { opened, keep } = this.#context;
    const isOpening = !opened.has(IS_MID_TURN_OPEN);
    keep(this.#summaryButton, () => {
      if (isOpening) opened.add(IS_MID_TURN_OPEN);
      else opened.delete(IS_MID_TURN_OPEN);
      this.#arrange();
      if (isOpening && this.#list.isConnected) opens(this.#list);
    }, isOpening);
    this.#summaryButton.focus();
  }
}
