import { el } from "./dom.ts";

export type TokenKind = "kw" | "str" | "num" | "typ" | "cmt";

export interface Token {
  start: number;
  end: number;
  kind: TokenKind;
}

type Lang =
  | "rust"
  | "js"
  | "py"
  | "swift"
  | "kt"
  | "go"
  | "c"
  | "json"
  | "yaml"
  | "toml"
  | "css"
  | "html"
  | "sh"
  | "sql"
  | "md";

const MAX_BYTES = 40_000;
const MAX_LINE_BYTES = 4_000;

const LANGS: Record<string, Lang> = {
  rs: "rust", rust: "rust",
  js: "js", jsx: "js", mjs: "js", cjs: "js", ts: "js", tsx: "js", mts: "js", cts: "js", javascript: "js", typescript: "js",
  py: "py", pyi: "py", python: "py",
  swift: "swift",
  kt: "kt", kts: "kt", kotlin: "kt", java: "kt",
  go: "go", golang: "go",
  c: "c", h: "c", cc: "c", cpp: "c", cxx: "c", hpp: "c", m: "c", mm: "c",
  json: "json", jsonc: "json",
  yml: "yaml", yaml: "yaml",
  toml: "toml",
  css: "css", scss: "css", less: "css",
  html: "html", htm: "html", xml: "html", svg: "html",
  sh: "sh", bash: "sh", zsh: "sh", fish: "sh", shell: "sh",
  sql: "sql",
  md: "md", mdx: "md", markdown: "md",
};

const KEYWORDS: Partial<Record<Lang, Set<string>>> = {
  rust: new Set("as async await break const continue crate else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while".split(" ")),
  js: new Set("as async await break case catch class const continue default delete do else enum export extends false finally for from function if implements import in instanceof interface let new null of package private protected public readonly return static super switch this throw true try type typeof undefined var void while with yield".split(" ")),
  py: new Set("and as assert async await break class continue def del elif else except False finally for from global if import in is lambda None nonlocal not or pass raise return True try while with yield".split(" ")),
  swift: new Set("actor any as associatedtype async await break case catch class continue default defer do else enum extension false fileprivate for func guard if import in init inout internal is let mutating nil nonisolated open operator override private protocol public repeat return self Self some static struct subscript super switch throw throws true try typealias var where while".split(" ")),
  kt: new Set("abstract as break by catch class companion const constructor continue data do else enum external false final finally for fun if import in infix init inline inner interface internal is lateinit null object open operator out override package private protected public reified return sealed super suspend this throw true try typealias val var vararg when where while".split(" ")),
  go: new Set("break case chan const continue default defer else fallthrough false for func go goto if import interface iota map nil package range return select struct switch true type var".split(" ")),
  c: new Set("auto bool break case catch class const constexpr continue default delete do double else enum explicit extern false float for goto if inline int long namespace new nullptr operator private protected public return short signed sizeof static struct switch template this throw true try typedef typename union unsigned using virtual void volatile while".split(" ")),
  sh: new Set("case do done elif else esac export fi for function if in local readonly return select set then unset until while true false".split(" ")),
  sql: new Set("select from where insert into values update set delete create table alter drop index view join left right inner outer on group by order asc desc limit offset having union all distinct as and or not in is null like between exists case when then else end true false with".split(" ")),
  css: new Set("important and or not only media supports layer keyframes from to".split(" ")),
};

export function languageOf(name: string): Lang | null {
  const clean = name.trim().split(",")[0]?.toLowerCase() ?? "";
  return LANGS[clean] ?? null;
}

const isDigit = (c: number) => c >= 48 && c <= 57;
const isUpper = (c: number) => c >= 65 && c <= 90;
const isLower = (c: number) => c >= 97 && c <= 122;
const isAlpha = (c: number) => isUpper(c) || isLower(c);
const isIdent = (c: number) => isAlpha(c) || isDigit(c) || c === 95;
const isSpace = (c: number) => c === 32 || c === 9 || c === 13;

