import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(import.meta.dirname, "..");
const OUTPUT = join(root, "web/conversation/src/frame/icons.ts");

export const ICON_NAMES = [
  "arrow-up-right",
  "asterisk",
  "bot",
  "check",
  "chevron-down",
  "chevron-right",
  "circle-stop",
  "copy",
  "external-link",
  "file-text",
  "folder",
  "git-branch",
  "git-merge",
  "git-merge-conflict",
  "git-pull-request",
  "git-pull-request-arrow",
  "git-pull-request-closed",
  "git-pull-request-draft",
  "list-filter",
  "locate-fixed",
  "maximize",
  "minus",
  "pencil",
  "play",
  "plus",
  "refresh-cw",
  "search",
  "terminal",
  "wrench",
  "x",
];

const GEOMETRY_ATTRIBUTES = new Set(["d", "x", "y", "x1", "y1", "x2", "y2", "cx", "cy", "r", "width", "height", "rx", "ry", "points"]);

function lucideFolder() {
  const host = execFileSync("rustc", ["--print", "host-tuple"], { cwd: root, encoding: "utf8" }).trim();
  const metadata = execFileSync("cargo", ["metadata", "--locked", "--format-version", "1", "--filter-platform", host], {
    cwd: root,
    maxBuffer: 1 << 28,
  });
  const packs = JSON.parse(metadata).packages.filter((pkg) => pkg.name === "gpui-kit-assets");
  if (packs.length !== 1) throw new Error("Expected one gpui-kit-assets in Cargo.lock");
  return join(dirname(packs[0].manifest_path), "assets/icons");
}

function attributesOf(name, raw) {
  const attrs = {};
  for (const [, attr, value] of raw.matchAll(/([a-zA-Z0-9_-]+)="([^"]*)"/g)) {
    if (!GEOMETRY_ATTRIBUTES.has(attr)) throw new Error(`Unsupported attribute ${attr} in ${name}`);
    attrs[attr] = value;
  }
  return attrs;
}

const fmt = (value) => {
  const text = Number(value.toFixed(4)).toString();
  return text === "-0" ? "0" : text;
};

function pointsToPath(points, closed) {
  const numbers = points.trim().split(/[\s,]+/).map(Number);
  if (numbers.length < 4 || numbers.length % 2 !== 0) throw new Error(`Invalid points: ${points}`);
  let path = `M${fmt(numbers[0])} ${fmt(numbers[1])}`;
  for (let i = 2; i < numbers.length; i += 2) path += `L${fmt(numbers[i])} ${fmt(numbers[i + 1])}`;
  return closed ? `${path}z` : path;
}

function rectToPath(attrs) {
  const x = Number(attrs.x ?? 0);
  const y = Number(attrs.y ?? 0);
  const w = Number(attrs.width);
  const h = Number(attrs.height);
  const rx = Math.min(Number(attrs.rx ?? attrs.ry ?? 0), w / 2);
  const ry = Math.min(Number(attrs.ry ?? attrs.rx ?? 0), h / 2);
  if (rx === 0 && ry === 0) return `M${fmt(x)} ${fmt(y)}h${fmt(w)}v${fmt(h)}h${fmt(-w)}z`;
  return (
    `M${fmt(x + rx)} ${fmt(y)}` +
    `h${fmt(w - 2 * rx)}a${fmt(rx)} ${fmt(ry)} 0 0 1 ${fmt(rx)} ${fmt(ry)}` +
    `v${fmt(h - 2 * ry)}a${fmt(rx)} ${fmt(ry)} 0 0 1 ${fmt(-rx)} ${fmt(ry)}` +
    `h${fmt(-(w - 2 * rx))}a${fmt(rx)} ${fmt(ry)} 0 0 1 ${fmt(-rx)} ${fmt(-ry)}` +
    `v${fmt(-(h - 2 * ry))}a${fmt(rx)} ${fmt(ry)} 0 0 1 ${fmt(rx)} ${fmt(-ry)}z`
  );
}

const NUMBER = String.raw`[-+]?(?:\d*\.\d+|\d+)(?:[eE][-+]?\d+)?`;
const LEADING_MOVE = new RegExp(`^m[\\s,]*(${NUMBER})[\\s,]*(${NUMBER})([\\s\\S]*)$`);

function normalizeLeadingMove(d) {
  const trimmed = d.trim();
  if (!trimmed.startsWith("m")) return trimmed;
  const match = trimmed.match(LEADING_MOVE);
  if (!match) throw new Error(`Could not normalize leading m in path: ${d}`);
  const [, x, y, rest] = match;
  const tail = rest.replace(/^[\s,]+/, "");
  if (!tail || /^[a-zA-Z]/.test(tail)) return `M${x} ${y}${tail}`;
  return `M${x} ${y}l${tail}`;
}

function svgToPath(name, svg) {
  const inner = svg.match(/<svg[^>]*>([\s\S]*?)<\/svg>/)?.[1]?.trim();
  if (!inner) throw new Error(`Could not parse SVG for ${name}`);
  const parts = [];
  for (const [, tag, raw] of inner.matchAll(/<([a-zA-Z]+)\s+([^>]*?)\/>/g)) {
    const attrs = attributesOf(name, raw);
    if (tag === "path") {
      parts.push(normalizeLeadingMove(attrs.d));
    } else if (tag === "line") {
      const [x1, y1, x2, y2] = [Number(attrs.x1 ?? 0), Number(attrs.y1 ?? 0), Number(attrs.x2 ?? 0), Number(attrs.y2 ?? 0)];
      parts.push(x1 === x2 ? `M${fmt(x1)} ${fmt(y1)}V${fmt(y2)}` : y1 === y2 ? `M${fmt(x1)} ${fmt(y1)}H${fmt(x2)}` : `M${fmt(x1)} ${fmt(y1)}L${fmt(x2)} ${fmt(y2)}`);
    } else if (tag === "circle") {
      const [cx, cy, r] = [Number(attrs.cx ?? 0), Number(attrs.cy ?? 0), Number(attrs.r)];
      parts.push(`M${fmt(cx - r)} ${fmt(cy)}a${fmt(r)} ${fmt(r)} 0 1 0 ${fmt(2 * r)} 0a${fmt(r)} ${fmt(r)} 0 1 0 ${fmt(-2 * r)} 0`);
    } else if (tag === "rect") {
      parts.push(rectToPath(attrs));
    } else if (tag === "polyline" || tag === "polygon") {
      parts.push(pointsToPath(attrs.points, tag === "polygon"));
    } else {
      throw new Error(`Unsupported SVG element <${tag}> in ${name}`);
    }
  }
  const leftovers = inner.replaceAll(/<[a-zA-Z]+\s+[^>]*?\/>/g, "").trim();
  if (leftovers) throw new Error(`Unparsed SVG content in ${name}: ${leftovers}`);
  return parts.join("");
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const source = lucideFolder();
  const lines = ICON_NAMES.map((name) => {
    const svg = readFileSync(join(source, `${name}.svg`), "utf8");
    return `  ${JSON.stringify(name)}: ${JSON.stringify(svgToPath(name, svg))},\n`;
  });
  const content = `export const ICONS = {\n${lines.join("")}} as const;\n\nexport type IconName = keyof typeof ICONS;\n`;

  if (process.argv.includes("--check")) {
    const existing = readFileSync(OUTPUT, "utf8");
    if (existing !== content) {
      console.error("web/conversation/src/frame/icons.ts is out of date. mise types writes it");
      process.exit(1);
    }
  } else {
    writeFileSync(OUTPUT, content);
  }
}
