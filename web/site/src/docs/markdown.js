import { parse } from "parse5";

const attr = (node, name) => node.attrs?.find((a) => a.name === name)?.value;
const classes = (node) => new Set((attr(node, "class") ?? "").split(/\s+/).filter(Boolean));
const isEl = (node, tag) => node?.nodeName === tag;
const children = (node) => node?.childNodes ?? [];

function find(node, match) {
  if (match(node)) return node;
  for (const child of children(node)) {
    const found = find(child, match);
    if (found) return found;
  }
  return null;
}

function findAll(node, match, out = []) {
  if (match(node)) out.push(node);
  for (const child of children(node)) findAll(child, match, out);
  return out;
}

function rawText(node) {
  if (node.nodeName === "#text") return node.value;
  return children(node).map(rawText).join("");
}

const SKIP = new Set(["script", "style", "template", "svg", "canvas", "button", "link", "noscript", "nav"]);

function isSkipped(node) {
  if (!node?.tagName) return false;
  if (SKIP.has(node.tagName)) return true;
  if (attr(node, "aria-hidden") === "true") return true;
  const cls = classes(node);
  if (cls.has("copy") || cls.has("sl-anchor-link") || cls.has("dark:sl-hidden")) return true;
  return false;
}

const collapse = (text) => text.replace(/\s+/g, " ");

function resolveHref(href, origin) {
  if (!href) return "";
  if (href.startsWith("/")) return `${origin}${href}`;
  return href;
}

const MARKS = { strong: "**", b: "**", em: "*", i: "*" };

function inline(node, origin) {
  if (node.nodeName === "#text") return collapse(node.value);
  if (isSkipped(node)) return "";
  const tag = node.tagName;
  if (!tag) return children(node).map((c) => inline(c, origin)).join("");
  if (tag === "br") return "\n";
  if (tag === "img") {
    const alt = (attr(node, "alt") ?? "").trim();
    return alt;
  }
  if (tag === "code") {
    const code = rawText(node);
    const fence = code.includes("`") ? "``" : "`";
    const pad = code.startsWith("`") || code.endsWith("`") ? " " : "";
    return `${fence}${pad}${code}${pad}${fence}`;
  }
  const inner = children(node).map((c) => inline(c, origin)).join("");
  if (tag === "a") {
    const text = inner.trim();
    const href = resolveHref(attr(node, "href"), origin);
    if (!text) return "";
    return href ? `[${text}](${href})` : text;
  }
  const mark = MARKS[tag];
  if (mark) {
    const text = inner.trim();
    if (!text) return "";
    const lead = inner.startsWith(" ") ? " " : "";
    const tail = inner.endsWith(" ") ? " " : "";
    return `${lead}${mark}${text}${mark}${tail}`;
  }
  if (tag === "small") {
    const text = inner.trim();
    return text ? ` (${text})` : "";
  }
  return inner;
}

function inlineText(node, origin) {
  let out = "";
  let prevBold = false;
  for (const c of children(node)) {
    const piece = inline(c, origin);
    if (!piece) continue;
    if (prevBold && !out.endsWith(" ") && /^[A-Za-z0-9]/.test(piece)) out += " ";
    out += piece;
    prevBold = isEl(c, "strong") || isEl(c, "b");
  }
  return out
    .replace(/ *\n */g, "\n")
    .replace(/[ \t]{2,}/g, " ")
    .trim();
}

function codeBlock(node) {
  const pre = isEl(node, "pre") ? node : find(node, (n) => isEl(n, "pre"));
  const rawLang = attr(pre, "data-language") ?? "";
  const lang = rawLang === "plaintext" || rawLang === "text" ? "" : rawLang;
  const ecLines = findAll(pre, (n) => n.tagName === "div" && classes(n).has("ec-line"));
  const text = ecLines.length
    ? ecLines.map((line) => rawText(find(line, (n) => classes(n).has("code")) ?? line)).join("\n")
    : rawText(pre).replace(/\n$/, "");
  const fence = text.includes("```") ? "````" : "```";
  return `${fence}${lang}\n${text}\n${fence}`;
}

function tableBlock(node, origin) {
  const rows = findAll(node, (n) => isEl(n, "tr")).map((tr) =>
    children(tr)
      .filter((c) => isEl(c, "th") || isEl(c, "td"))
      .map((cell) => inlineText(cell, origin).replace(/\|/g, "\\|").replace(/\n+/g, " ")),
  );
  const width = Math.max(...rows.map((r) => r.length));
  const pad = (row) => Array.from({ length: width }, (_, i) => row[i] ?? "");
  const thead = find(node, (n) => isEl(n, "thead"));
  const hasHeader = thead && findAll(thead, (n) => isEl(n, "th")).some((th) => inlineText(th, origin));
  const head = hasHeader ? pad(rows[0]) : Array.from({ length: width }, () => "");
  const body = (hasHeader ? rows.slice(1) : rows).map(pad);
  const fmt = (row) => `| ${row.join(" | ")} |`;
  const sep = `| ${Array.from({ length: width }, () => "---").join(" | ")} |`;
  return [fmt(head), sep, ...body.map(fmt)].join("\n");
}