function scanQuoted(line: string, start: number, quote: number): number {
  let i = start + 1;
  while (i < line.length) {
    const c = line.charCodeAt(i);
    if (c === 92 && i + 1 < line.length) {
      i += 2;
      continue;
    }
    if (c === quote) return i + 1;
    i++;
  }
  return line.length;
}

function scanNumber(line: string, start: number): number {
  let i = start;
  if (line.charCodeAt(i) === 45) i++;
  while (i < line.length) {
    const c = line.charCodeAt(i);
    if (isAlpha(c) || isDigit(c) || c === 46 || c === 95) i++;
    else break;
  }
  return i;
}

function scanIdent(line: string, start: number): number {
  let i = start + 1;
  while (i < line.length && isIdent(line.charCodeAt(i))) i++;
  return i;
}

function isRustLifetime(lang: Lang, line: string, at: number): boolean {
  if (lang !== "rust") return false;
  const next = line.charCodeAt(at + 1);
  const after = line.charCodeAt(at + 2);
  if (next === 92 || after === 39) return false;
  return isAlpha(next) || next === 95;
}

function highlightJson(line: string): Token[] {
  const out: Token[] = [];
  let i = 0;
  while (i < line.length) {
    const c = line.charCodeAt(i);
    if (c === 34) {
      const start = i;
      i = scanQuoted(line, i, 34);
      let look = i;
      while (look < line.length && isSpace(line.charCodeAt(look))) look++;
      out.push({ start, end: i, kind: line.charCodeAt(look) === 58 ? "num" : "str" });
    } else if (c === 45 || isDigit(c)) {
      if (c === 45 && !isDigit(line.charCodeAt(i + 1))) {
        i++;
        continue;
      }
      const start = i;
      i = scanNumber(line, i);
      out.push({ start, end: i, kind: "num" });
    } else if (isLower(c)) {
      const start = i;
      i = scanIdent(line, i);
      const word = line.slice(start, i);
      if (word === "true" || word === "false" || word === "null") out.push({ start, end: i, kind: "kw" });
    } else {
      i++;
    }
  }
  return out;
}

function highlightValueTail(line: string, from: number, out: Token[]) {
  let i = from;
  while (i < line.length) {
    const c = line.charCodeAt(i);
    if (c === 35) {
      out.push({ start: i, end: line.length, kind: "cmt" });
      return;
    }
    if (c === 34 || c === 39) {
      const start = i;
      i = scanQuoted(line, i, c);
      out.push({ start, end: i, kind: "str" });
    } else if (isDigit(c)) {
      const start = i;
      i = scanNumber(line, i);
      out.push({ start, end: i, kind: "num" });
    } else if (isAlpha(c) || c === 95) {
      const start = i;
      i = scanIdent(line, i);
      const word = line.slice(start, i);
      if (word === "true" || word === "false" || word === "null") out.push({ start, end: i, kind: "kw" });
    } else {
      i++;
    }
  }
}

function highlightYaml(line: string): Token[] {
  const trimmed = line.trimStart();
  if (trimmed.startsWith("#")) return [{ start: line.length - trimmed.length, end: line.length, kind: "cmt" }];
  const out: Token[] = [];
  const colon = line.indexOf(":");
  if (colon >= 0) {
    const keyPart = line.slice(0, colon);
    const trimmedKey = keyPart.replace(/^[ -]+/, "");
    const keyStart = keyPart.length - trimmedKey.length;
    if (trimmedKey && !trimmedKey.includes('"') && !trimmedKey.includes("'")) {
      out.push({ start: keyStart, end: colon, kind: "num" });
      highlightValueTail(line, colon + 1, out);
      return out;
    }
  }
  highlightValueTail(line, 0, out);
  return out;
}

