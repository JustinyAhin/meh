import { el, icon } from "./dom.ts";
import { openLink } from "./links.ts";
import type { Send } from "./markdown-view.ts";
import type { Widget, WidgetBlock, WidgetRow, WidgetStat, WidgetTone } from "./proto.ts";

function toneClass(tone?: WidgetTone | null): string {
  if (tone === "good" || tone === "warn" || tone === "bad") return ` is-${tone}`;
  return "";
}

function drawStat(stat: WidgetStat): HTMLElement {
  return el(
    "div",
    { class: "widget-stat" },
    el("dt", { class: "widget-stat-label" }, stat.label),
    el(
      "dd",
      { class: `widget-stat-value${toneClass(stat.tone)}` },
      stat.value,
      stat.detail ? el("span", { class: "widget-stat-detail" }, stat.detail) : null,
    ),
  );
}

function drawRow(row: WidgetRow): HTMLElement {
  const depth = Math.min(Math.max(row.indent ?? 0, 0), 8);
  const item = el(
    "li",
    { class: "widget-row" },
    el(
      "div",
      { class: "widget-row-main" },
      row.tone && row.tone !== "unknown" ? el("span", { class: `widget-dot${toneClass(row.tone)}` }) : null,
      el(
        "div",
        { class: "widget-row-text" },
        el("span", { class: row.mono ? "widget-row-title is-mono" : "widget-row-title" }, row.title),
        row.detail ? el("span", { class: "widget-row-detail" }, row.detail) : null,
        row.body ? el("p", { class: "widget-row-body" }, row.body) : null,
      ),
    ),
    row.says ? el("span", { class: "widget-row-says" }, row.says) : null,
  );
  if (depth > 0) item.style.setProperty("--depth", String(depth));
  return item;
}

function drawBlock(block: WidgetBlock): HTMLElement | null {
  switch (block.block) {
    case "heading":
      return el("h4", { class: "widget-heading" }, block.text);
    case "text":
      return el("p", { class: "widget-text" }, block.text);
    case "quiet":
      return el("p", { class: "widget-quiet" }, block.text);
    case "stats":
      return el("dl", { class: "widget-stats" }, ...block.stats.map(drawStat));
    case "facts":
      return el(
        "dl",
        { class: "widget-facts" },
        ...block.rows.flatMap(([label, value]) => [
          el("dt", { class: "widget-fact-key" }, label),
          el("dd", { class: "widget-fact-val" }, value),
        ]),
      );
    case "rows":
      return el("ul", { class: "widget-rows" }, ...block.rows.map(drawRow));
    default:
      return null;
  }
}

export function drawWidget(widget: Widget, send: Send): HTMLElement {
  const link = widget.link && widget.link.url.startsWith("https://")
    ? el(
        "button",
        {
          class: "widget-link",
          title: widget.link.url,
          onclick: (event) => openLink(widget.link!.url, send, event),
        },
        widget.link.label,
        icon("outside"),
      )
    : null;
  const head = widget.title || link
    ? el("div", { class: "widget-head" }, widget.title ? el("span", { class: "widget-title" }, widget.title) : el("span", {}), link)
    : null;
  const blocks = widget.blocks.map(drawBlock).filter((node): node is HTMLElement => node !== null);
  return el("div", { class: "widget" }, head, el("div", { class: "widget-body" }, ...blocks));
}