function listBlock(node, origin, ordered, depth) {
  const items = children(node).filter((c) => isEl(c, "li"));
  const indent = "  ".repeat(depth);
  return items
    .map((li, i) => {
      const marker = ordered ? `${i + 1}. ` : "- ";
      const parts = childBlocks(li, origin, depth + 1);
      const first = parts.shift() ?? "";
      const rest = parts.map((p) =>
        p
          .split("\n")
          .map((l) => (l.startsWith("  ".repeat(depth + 1)) ? l : `${indent}  ${l}`))
          .join("\n"),
      );
      return [`${indent}${marker}${first}`, ...rest].filter(Boolean).join("\n");
    })
    .filter(Boolean)
    .join("\n");
}

function quote(text) {
  return text
    .split("\n")
    .map((line) => (line ? `> ${line}` : ">"))
    .join("\n");
}

const BLOCK = new Set(["div", "section", "article", "header", "footer", "main", "nav", "aside", "figure", "figcaption", "p", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "table", "pre", "blockquote", "hr", "dl"]);

function childBlocks(node, origin, depth) {
  const out = [];
  let inlineBuf = [];
  const flush = () => {
    const text = inlineBuf
      .join("")
      .replace(/[ \t]{2,}/g, " ")
      .trim();
    inlineBuf = [];
    if (text) out.push(text);
  };
  for (const child of children(node)) {
    if (isSkipped(child)) continue;
    if (BLOCK.has(child.tagName)) {
      flush();
      const b = blocks(child, origin, depth);
      if (b) out.push(b);
    } else {
      inlineBuf.push(inline(child, origin));
    }
  }
  flush();
  return out;
}

function blocks(node, origin, depth = 0) {
  if (node.nodeName === "#text") return collapse(node.value).trim();
  if (isSkipped(node)) return "";
  const tag = node.tagName;
  if (!tag) return children(node).map((c) => blocks(c, origin)).filter(Boolean).join("\n\n");
  const cls = classes(node);

  if (cls.has("expressive-code") || tag === "pre") return codeBlock(node);

  if (/^h[1-6]$/.test(tag)) {
    const level = Number(tag[1]);
    const text = inlineText(node, origin);
    return text ? `${"#".repeat(level)} ${text}` : "";
  }
  if (tag === "p") return inlineText(node, origin);
  if (tag === "hr") return "---";
  if (tag === "ul") return listBlock(node, origin, false, depth);
  if (tag === "ol") return listBlock(node, origin, true, depth);
  if (tag === "dl") {
    const groups = children(node).filter((c) => isEl(c, "div"));
    if (groups.length) {
      return groups
        .map((div) => {
          const dt = find(div, (n) => isEl(n, "dt"));
          const dd = find(div, (n) => isEl(n, "dd"));
          const term = dt ? inlineText(dt, origin) : "";
          const desc = dd ? inlineText(dd, origin) : "";
          return term && desc ? `- **${term}:** ${desc}` : term || desc;
        })
        .filter(Boolean)
        .join("\n");
    }
  }
  if (tag === "table") return tableBlock(node, origin);
  if (tag === "blockquote") {
    const inner = children(node).map((c) => blocks(c, origin)).filter(Boolean).join("\n\n");
    return inner ? quote(inner) : "";
  }
  if (tag === "aside") {
    const title = attr(node, "aria-label")?.trim();
    const inner = children(node).map((c) => blocks(c, origin)).filter(Boolean).join("\n\n");
    const combined = title ? `**${title}**\n\n${inner}` : inner;
    return combined ? quote(combined) : "";
  }
  if (tag === "figure") {
    const parts = children(node).map((c) => blocks(c, origin)).filter(Boolean);
    return parts.join("\n\n");
  }
  if (tag === "figcaption") return inlineText(node, origin);
  return childBlocks(node, origin, depth).join("\n\n");
}

export function htmlToMarkdown(html, { origin = "https://meh.tools" } = {}) {
  const doc = parse(html);
  const main = find(doc, (n) => isEl(n, "main"));
  const h1 = find(main, (n) => isEl(n, "h1"));
  const lead = find(main, (n) => isEl(n, "p") && classes(n).has("lead"));
  const content = find(main, (n) => classes(n).has("sl-markdown-content"));
  const title = h1 ? (attr(h1, "data-alone") ?? inlineText(h1, origin)) : "";
  const description = lead ? inlineText(lead, origin) : "";
  const body = content ? blocks(content, origin) : "";
  const parts = [title && `# ${title}`, description, body].filter(Boolean);
  return `${parts.join("\n\n").replace(/\n{3,}/g, "\n\n").trim()}\n`;
}

export function llmsTxt(groups, { origin = "https://meh.tools" } = {}) {
  const sections = groups.map(
    ({ label, pages }) =>
      `## ${label}\n\n${pages
        .map(({ title, mdPath, description }) => `- [${title}](${origin}${mdPath})${description ? `: ${description}` : ""}`)
        .join("\n")}`,
  );
  return `# meh\n\n> Your coding agents, on your own computers, in one app.\n\n${sections.join("\n\n")}\n`;
}