function highlightToml(line: string): Token[] {
  const trimmed = line.trimStart();
  const indent = line.length - trimmed.length;
  if (trimmed.startsWith("#")) return [{ start: indent, end: line.length, kind: "cmt" }];
  if (trimmed.startsWith("[") && trimmed.trimEnd().endsWith("]")) return [{ start: indent, end: line.trimEnd().length, kind: "typ" }];
  const out: Token[] = [];
  const eq = line.indexOf("=");
  if (eq >= 0) {
    const keyEnd = line.slice(0, eq).trimEnd().length;
    if (keyEnd > indent) out.push({ start: indent, end: keyEnd, kind: "num" });
    highlightValueTail(line, eq + 1, out);
    return out;
  }
  highlightValueTail(line, 0, out);
  return out;
}

function highlightHtml(line: string): Token[] {
  const out: Token[] = [];
  let i = 0;
  while (i < line.length) {
    if (line.startsWith("<!--", i)) {
      const close = line.indexOf("-->", i + 4);
      const end = close < 0 ? line.length : close + 3;
      out.push({ start: i, end, kind: "cmt" });
      i = end;
    } else if (line.charCodeAt(i) === 60) {
      i++;
      if (line.charCodeAt(i) === 47) i++;
      const start = i;
      while (i < line.length && (isIdent(line.charCodeAt(i)) || line.charCodeAt(i) === 45 || line.charCodeAt(i) === 58)) i++;
      if (i > start) out.push({ start, end: i, kind: "kw" });
    } else if (line.charCodeAt(i) === 34 || line.charCodeAt(i) === 39) {
      const start = i;
      i = scanQuoted(line, i, line.charCodeAt(i));
      out.push({ start, end: i, kind: "str" });
    } else {
      i++;
    }
  }
  return out;
}

function highlightMarkdown(line: string, state: { inBlockComment: boolean; inTemplate: boolean; fence: Lang | null }): Token[] {
  const trimmed = line.trimStart();
  if (trimmed.startsWith("```") || trimmed.startsWith("~~~")) {
    state.fence = state.fence ? null : languageOf(trimmed.slice(3).trim().split(/\s/)[0] ?? "");
    return [{ start: 0, end: line.length, kind: "cmt" }];
  }
  if (state.fence) return highlightLine(state.fence, line, { inBlockComment: false, inTemplate: false, fence: null });
  if (trimmed.startsWith("#")) return [{ start: 0, end: line.length, kind: "kw" }];
  const out: Token[] = [];
  for (let i = 0; i < line.length; i++) {
    if (line.charCodeAt(i) === 96) {
      const end = line.indexOf("`", i + 1);
      if (end > i) {
        out.push({ start: i, end: end + 1, kind: "typ" });
        i = end;
      }
    }
  }
  return out;
}

function highlightCodeLine(lang: Lang, line: string, state: { inBlockComment: boolean; inTemplate: boolean }): Token[] {
  const out: Token[] = [];
  const hasSlashComment = lang !== "py" && lang !== "sh" && lang !== "sql";
  const hasHashComment = lang === "py" || lang === "sh";
  const hasDashComment = lang === "sql";
  const hasBlockComment = lang !== "py" && lang !== "sh";
  const hasBacktick = lang === "js" || lang === "go" || lang === "sh";
  const keywords = KEYWORDS[lang];
  let i = 0;

  while (i < line.length) {
    if (state.inTemplate) {
      const start = i;
      while (i < line.length) {
        const ch = line.charCodeAt(i);
        if (ch === 92 && lang !== "go" && i + 1 < line.length) {
          i += 2;
          continue;
        }
        if (ch === 96) {
          i++;
          state.inTemplate = false;
          break;
        }
        i++;
      }
      out.push({ start, end: i, kind: "str" });
      continue;
    }
    if (state.inBlockComment) {
      const close = line.indexOf("*/", i);
      const end = close < 0 ? line.length : close + 2;
      if (close >= 0) state.inBlockComment = false;
      out.push({ start: i, end, kind: "cmt" });
      i = end;
      continue;
    }
    const c = line.charCodeAt(i);
    if (hasBlockComment && c === 47 && line.charCodeAt(i + 1) === 42) {
      const close = line.indexOf("*/", i + 2);
      const end = close < 0 ? line.length : close + 2;
      if (close < 0) state.inBlockComment = true;
      out.push({ start: i, end, kind: "cmt" });
      i = end;
      continue;
    }
    if ((hasSlashComment && c === 47 && line.charCodeAt(i + 1) === 47) || (hasHashComment && c === 35) || (hasDashComment && c === 45 && line.charCodeAt(i + 1) === 45)) {
      out.push({ start: i, end: line.length, kind: "cmt" });
      break;
    }
    if (hasBacktick && c === 96) {
      const start = i;
      i++;
      let closed = false;
      while (i < line.length) {
        const ch = line.charCodeAt(i);
        if (ch === 92 && lang !== "go" && i + 1 < line.length) {
          i += 2;
          continue;
        }
        if (ch === 96) {
          i++;
          closed = true;
          break;
        }
        i++;
      }
      if (!closed) state.inTemplate = true;
      out.push({ start, end: i, kind: "str" });
      continue;
    }
    if (c === 34 || (c === 39 && !isRustLifetime(lang, line, i))) {
      const start = i;
      i = scanQuoted(line, i, c);
      out.push({ start, end: i, kind: "str" });
      continue;
    }
    if (isDigit(c) && (i === 0 || !isIdent(line.charCodeAt(i - 1)))) {
      const start = i;
      i = scanNumber(line, i);
      out.push({ start, end: i, kind: "num" });
      continue;
    }
    if (isAlpha(c) || c === 95 || (lang === "css" && c === 45 && isAlpha(line.charCodeAt(i + 1)))) {
      const start = i;
      i = scanIdent(line, i);
      while (lang === "css" && i < line.length && (isIdent(line.charCodeAt(i)) || line.charCodeAt(i) === 45)) i++;
      const word = line.slice(start, i);
      const lookup = lang === "sql" ? word.toLowerCase() : word;
      if (keywords?.has(lookup)) {
        out.push({ start, end: i, kind: "kw" });
      } else if (lang !== "css" && isUpper(word.charCodeAt(0)) && /[a-z]/.test(word)) {
        out.push({ start, end: i, kind: "typ" });
      } else if (lang === "css" && line.charCodeAt(i) === 58) {
        out.push({ start, end: i, kind: "num" });
      }
      continue;
    }
    i++;
  }
  return out;
}

export function highlightLine(lang: Lang, line: string, state: { inBlockComment: boolean; inTemplate: boolean; fence: Lang | null }): Token[] {
  if (!line || line.length > MAX_LINE_BYTES) return [];
  switch (lang) {
    case "json":
      return highlightJson(line);
    case "yaml":
      return highlightYaml(line);
    case "toml":
      return highlightToml(line);
    case "html":
      return highlightHtml(line);
    case "md":
      return highlightMarkdown(line, state);
    default:
      return highlightCodeLine(lang, line, state);
  }
}

export function highlightCode(text: string, langName: string): Node[] | null {
  const lang = languageOf(langName);
  if (!lang || text.length > MAX_BYTES) return null;
  const lines = text.split("\n");
  const state = { inBlockComment: false, inTemplate: false, fence: null as Lang | null };
  const out: Node[] = [];
  for (let idx = 0; idx < lines.length; idx++) {
    const line = lines[idx]!;
    const tokens = highlightLine(lang, line, state);
    let cursor = 0;
    for (const tok of tokens) {
      if (tok.start > cursor) out.push(document.createTextNode(line.slice(cursor, tok.start)));
      out.push(el("span", { class: `tok-${tok.kind}` }, line.slice(tok.start, tok.end)));
      cursor = tok.end;
    }
    if (cursor < line.length) out.push(document.createTextNode(line.slice(cursor)));
    if (idx + 1 < lines.length) out.push(document.createTextNode("\n"));
  }
  return out;
}
