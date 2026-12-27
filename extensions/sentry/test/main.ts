import type { Json } from "meh";
import { assert, db, render, test, type MockResponse, type Samples, type Rendered } from "meh/test";
import { compare, RESPONSES, RUNS, type Day, type Rules, type TracesData } from "../tools.meh/main.ts";

export type Span = { at: number; n?: number; project?: string; environment?: string; [attribute: string]: string | number | undefined };
export type Params = { get(name: string): string | null; getAll(name: string): string[]; keys(): Iterable<string> };
type Attribute = { name: string; kind: string };
type Fits = (span: Span) => boolean;
type Word = "(" | ")" | "OR" | { is: (value: string | number | undefined) => boolean; of: Attribute; not: boolean };
type Group = { of: (string | number | null)[]; spans: Span[] };

const DAY = 86_400_000;
const HOUR = 3_600_000;
const BUILT_IN: Record<string, string> = {
  "span.duration": "number",
  "gen_ai.usage.input_tokens": "number",
  "gen_ai.usage.output_tokens": "number",
  "gen_ai.cost.total_tokens": "number",
  is_transaction: "number",
};
const TAKES: Record<string, string[]> = {
  events: ["dataset", "project", "environment", "query", "start", "end", "field", "sort", "per_page"],
  "events-timeseries": ["dataset", "project", "environment", "query", "start", "end", "yAxis", "groupBy", "topEvents", "excludeOther", "interval", "sort"],
};

class Refuses extends Error {}
const refuse = (why: string): never => {
  throw new Refuses(why);
};

const attribute = (name: string): Attribute => {
  const [, tag, kind] = name.match(/^tags\[([^,\]]+),(number|string)\]$/) ?? [];
  if (tag) return { name: tag, kind: kind! };
  return /^[\w.]+$/.test(name) ? { name, kind: BUILT_IN[name] ?? "string" } : refuse(`${name} isn't an attribute`);
};

const read = ({ name, kind }: Attribute) => (span: Span) => {
  if (name === "timestamp") return new Date(span.at).toISOString();
  return typeof span[name] === kind ? span[name] : undefined;
};

const bare = (value: string) => value.replace(/^"([\s\S]*)"$/, "$1").replace(/\\(.)/g, "$1");

const matches = (value: string) => {
  const all = value.startsWith("[") ? value.slice(1, -1).split(",").map((one) => bare(one.trim())) : [bare(value)];
  return (one: string | number | undefined) => one !== undefined && (all.length === 1 ? String(one) === all[0] : all.includes(String(one)));
};

const lexed = (query: string) => {
  const words: Word[] = [];
  const each = /\s*(?:(\(|\)|OR(?=\s))|(!?)has:((?:tags\[[^\]]+\]|[\w.])+)|(!?)((?:tags\[[^\]]+\]|[\w.])+):(\[[^\]]*\]|"(?:\\.|[^"\\])*"|[^\s()]+))/y;
  while (query.slice(each.lastIndex).trim()) {
    const from = each.lastIndex;
    const [, mark, hasnt, had, isnt, key, value] = each.exec(query) ?? refuse(`Invalid query near ${query.slice(from)}`);
    if (mark) words.push(mark as "(");
    else if (had) words.push({ is: (one) => one !== undefined, of: attribute(had), not: Boolean(hasnt) });
    else words.push({ is: matches(value!), of: attribute(key!), not: Boolean(isnt) });
  }
  return words;
};

const filter = (query: string): Fits => {
  const words = lexed(query);
  const every = (): Fits => {
    const parts: Fits[] = [];
    for (let word = words[0]; word && word !== ")" && word !== "OR"; word = words[0]) {
      words.shift();
      if (word === "(") {
        parts.push(some());
        if (words.shift() !== ")") refuse("Invalid query: a parenthesis is open");
      } else {
        const { is, of, not } = word;
        const value = read(of);
        parts.push((span) => not !== is(value(span)));
      }
    }
    return parts.length ? parts.reduce((one, other) => (span) => one(span) && other(span)) : () => true;
  };
  const some = (): Fits => {
    const parts = [every()];
    while (words[0] === "OR") {
      words.shift();
      parts.push(every());
    }
    return parts.reduce((one, other) => (span) => one(span) || other(span));
  };
  const all = some();
  return words.length ? refuse("Invalid query: a parenthesis too many") : all;
};

const sum = (all: number[]) => all.reduce((one, other) => one + other, 0);
const times = ({ n = 1 }: Span) => n;

const quantileOf = (all: [value: number, n: number][], share: number) => {
  const sorted = [...all].sort(([a], [b]) => a - b);
  const total = sum(sorted.map(([, n]) => n));
  let left = Math.floor((total - 1) * share);
  return sorted.find(([, n]) => (left -= n) < 0)![0];
};

const unique = (all: [value: string | number, n: number][]) => {
  const each = new Map<string | number, number>();
  for (const [value, n] of all) each.set(value, Math.max(n, each.get(value) ?? 0));
  return sum([...each.values()]);
};

const measured = (field: string, exactUnique = false): ((spans: Span[]) => number | string | null) => {
  if (field === "count()") return (spans) => sum(spans.map(times));
  if (field === "min(timestamp)") return (spans) => (spans.length ? new Date(Math.min(...spans.map((s) => s.at))).toISOString() : null);
  if (field === "max(timestamp)") return (spans) => (spans.length ? new Date(Math.max(...spans.map((s) => s.at))).toISOString() : null);
  const [, how, what] = field.match(/^(p50|p75|p95|p99|avg|sum|count_unique)\((.+)\)$/) ?? refuse(`${field} isn't a function`);
  const its = attribute(what!);
  if (how !== "count_unique" && its.kind !== "number") refuse(`${what} is invalid for parameter 1 in ${how}. It's a string type field`);
  const value = read(its);
  const shares: Record<string, number> = { p50: 0.5, p75: 0.75, p95: 0.95, p99: 0.99 };
  return (spans) => {
    const all = spans.flatMap((span): [any, number][] => (value(span) === undefined ? [] : [[value(span), times(span)]]));
    if (!all.length) return how === "sum" || how === "count_unique" ? 0 : null;
    if (how! in shares) return quantileOf(all, shares[how!]!);
    if (how === "avg") return sum(all.map(([v, n]) => v * n)) / sum(all.map(([, n]) => n));
    if (how === "sum") return sum(all.map(([v, n]) => v * n));
    return exactUnique ? new Set(all.map(([v]) => v)).size : unique(all);
  };
};

const isAFunction = (field: string) => field.endsWith(")");

const grouped = (spans: Span[], names: string[]) => {
  const reads = names.map((name) => read(attribute(name)));
  const groups = new Map<string, Group>();
  for (const span of spans) {
    const of = reads.map((its) => its(span) ?? null);
    const key = JSON.stringify(of);
    if (!groups.has(key)) groups.set(key, { of, spans: [] });
    groups.get(key)!.spans.push(span);
  }
  return [...groups.values()];
};

const compareValues = (a: number | string | null, b: number | string | null) =>
  a === b ? 0 : a === null ? -1 : b === null ? 1 : a < b ? -1 : 1;

const sorted = (groups: Group[], sort: string, names: string[], exactUnique = false) => {
  const [, down, by] = sort.match(/^(-?)(.+)$/)!;
  const at = names.indexOf(by!);
  const value = at < 0 ? measured(by!, exactUnique) : undefined;
  const ranked = groups.map((group) => [value ? value(group.spans) : group.of[at] ?? null, group] as [number | string | null, Group]);
  return ranked.sort(([a], [b]) => compareValues(a, b) * (down ? -1 : 1)).map(([, group]) => group);
};

const rows = (spans: Span[], params: Params, exactUnique = false) => {
  const fields = params.getAll("field");
  const [per, sort] = [Number(params.get("per_page") ?? 50), params.get("sort")];
  if (!fields.length || fields.length > 20) refuse("A table has 1 to 20 fields");
  if (!(per > 0 && per <= 100)) refuse("Invalid per_page value. Must be between 1 and 100.");
  if (sort && !fields.includes(sort.replace(/^-/, ""))) refuse("orderby must also be in the selected columns or groupby");
  const hasAgg = fields.some(isAFunction);
  if (!hasAgg) {
    const reads = fields.map((name) => read(attribute(name)));
    let items = spans.map((span) => ({ n: times(span), row: Object.fromEntries(fields.map((field, i) => [field, reads[i]!(span) ?? null])) }));
    if (sort) {
      const [, down, by] = sort.match(/^(-?)(.+)$/)!;
      items = items.sort((a, b) => compareValues(a.row[by!] ?? null, b.row[by!] ?? null) * (down ? -1 : 1));
    }
    const expanded: Record<string, string | number | null>[] = [];
    for (const item of items) {
      for (let c = 0; c < item.n && expanded.length < per; c += 1) expanded.push(item.row);
      if (expanded.length >= per) break;
    }
    return {
      data: expanded,
      meta: { fields: Object.fromEntries(fields.map((field) => [field, attribute(field).kind])), dataset: "spans", dataScanned: "full" },
    };
  }
  const names = fields.filter((field) => !isAFunction(field));
  const groups = grouped(spans, names);
  if (!names.length && !groups.length) groups.push({ of: [], spans: [] });
  const value = ({ of, spans }: Group, field: string) => (isAFunction(field) ? measured(field, exactUnique)(spans) : of[names.indexOf(field)]);
  const data = (sort ? sorted(groups, sort, names, exactUnique) : groups)
    .slice(0, per)
    .map((group) => Object.fromEntries(fields.map((field) => [field, value(group, field)])));
  return { data, meta: { fields: Object.fromEntries(fields.map((field) => [field, isAFunction(field) ? "number" : "string"])), dataset: "spans", dataScanned: "full" } };
};

const lines = (spans: Span[], params: Params, from: number, to: number, dataScanned: string, exactUnique = false) => {
  const [axes, names, sort, top] = [params.getAll("yAxis"), params.getAll("groupBy"), params.get("sort") ?? "", Number(params.get("topEvents"))];
  const iv = params.get("interval") ?? "1d";
  const step = iv === "1d" ? DAY : iv === "1h" ? HOUR : iv === "4h" ? 4 * HOUR : iv === "6h" ? 6 * HOUR : iv === "12h" ? 12 * HOUR : refuse(`Unknown interval ${iv}`);
  const buckets: number[] = [];
  for (let ts = Math.floor(from / step) * step; ts < to; ts += step) buckets.push(ts);
  const byBucket = (list: Span[]) => {
    const map = new Map<number, Span[]>();
    for (const span of list) {
      const ts = Math.floor(span.at / step) * step;
      if (!map.has(ts)) map.set(ts, []);
      map.get(ts)!.push(span);
    }
    return map;
  };
  if (!names.length) {
    const map = byBucket(spans);
    const timeSeries = axes.map((yAxis) => {
      const value = measured(yAxis, exactUnique);
      const values = buckets.map((timestamp) => ({ timestamp, value: Number(value(map.get(timestamp) ?? []) ?? 0) }));
      return { yAxis, groupBy: null, meta: { interval: step, isOther: false, order: 0, dataScanned }, values };
    });
    return { timeSeries, meta: { dataset: "spans", start: from, end: to } };
  }
  if (!sort || !(top > 0 && top <= 10)) refuse("topEvents needs groupBy, sort, and 1 to 10 of them");
  const timeSeries = sorted(grouped(spans, names), sort, names, exactUnique).slice(0, top).flatMap(({ of, spans }, order) => {
    const map = byBucket(spans);
    const groupBy = names.map((key, at) => ({ key, value: of[at] }));
    return axes.map((yAxis) => {
      const value = measured(yAxis, exactUnique);
      const values = buckets.map((timestamp) => ({ timestamp, value: Number(value(map.get(timestamp) ?? []) ?? 0) }));
      return { yAxis, groupBy, meta: { interval: step, isOther: false, order, dataScanned }, values };
    });
  });
  return { timeSeries, meta: { dataset: "spans", start: from, end: to } };
};

export const explores = (what: string, spans: Span[], params: Params, isPartly = false, exactUnique = false) => {
  try {
    const odd = [...params.keys()].find((name) => !TAKES[what]!.includes(name));
    if (odd) refuse(`This doesn't know ${odd}`);
    if (params.get("dataset") !== "spans") refuse("This only knows spans");
    const [from, to] = ["start", "end"].map((name) => Date.parse(`${params.get(name)}Z`)) as [number, number];
    if (!(from < to)) refuse("start must be before end");
    const proj = params.get("project");
    const env = params.get("environment");
    const fits = filter(params.get("query") ?? "");
    const its = spans.filter((span) =>
      span.at >= from && span.at < to
      && (!proj || span.project === undefined || span.project === proj)
      && (!env || span.environment === env)
      && fits(span),
    );
    return { status: 200, body: what === "events" ? rows(its, params, exactUnique) : lines(its, params, from, to, isPartly ? "partial" : "full", exactUnique) };
  } catch (error) {
    if (error instanceof Refuses) return { status: 400, body: { detail: error.message } };
    throw error;
  }
};

const US = "https://us.sentry.io";
const TITLES = ["Round the total to cents", "Speed up the search", "Fix the flaky login test", "Move the emails to a queue", "Read prices from the warehouse", "Clean up the build"];
const now = Date.now();
const wave = (day: number, by = 0.08) => 1 + by * Math.sin(day * 2.4 + 1);

type Model = { model: string; effort?: string; turns: number; takes: (ago: number) => number; starts?: (ago: number) => number; cost?: number; blocked?: [every: number, category: string, outcome: string] };
type Command = { command: string; project: string; takes: (ago: number) => number; failed?: number; stopped?: (ago: number) => number };
type History = { days?: number; user?: string; models?: Model[]; commands?: Command[] };

const HAIKU: Model = { model: "claude-haiku-5-5", turns: 6, takes: () => 1900, starts: () => 0.6, cost: 0.02, blocked: [9, "bio", "went_on"] };
const MODELS: Model[] = [
  { model: "claude-opus-5-5", effort: "high", turns: 14, takes: (ago) => (ago > 12 ? 3700 : 5200), cost: 0.4, blocked: [4, "cyber", "switched"] },
  { model: "gpt-6.3-astra", effort: "medium", turns: 7, takes: () => 6800, blocked: [7, "cyber", "stopped"] },
  HAIKU,
];
const COMMANDS: Command[] = [
  { command: "cargo clippy", project: "calc", takes: (ago) => (ago > 9 ? 62_000 : 108_000) },
  { command: "cargo test", project: "calc", takes: () => 95_000, failed: 3, stopped: (ago) => (ago > 9 ? 0 : 12) },
  { command: "npm test", project: "website", takes: () => 21_000, failed: 6 },
  { command: "git status", project: "calc", takes: () => 40 },
];
const FILES: [tool: string, takes: number, times: number][] = [["Read", 90, 150], ["Edit", 160, 75], ["Grep", 700, 75], ["WebFetch", 4200, 10], ["mcp__linear__get_issue", 900, 12]];

const lately = Array.from({ length: 31 }, (_, ago) => ago);
const before = [45, 60, 75];

const SOMETIMES = 3;
const WEEK = 7;

const history = ({ days = 90, user = "1", models = MODELS, commands = COMMANDS }: History = {}): Span[] =>
  [...lately, ...before].filter((ago) => ago <= days).flatMap((ago) => {
    const at = ago ? Math.floor(now / DAY) * DAY - ago * DAY + DAY / 2 : now - 1;
    const span = (more: Record<string, string | number | undefined>): Span => ({ at, "user.id": user, ...more });
    const about = (value: number, by = 0) => value * wave(ago + by);
    const worked = models.flatMap(({ model, effort, turns, takes, starts = () => 1.5, cost, blocked }, order) => {
      const place = (ago + order) % TITLES.length;
      const shared = { "gen_ai.conversation.id": `01B2C3D400700000000000000${place}`, "meh.project": place % 3 ? "calc" : "website" };
      const turn = (n: number, trace: string, more: object) => span({ ...shared, n, trace: `${user}-${ago}-${order}-${trace}`, "gen_ai.operation.name": "invoke_agent", "meh.thread.title": TITLES[place], "meh.cost_usd": cost, "span.duration": 300_000, ...more });
      const chat = { ...shared, trace: `${user}-${ago}-${order}-fine`, "gen_ai.operation.name": "chat", "gen_ai.response.model": model, "gen_ai.request.reasoning.level": effort };
      const [every, category, outcome] = blocked ?? [0];
      const isBlocked = every > 0 && ago % every === 0;
      const many = turns * (ago < TITLES.length ? 1 : SOMETIMES);
      return [
        ...(many === turns || ago % SOMETIMES === 0 ? [turn(many, "fine", {}), span({ ...chat, n: many, "meh.usage.of": "rest", "meh.cost_usd": cost, "span.duration": 300_000 })] : []),
        ...(isBlocked ? [turn(1, "blocked", { "meh.blocked.category": category, "meh.blocked.outcome": outcome, "meh.blocked.model": model, "meh.cost_usd": undefined })] : []),
        span({ ...chat, n: 5 * turns, "meh.usage.of": "response", "meh.cost_usd": cost && 0, "span.duration": about(takes(ago)), "gen_ai.response.time_to_first_chunk": about(starts(ago), 1), "gen_ai.usage.input_tokens": about(42_000, 2), "gen_ai.usage.output_tokens": about(480, 3) }),
      ];
    });
    const tool = (name: string, more: object) => span({ "gen_ai.operation.name": "execute_tool", "gen_ai.tool.name": name, "gen_ai.conversation.id": `01B2C3D400700000000000000${ago % TITLES.length}`, "meh.project": "calc", ...more });
    const ran = commands.flatMap(({ command, project, takes, failed, stopped }) => {
      const its = { "meh.project": project, "meh.command": command, "meh.commands.count": 1, "span.duration": about(takes(ago)) };
      return [
        tool("Bash", { ...its, n: 25 }),
        tool("Bash", { ...its, n: failed ?? 0, "error.type": "tool_failed" }),
        tool("Bash", { ...its, n: stopped?.(ago) ?? 0, "error.type": "interrupted", "span.duration": 9000 }),
      ].filter(({ n }) => n);
    });
    if (ago % WEEK) return [...worked, ...ran];
    const both = tool("Bash", { n: 25 * WEEK, "meh.command": "cargo fmt", "meh.commands.count": 2, "span.duration": 90_000 + (90 - ago) * 1000 });
    return [...worked, ...ran, both, ...FILES.map(([name, takes, n]) => tool(name, { n: n * WEEK, "span.duration": takes }))];
  });

const colleague = () => history({ user: "2", days: 30, commands: [], models: [{ model: "somebody-elses", effort: "high", turns: 40, takes: (ago) => (ago > 9 ? 1000 : 90_000), cost: 9 }] });
const aTest = ["invoke_agent", "chat"].map((operation): Span => ({ at: now - DAY / 2, trace: "a-test", "user.id": "1", "gen_ai.operation.name": operation, "gen_ai.request.model": "test", "span.duration": 1000 }));
const few = { models: MODELS.slice(0, 1), commands: COMMANDS.slice(0, 1) };
const steady = { models: few.models.map((its) => ({ ...its, takes: () => its.takes(90) })), commands: few.commands.map((its) => ({ ...its, takes: () => its.takes(90) })) };

const HISTORIES: Record<string, () => Span[]> = {
  calculator: () => [...history(), ...colleague()],
  search: () => [...history(few), ...colleague()],
  website: () => history({ ...few, commands: COMMANDS }),
  warehouse: () => history(steady),
  emails: () => history({ days: 3, models: MODELS.map(({ blocked, ...its }) => its) }),
  "ios-app": () => history({ days: 28, commands: [], models: [{ ...HAIKU, starts: (ago) => (ago > 8 ? 0.6 : 1.4) }] }),
  "landing-page": () => [...aTest, ...colleague()],
};
const FAILS: Record<string, number> = { gateway: 429, payments: 503, "not-there": 404 };

const paramsOf = (url: string): Params => {
  const all = url.slice(url.indexOf("?") + 1).split("&").map((pair) => pair.split("=").map(decodeURIComponent) as [string, string]);
  const getAll = (name: string) => all.filter(([its]) => its === name).map(([, value]) => value);
  return { getAll, get: (name) => getAll(name)[0] ?? null, keys: () => all.map(([name]) => name) };
};

const explored = (slug: string, isPartly: (query: string) => boolean = () => false) => {
  const known = new Map<string, MockResponse>();
  let spans: Span[] | undefined;
  const answers = (url: string): MockResponse => {
    if (FAILS[slug]) return { status: FAILS[slug] };
    const params = paramsOf(url);
    const [, what] = url.match(/^https:\/\/us\.sentry\.io\/api\/0\/organizations\/acme\/(events|events-timeseries)\/\?/)!;
    assert.equal(params.get("project"), "101");
    spans ??= HISTORIES[slug]!();
    const { status, body } = explores(what!, spans, params, isPartly(params.get("query")!));
    assert.equal(status, 200, JSON.stringify(body));
    return { json: body };
  };
  return (url: string) => known.get(url) ?? known.set(url, answers(url)).get(url)!;
};

const sendsTo = (slug: string) => ({ label: `acme/${slug}`, value: { region: US, organization: "acme", project: "101", slug } });
const at = (slug: string, isPartly?: (query: string) => boolean) => ({ account: { user_id: "1", sends_to: sendsTo(slug), responses: explored(slug, isPartly) } });

type TraceOrg = { slug: string; region: string; organizationUrl?: string };
type TraceProject = { id: string; slug: string; name?: string; platform?: string };
type TraceFixture = {
  orgs?: TraceOrg[];
  projects?: Record<string, TraceProject[]>;
  envs?: Record<string, string[] | number>;
  spans?: Span[];
  onRequest?: (url: string) => MockResponse | undefined;
  failStatus?: number;
};

const recentAt = (agoHours: number) => now - agoHours * HOUR;

const makeTracesResponder = (fixture: TraceFixture) => {
  const orgs = fixture.orgs ?? [{ slug: "acme", region: US }];
  const projects = fixture.projects ?? { acme: [{ id: "101", slug: "api", name: "API", platform: "rust" }] };
  const envs = fixture.envs ?? { "acme/api": ["prod", "staging"] };
  const spans = fixture.spans ?? [];
  return (url: string): MockResponse | undefined => {
    const custom = fixture.onRequest?.(url);
    if (custom) return custom;
    if (fixture.failStatus) return { status: fixture.failStatus };
    if (url === "https://sentry.io/api/0/organizations/") {
      return {
        json: orgs.map((o) => ({
          slug: o.slug,
          links: { regionUrl: o.region, ...(o.organizationUrl !== undefined ? { organizationUrl: o.organizationUrl } : {}) },
        })),
      };
    }
    for (const org of orgs) {
      if (url === `${org.region}/api/0/organizations/${encodeURIComponent(org.slug)}/projects/?collapse=latestDeploys&collapse=unusedFeatures`) {
        return { json: projects[org.slug] ?? [] };
      }
      for (const proj of projects[org.slug] ?? []) {
        if (url === `${org.region}/api/0/projects/${encodeURIComponent(org.slug)}/${encodeURIComponent(proj.slug)}/environments/`) {
          const entry = envs[`${org.slug}/${proj.slug}`] ?? [];
          if (typeof entry === "number") return { status: entry };
          return { json: entry.map((name) => ({ name })) };
        }
      }
    }
    const m = url.match(/\/api\/0\/organizations\/[^/]+\/(events|events-timeseries)\/\?/);
    if (m) {
      const { status, body } = explores(m[1]!, spans, paramsOf(url), false, true);
      assert.equal(status, 200, JSON.stringify(body));
      return { json: body };
    }
    return undefined;
  };
};

const sampleSpans = (): Span[] => [
  { at: recentAt(12), n: 800, project: "101", environment: "prod", is_transaction: 1, transaction: "POST /api/search", "span.op": "http.server", "span.status": "ok", "span.duration": 410, release: "v2.14.3", trace: "t-search-1" },
  { at: recentAt(24), n: 200, project: "101", environment: "prod", is_transaction: 1, transaction: "POST /api/search", "span.op": "http.server", "span.status": "ok", "span.duration": 1840, release: "v2.14.3", trace: "t-search-2" },
  { at: recentAt(36), n: 600, project: "101", environment: "prod", is_transaction: 1, transaction: "GET /api/feed", "span.op": "http.server", "span.status": "ok", "span.duration": 120, release: "v2.14.2", trace: "t-feed-1" },
  { at: recentAt(8), n: 400, project: "101", environment: "prod", is_transaction: 0, "span.op": "mcp.server", "mcp.tool.name": "schedule_delivery", "span.status": "ok", "span.duration": 410, "mcp.client.name": "claude-code", trace: "t-mcp-1" },
  { at: recentAt(6), n: 18, project: "101", environment: "prod", is_transaction: 0, "span.op": "mcp.server", "mcp.tool.name": "schedule_delivery", "span.status": "unavailable", "span.duration": 1820, "mcp.client.name": "claude-code", trace: "t-mcp-2" },
];

export const samples: Samples = {
  page: at("calculator"),
  pages: {
    traces: {
      account: {
        responses: makeTracesResponder({ spans: sampleSpans() }),
      },
    },
  },
  settings: {
    account: {
      responses: {
        "https://sentry.io/api/0/organizations/": { json: [{ slug: "acme", links: { regionUrl: US } }] },
        [`${US}/api/0/organizations/acme/projects/?collapse=latestDeploys&collapse=unusedFeatures`]: { json: [{ id: "7", slug: "website" }] },
      },
    },
  },
};

const DAYS = 29;
const LATELY = 22;
const month = (each: (day: number) => Partial<Day>): Day[] => Array.from({ length: DAYS }, (_, day) => ({ count: 60, read: 40_000, wrote: 500, value: null, ...each(day) }));
const responses = (value: (day: number) => number, more: (day: number) => Partial<Day> = () => ({})) => month((day) => ({ value: value(day) * wave(day), ...more(day) }));
const says = (days: Day[], rules: Rules = RESPONSES) => {
  const said = compare(days, rules);
  return typeof said === "string" ? said : { ...said, from: Math.round(said.from / 100) / 10, to: Math.round(said.to / 100) / 10 };
};
const since = (days: Day[], rules?: Rules) => (says(days, rules) as { since?: number }).since;

test("a model that got slower and stayed there is a line, with the day it began", () => {
  const slower = says(responses((day) => (day < 20 ? 3600 : 4900))) as { from: number; to: number; since: number };
  assert.equal(slower.since, 20);
  assert.ok(slower.from > 3.4 && slower.from < 3.8 && slower.to > 4.6 && slower.to < 5.2, JSON.stringify(slower));
  assert.equal(says(responses((day) => (day < 24 ? 5000 : 3000))), "same", "only 5 of the last 7 days");
  assert.equal(since(responses((day) => (day < 23 ? 5000 : 3000))), 23, "faster counts too");
});

test("too little data is never a line", () => {
  const slower = (day: number) => (day < LATELY ? 3000 : 6000);
  assert.equal(says([]), "too little");
  assert.equal(says(responses(slower, () => ({ count: 19 }))), "too little");
  assert.equal(says(responses(slower, (day) => ({ count: day < 18 ? 0 : 60 }))), "too little", "4 days before");
  assert.equal(says(responses(slower, (day) => ({ count: day > 25 ? 3 : 60 }))), "too little", "4 days lately");
  const runs = (count: number) => month((day) => ({ value: slower(day) * wave(day), count }));
  assert.equal(says(runs(4), RUNS), "too little");
  assert.equal(since(runs(5), RUNS), LATELY, "a command needs fewer");
});

test("odd days change nothing, neither their number nor when it began", () => {
  for (const odd of [5, 22, 25, 28]) assert.equal(says(responses((day) => (day === odd ? 20_000 : 3000))), "same", `day ${odd}`);
  assert.equal(says(responses((day) => ([22, 24, 26].includes(day) ? 9000 : 3000))), "same");
  const step = (day: number) => (day < LATELY ? 3000 : 4500);
  assert.equal(since(responses((day) => (day === 9 ? 12_000 : step(day)))), LATELY);
  assert.equal(since(responses((day) => (day === 25 ? 3000 : step(day)))), LATELY);
});

test("a slow drift has no day it began", () => {
  const drift = says(responses((day) => 3000 + day * 100)) as { from: number; to: number; since?: number };
  assert.equal(drift.since, undefined);
  assert.ok(drift.to > drift.from * 1.2);
  assert.equal(says(responses((day) => 3000 + day * 15)), "same");
});

test("a switch of effort is two short histories, not a slower model", () => {
  const isHigh = (day: number) => day >= LATELY;
  const at = (high: boolean) => responses(() => (high ? 7000 : 3000), (day) => ({ count: isHigh(day) === high ? 60 : 0 }));
  assert.deepEqual([at(true), at(false)].map((days) => says(days)), ["too little", "too little"]);
});

test("longer answers and more to read explain a slower model, so it's no line", () => {
  const slower = (day: number) => (day < LATELY ? 3000 : 4500);
  const from = (one: number, other: number) => (day: number) => (day < LATELY ? one : other);
  assert.equal(says(responses(slower, (day) => ({ wrote: from(500, 800)(day) }))), "same");
  assert.equal(says(responses(slower, (day) => ({ read: from(40_000, 90_000)(day) }))), "same");
  assert.equal(says(responses(slower, (day) => ({ wrote: from(800, 500)(day) }))), "same", "shorter ones are other work");
  assert.equal(says(responses(slower, () => ({ wrote: null }))), "same", "nobody knows how much");
  assert.equal(since(responses(slower, (day) => ({ wrote: from(500, 520)(day) }))), LATELY);
});

test("a new model has nothing to compare with", () => {
  assert.equal(says(responses(() => 6000, (day) => ({ count: day < 19 ? 0 : 90 }))), "too little");
});

test("a week off changes nothing", () => {
  const isOff = (first: number, day: number) => day >= first && day < first + 7;
  const off = (first: number) => month((day) => ({ count: isOff(first, day) ? 0 : 60, value: isOff(first, day) ? null : 3000 * wave(day) }));
  assert.equal(says(off(10)), "same");
  assert.equal(says(off(15)), "same", "just before");
  assert.equal(says(off(22)), "too little", "all of the last days");
  const back = responses((day) => (day < 20 ? 3000 : 4500), (day) => ({ count: isOff(13, day) ? 0 : 60 }));
  assert.equal(since(back), 20, "it began on the first day back");
});

test("a command has to move by something you'd notice", () => {
  const from = (one: number, other: number) => month((day) => ({ value: (day < LATELY ? one : other) * wave(day) }));
  assert.equal(says(from(40, 80), RUNS), "same");
  assert.equal(since(from(40_000, 60_000), RUNS), LATELY);
});

test("what only goes up and down is next to never a line, however wildly", () => {
  let seed = 7;
  const random = () => (seed = (seed * 48271) % 2147483647) / 2147483647;
  const noise = (wide: number) => month(() => ({ value: 3000 * Math.exp(wide * (random() + random() + random() - 1.5)) }));
  const lines = (wide: number) => Array.from({ length: 60 }, () => says(noise(wide))).filter((it) => typeof it !== "string").length;
  assert.equal(lines(0.2), 0);
  for (const wide of [0.5, 1]) assert.ok(lines(wide) < 2, `${lines(wide)} of 60`);
});

const children = ({ data }: Rendered): any[] => data.children ?? [data];
const texts = (page: Rendered): string[] => children(page).flatMap(({ text, title }) => text ?? title ?? []);
const under = (page: Rendered, title: string): any[] | undefined => {
  const all = children(page);
  const at = all.findIndex(({ text }) => text === title);
  return at < 0 ? undefined : all[at + 1]?.rows;
};
const part = (page: Rendered, view: string) => children(page).find((it) => it.view === view);
const picks = (page: Rendered, label: string) => children(page).find((it) => it.label === label);
const labels = (pick: any) => pick.choices.map(({ label }: any) => label);
const titles = (rows: any[] | undefined) => rows?.map(({ title }) => title);

const saysWhatFails = (page: Rendered) => {
  const failing = under(page, "Commands that fail most")!;
  assert.deepEqual(failing.map(({ title, detail }) => [title, detail]), [["npm test", "website"], ["cargo test", "calc"]]);
  const [bad, runs] = failing[1].says.match(/[\d,]+/g).map((it: string) => Number(it.replace(",", "")));
  assert.equal(bad / runs, 3 / 28);
};

const saysWhatWasBlocked = (page: Rendered) => {
  const [, blocked, all, share] = texts(page).join(" ").match(/([\d,]+) of ([\d,]+) turns, ([\d.]+)%/)!.map((it) => Number(it.replace(",", ""))) as [number, number, number, number];
  assert.ok(Math.abs((100 * blocked) / all - share) < 0.1, `${blocked} of ${all}`);
  const kinds = children(page).find((_, at) => children(page)[at - 2]?.text === "Blocked by safeguards").rows;
  assert.deepEqual(titles(kinds), ["Cybersecurity", "Biology"]);
  assert.match(kinds[0].detail, /^claude-opus-5-5, gpt-6.3-astra: \d+ stopped, \d+ went on with another model$/);
  assert.match(kinds[1].detail, /^claude-haiku-5-5: \d+ went on without a helper$/);
  assert.equal(sum(kinds.map(({ says }: any) => parseInt(says))), blocked);
  const threads = under(page, "Threads blocked most")!;
  assert.ok(threads.length > 1 && threads.every(({ thread, title }) => thread && title !== "A thread"));
};

const saysWhatCostMost = (page: Rendered) => {
  const costly = under(page, "Threads that cost most")!;
  const cost = costly.map(({ says }) => Number(says.replace(/[$,]/g, "")));
  assert.ok(cost.length === 4 && cost.every((it, at) => it > 0 && it <= (cost[at - 1] ?? Infinity)), cost.join());
  assert.ok(costly.every(({ thread, open, title }) => thread && !open && title !== "A thread"));
};

test("the page says what got slower, where time goes and which models worked, in few requests", async () => {
  const page = await render.page(at("calculator"));
  const changes = under(page, "What changed")!;
  assert.deepEqual(titles(changes)!.toSorted(), ["cargo clippy takes longer", "claude-opus-5-5 got slower"], "failed and stopped runs don't count");
  for (const { detail, trend, open } of changes) {
    assert.match(detail, /^\S+( s)? to \S+( s)? .*, since about \w+ \d+$/);
    assert.equal(trend.length, DAYS);
    assert.ok(open);
  }
  const headings = ["What changed", "Projects", "Where the time goes", "Commands that fail most", "Threads that cost most", "Models on your work", "Blocked by safeguards", "Threads blocked most"];
  assert.deepEqual(texts(page).filter((text) => !text.includes(".")), headings);
  const { shares } = part(page, "shares");
  assert.ok(shares.length <= 8 && shares.at(-1).label === "Everything else");
  const { rows } = part(page, "table");
  assert.deepEqual(rows.map(([model]: string[]) => model), ["claude-opus-5-5", "gpt-6.3-astra", "claude-haiku-5-5"], "nobody else's work");
  const cost = (model: string) => rows.find(([its]: string[]) => its === model).at(-1);
  assert.equal(cost("gpt-6.3-astra"), "–", "nobody said what it cost");
  const opus = Number(cost("claude-opus-5-5").replace(/[$,]/g, ""));
  assert.ok(Math.abs(opus - DAYS * 14 * 0.4) < SOMETIMES * 14 * 0.4, `$${opus}: what a turn cost is on the turn too, and counts once`);
  assert.ok(page.requests.length <= 15, `${page.requests.length} requests, of 20 at most`);
  assert.ok(page.requests.every((url) => paramsOf(url).get("query")!.startsWith('(user.id:"1" OR tags[user.id,string]:"1")')));
  saysWhatFails(page);
  saysWhatWasBlocked(page);
  saysWhatCostMost(page);
});

test("a change opens the threads where it shows most, from the day it began", async () => {
  const page = await render.page(at("search"));
  for (const { title } of under(page, "What changed")!) {
    const opened = await page.open(title);
    const [its, threads] = children(opened).filter(({ view }) => view === "rows").map(({ rows }) => rows);
    assert.deepEqual([its[0].title, its[0].open, opened.data.up], [title, undefined, { range: "month" }]);
    assert.ok(threads.length > 1 && threads.every(({ thread, open, title }: any) => thread && !open && title !== "A thread"));
    const most = threads.map(({ detail }: any) => parseFloat(detail) * (detail.includes(" min") ? 60 : 1));
    assert.ok(most[0] >= most.at(-1), most.join());
    assert.ok(Date.parse(`${paramsOf(opened.requests[0]!).get("start")}Z`) > now - 16 * DAY);
  }
});

const muchOf = (url: string): MockResponse => {
  const params = paramsOf(url);
  const what = (field: string, at: number) => (isAFunction(field) ? 1000 + at : `${field} ${at}`);
  const count = (length: number) => Array.from({ length }, (_, at) => at);
  const fields = params.getAll("field");
  if (fields.length) return { json: { data: count(100).map((at) => Object.fromEntries(fields.map((field) => [field, what(field, at)]))) } };
  const today = Math.floor(now / DAY) * DAY;
  const values = (axis: string) => count(30).map((ago) => ({ timestamp: today - (29 - ago) * DAY, value: 29 - ago > 7 || axis.includes("tokens") ? 20_000 : 40_000 }));
  const groupBy = (at: number) => params.getAll("groupBy").map((key) => ({ key, value: what(key, at) }));
  const timeSeries = count(10).flatMap((at) => params.getAll("yAxis").map((yAxis) => ({ yAxis, groupBy: groupBy(at), meta: { dataScanned: "full" }, values: values(yAxis) })));
  return { json: { timeSeries } };
};

test("it fits in its steps and requests however much there is", async () => {
  const page = await render.page({ account: { ...at("calculator").account, responses: muchOf } });
  assert.equal(under(page, "What changed")!.length, 3);
  assert.ok(page.requests.length <= 15, `${page.requests.length} requests, of 20 at most`);
});

test("three months are a sample, and never say what changed", async () => {
  const page = await (await render.page(at("search"))).pick("Time", "Last 3 months");
  const range = picks(page, "Time");
  assert.deepEqual(range.chosen, { range: "sample" });
  assert.match(range.detail, /sample/);
  assert.ok(!texts(page).includes("What changed") && !page.requests.some((url) => paramsOf(url).get("yAxis")));
  assert.equal(picks(await render.page(at("ios-app")), "Time"), undefined, "nothing older, so no choice");
});

test("a project is picked on top or in the list, and is all the page is about", async () => {
  const page = await render.page(at("website"));
  assert.deepEqual(labels(picks(page, "Project")), ["All projects", "calc", "website"]);
  assert.deepEqual(children(page).slice(0, 2).map(({ view }) => view), ["pick", "pick"], "so meh puts them beside the title");
  const listed = under(page, "Projects")!;
  assert.deepEqual(titles(listed)!.toSorted(), ["calc", "website"]);
  for (const { detail, says } of listed) assert.ok(/^[\d,]+ turns, \d+ \w+$/.test(detail) && says.startsWith("$"), `${detail} ${says}`);

  const its = await page.pick("Project", "website");
  assert.deepEqual(listed.find(({ title }) => title === "website").open, picks(page, "Project").choices[2].value);
  assert.deepEqual(picks(its, "Project").chosen, { range: "month", project: "website" });
  assert.equal(labels(picks(its, "Project")).length, 3, "the others can still be picked");
  assert.deepEqual(picks(its, "Time").choices.map(({ value }: any) => value.project), ["website", "website"]);
  assert.equal(under(its, "Projects"), undefined);
  const about = its.requests.map(paramsOf).filter((params) => !params.getAll("field").includes("meh.project") && params.get("query")!.includes("has:gen_ai.response.model"));
  assert.ok(about.filter((params) => !params.get("query")!.includes('meh.project:"website"')).length <= 1, "only whether there's a sample is asked of all");
  const shares = part(its, "shares").shares.map(({ label }: any) => label);
  assert.ok(shares.includes("npm test") && !shares.includes("cargo clippy"), shares.join());

  const calc = await page.open("calc");
  assert.equal(under(calc, "Commands that fail most")![0].detail, undefined);
  assert.ok(!calc.row("cargo clippy takes longer").text.includes(" in calc"));
  const opened = await calc.open("cargo clippy takes longer");
  assert.deepEqual(opened.data.up, { range: "month", project: "calc" });
  assert.ok(!titles(under(opened, "Slowest in"))!.includes("A thread"), "also one that worked in two projects");
});

test("a model that takes longer to start is a line of its own", async () => {
  const page = await render.page(at("ios-app"));
  assert.match(page.row("claude-haiku-5-5 takes longer to start").data.rows[0].detail, /^\d+ ms to \S+ m?s until it starts to answer, since about /);
});

test("what was only read in part isn't compared, and the rest is", async () => {
  const says = async (slug: string, isPartly: (query: string) => boolean) => {
    const page = await render.page(at(slug, isPartly));
    return { lines: titles(under(page, "What changed")), isAll: !texts(page).includes("Couldn't compare everything.") };
  };
  const ofModels = (query: string) => query.includes("gen_ai.operation.name:chat");
  assert.deepEqual(await says("search", ofModels), { lines: ["cargo clippy takes longer"], isAll: false });
  assert.deepEqual(await says("search", () => true), { lines: undefined, isAll: false });
});

test("each state says what it is", async () => {
  assert.ok(texts(await render.page(at("warehouse"))).includes("No clear change in the last 7 days."));
  const emails = await render.page(at("emails"));
  assert.ok(texts(emails).includes("Too little to compare yet."));
  assert.equal(under(emails, "Blocked by safeguards"), undefined, "nothing was, so it says nothing");
  assert.equal((await render.page(at("landing-page"))).text, "Nothing yet\nIt counts threads sent since you signed in.", "a test and a colleague's work don't count");
  await assert.rejects(render.page(at("gateway")), /Sentry had too many questions at once. Wait a minute/);
  await assert.rejects(render.page(at("payments")), /us.sentry.io answered 503/);
  assert.equal((await render.page(at("not-there"))).text, "Nothing to show\nYour sign-in can't see acme/not-there");
  const { account } = at("calculator");
  for (const draws of [render.page, render.settings]) {
    const odd = await draws({ account: { ...account, responses: () => ({ json: {} }) } });
    assert.match(odd.text, /Sentry answered with something meh doesn't know/);
  }
  const refused = await render.settings({ account: { responses: () => ({ status: 403 }) } });
  assert.equal(refused.text, "Your sign-in can't see your organizations. Sign out and in again.");
});

test("it asks nothing until it knows whose work to show", async () => {
  const sends_to = sendsTo("calculator");
  const states = [
    ["Not signed in", { signed_in: false, sends_to }],
    ["Your threads don't go to Sentry", { user_id: "1" }],
    ["Sign in again", { sends_to }],
  ] as const;
  for (const [title, account] of states) {
    const { data, requests } = await render.page({ account });
    assert.deepEqual([data.view, data.title, requests.length], ["nothing", title, 0]);
  }
});

type Organization = { region: string; projects?: Json; teams?: Json; status?: number };
const team = (slug: string, isMember: boolean, access: string[] = []) => ({ slug, isMember, access });
const ORGANIZATIONS: Record<string, Organization> = {
  acme: { region: "us", projects: [{ id: "7", slug: "website" }, { id: "8", slug: "worker" }], teams: [team("platform", true, ["project:read"]), team("theirs", false, ["project:read"]), team("run-by-me", false, ["project:read", "project:write"])] },
  berlin: { region: "de", projects: [{ id: "7", slug: "api" }], teams: [team("api", true)] },
  closed: { region: "us", status: 401 },
  empty: { region: "us", projects: [], teams: [team("theirs", false)] },
  "a/b": { region: "us", status: 503 },
};
const answers = (made: MockResponse = {}) => (url: string): MockResponse | undefined => {
  if (url === "https://sentry.io/api/0/organizations/") return { json: Object.entries(ORGANIZATIONS).map(([slug, { region }]) => ({ slug, links: { regionUrl: `https://${region}.sentry.io` } })) };
  if (url === "https://de.sentry.io/api/0/teams/berlin/api/projects/") return made;
  if (url.endsWith("/keys/?status=active")) return { json: [{ dsn: { public: `https://key@o1.ingest.${new RegExp("//([^.]+)").exec(url)![1]}.sentry.io/7` } }] };
  for (const [slug, { region, projects, teams, status }] of Object.entries(ORGANIZATIONS)) {
    const its = `https://${region}.sentry.io/api/0/organizations/${encodeURIComponent(slug)}`;
    if (url === `${its}/projects/?collapse=latestDeploys&collapse=unusedFeatures`) return { status, json: projects };
    if (url === `${its}/teams/?detailed=0`) return { status, json: teams };
  }
  return undefined;
};
const WEBSITE = { region: US, organization: "acme", project: "7", slug: "website" };
const PROJECT = "Project for your threads";
const NEW = "New project for threads";
const WHO_READS = "Best one just for this. Whoever can open it can read your threads.";
const quiet = (page: Rendered) => children(page).filter(({ view }) => view === "quiet").map(({ text }) => text);
const set = (label?: string, value: Json = WEBSITE) => render.settings({ account: { responses: answers(), ...(label && { sends_to: { label, value } }) } });

test("the settings ask for a project and say where its DSN is", async () => {
  const start = await set();
  assert.equal(picks(start, "Organization").chosen, "acme");
  assert.deepEqual([labels(picks(start, PROJECT)), picks(start, PROJECT).chosen], [["website", "worker"], undefined]);
  const picked = await start.pick(PROJECT, "website");
  const url = "https://us.sentry.io/api/0/projects/acme/7/keys/?status=active";
  assert.deepEqual(picked.effects.sends_threads_to, [{ url, pointer: "/0/dsn/public", label: "acme/website", value: WEBSITE }]);
  assert.deepEqual(picks(picked, PROJECT).chosen, WEBSITE);
  assert.deepEqual((await picked.pick(PROJECT, "Off")).effects.sends_threads_to, [null]);
});

test("the settings show the project you picked wherever you look", async () => {
  const here = await set("acme/website");
  assert.deepEqual([labels(picks(here, PROJECT)), picks(here, PROJECT).chosen], [["website", "worker"], WEBSITE]);
  const states: [string, string[], string[]][] = [
    ["berlin", ["acme/website", "api"], []],
    ["closed", ["acme/website"], ["Your sign-in can't see closed's projects."]],
    ["empty", ["acme/website"], ["empty has no projects yet."]],
  ];
  for (const [organization, all, says] of states) {
    const there = await here.pick("Organization", organization);
    assert.deepEqual([labels(picks(there, PROJECT)), quiet(there), picks(there, PROJECT).chosen], [all, says, WEBSITE]);
    assert.deepEqual(quiet(await (await set()).pick("Organization", organization)), says);
  }
  const renamed = await set("acme/old-name", { ...WEBSITE, slug: "old-name" });
  assert.deepEqual([labels(picks(renamed, PROJECT)), picks(renamed, PROJECT).chosen], [["website", "worker"], WEBSITE]);
  const failed = await here.pick("Organization", "a/b");
  assert.deepEqual([labels(picks(failed, PROJECT)), quiet(failed)], [["acme/website"], ["Couldn't load a/b's projects. us.sentry.io answered 503."]]);
  assert.deepEqual((await failed.click("Try again")).data, failed.data);
  await assert.rejects(here.click("Try again"), /no button/);
});

test("the settings say where threads still go once the sign-in expired", async () => {
  assert.equal((await render.settings({ account: { signed_in: false } })).text, "Sign in to choose where your threads are sent.");
  const expired = await render.settings({ account: { signed_in: false, sends_to: { label: "acme/website", value: WEBSITE } } });
  assert.equal(expired.text, "Your threads still go to acme/website. Sign in to change that.");
});

test("the settings offer a new project, and say who can read it until one is picked", async () => {
  const start = await set();
  for (const organization of ["acme", "empty"]) {
    const { create, detail } = picks(await start.pick("Organization", organization), PROJECT);
    assert.deepEqual([create, detail], [{ label: NEW, value: { creates_in: organization } }, WHO_READS]);
  }
  const picked = await set("acme/website");
  assert.ok(picks(picked, PROJECT).create && !picks(picked, PROJECT).detail);
  const closed = await picked.pick("Organization", "closed");
  assert.equal(picks(closed, PROJECT).create, undefined, "nobody knows what's there");
});

test("the settings list the teams you can create in, and pick the only one", async () => {
  const several = await (await set()).pick(PROJECT, NEW);
  assert.deepEqual([picks(several, PROJECT).chosen, picks(several, PROJECT).detail], [{ creates_in: "acme" }, WHO_READS]);
  assert.deepEqual([labels(picks(several, "Team")), picks(several, "Team").chosen], [["platform", "run-by-me"], undefined]);
  assert.equal(part(several, "buttons"), undefined);
  const picked = await several.pick("Team", "run-by-me");
  assert.deepEqual(picks(picked, "Team").chosen, { creates_in: "acme", team: "run-by-me" });
  assert.equal(part(picked, "buttons").buttons[0].ask.initial, "meh-thread-transcripts");
  const none = await (await (await set()).pick("Organization", "empty")).pick(PROJECT, NEW);
  assert.deepEqual([picks(none, "Team"), part(none, "buttons"), quiet(none)], [undefined, undefined, ["No team in empty lets you create projects."]]);
});

const inBerlin = async (made: MockResponse) => {
  const start = await render.settings({ account: { responses: answers(made) } });
  return (await start.pick("Organization", "berlin")).pick(PROJECT, NEW);
};

test("threads go to the very project it made", async () => {
  const its = await inBerlin({ status: 201, json: { id: "42", slug: "uber-threads-2", name: "Über threads" } });
  const { effects } = await its.click("Create", { typed: "Über threads" });
  const body = { name: "Über threads", slug: "uber-threads", platform: "other", default_rules: false };
  assert.deepEqual(effects.posted, [{ url: "https://de.sentry.io/api/0/teams/berlin/api/projects/", body }]);
  const value = { region: "https://de.sentry.io", organization: "berlin", project: "42", slug: "uber-threads-2" };
  const url = "https://de.sentry.io/api/0/projects/berlin/42/keys/?status=active";
  assert.deepEqual(effects.sends_threads_to, [{ url, pointer: "/0/dsn/public", label: "berlin/uber-threads-2", value }]);
});

test("it picks nothing it didn't make, and says why", async () => {
  const disabled = "Your organization has disabled this feature for members.";
  const states: [MockResponse, RegExp][] = [
    [{ status: 409, json: { detail: "A project with this slug already exists." } }, /berlin already has a project called threads. Choose another name/],
    [{ status: 403, json: { detail: disabled } }, /disabled this feature for members. Create it in Sentry, then pick it here/],
    [{ status: 400, json: { name: ['The name "threads" is reserved.'] } }, /The name "threads" is reserved/],
    [{ status: 404 }, /de.sentry.io answered 404/],
    [{ status: 504 }, /de.sentry.io answered 504/],
  ];
  for (const [answer, why] of states) await assert.rejects((await inBerlin(answer)).click("Create", { typed: "threads" }), why);
  const its = await inBerlin({ status: 201 });
  await assert.rejects(its.click("Create", { typed: "123" }), /needs a letter/);
  await assert.rejects(its.click("Create", { typed: "a".repeat(51) }), /50 characters/);
});

const tracesData = (rendered: Rendered) => rendered.data.data as TracesData;

test("traces shows signed-out empty state and requires neither sends_to nor user_id", async () => {
  const signedOut = await render.page({ page: "traces", account: { signed_in: false } });
  const outData = tracesData(signedOut);
  assert.equal(outData.mode, "empty");
  assert.equal(outData.reason, "signed_out");
  assert.equal(signedOut.requests.length, 0);

  const signedIn = await render.page({
    page: "traces",
    account: {
      signed_in: true,
      responses: makeTracesResponder({
        spans: [
          { at: recentAt(6), n: 1200, is_transaction: 1, transaction: "GET /health", "span.op": "http.server", "span.status": "ok", "span.duration": 18 },
        ],
      }),
    },
  });
  const data = tracesData(signedIn);
  assert.equal(data.mode, "overview");
  assert.equal(data.header.org, "acme");
  assert.equal(data.rows[0]?.item, "GET /health");
  assert.equal(data.summary.count, 1200);
});

test("traces duck-types routes, mcp, agents, and web with tabs only when multiple kinds exist", async () => {
  const multi = await render.page({
    page: "traces",
    account: {
      responses: makeTracesResponder({
        spans: [
          { at: recentAt(10), n: 500, is_transaction: 1, transaction: "POST /api/search", "span.op": "http.server", "span.status": "ok", "span.duration": 200 },
          { at: recentAt(10), n: 300, is_transaction: 1, transaction: "/checkout", "span.op": "pageload", "span.status": "ok", "span.duration": 900 },
          { at: recentAt(10), n: 400, is_transaction: 0, "span.op": "mcp.server", "mcp.tool.name": "search_issues", "span.status": "ok", "span.duration": 310 },
          { at: recentAt(10), n: 80, is_transaction: 0, "gen_ai.operation.name": "invoke_agent", "gen_ai.agent.name": "triage-agent", "span.status": "ok", "span.duration": 14_000, "gen_ai.usage.input_tokens": 30_000, "gen_ai.usage.output_tokens": 5_000, "gen_ai.cost.total_tokens": 0.3 },
        ],
      }),
    },
  });
  const multiData = tracesData(multi);
  assert.equal(multiData.mode, "overview");
  assert.deepEqual(multiData.kinds.map((k) => k.id), ["routes", "mcp", "agents", "web"]);
  assert.equal(multiData.activeKind, "routes");

  const webOnly = await render.page({
    page: "traces",
    account: {
      responses: makeTracesResponder({
        spans: [
          { at: recentAt(10), n: 100, is_transaction: 1, transaction: "/home", "span.op": "pageload", "span.status": "ok", "span.duration": 400 },
        ],
      }),
    },
  });
  const webData = tracesData(webOnly);
  assert.equal(webData.mode, "overview");
  assert.deepEqual(webData.kinds.map((k) => k.id), ["web"]);
  assert.equal(webData.activeKind, "web");

  const empty7d = await render.page({
    page: "traces",
    account: { responses: makeTracesResponder({ spans: [] }) },
    at: { range: "7d" },
  });
  const empty7dData = tracesData(empty7d);
  assert.equal(empty7dData.mode, "empty");
  assert.equal(empty7dData.reason, "no_spans");
  assert.equal(empty7dData.canTry30d, true);

  const empty30d = await render.page({
    page: "traces",
    account: { responses: makeTracesResponder({ spans: [] }) },
    at: { range: "30d" },
  });
  const empty30dData = tracesData(empty30d);
  assert.equal(empty30dData.mode, "empty");
  assert.equal(empty30dData.canTry30d, false);
});

test("traces caches 62, 63, and 105 projects cleanly within SQLite batch and bind limits", async () => {
  for (const count of [62, 63, 105]) {
    const testDb = await db.open();
    const projects = Array.from({ length: count }, (_, i) => ({
      id: String(1000 + i),
      slug: `svc-${String(i).padStart(3, "0")}`,
      name: `Service ${i}`,
      platform: "rust",
    }));
    const fixture: TraceFixture = {
      projects: { acme: projects },
      envs: { "acme/svc-000": ["prod"] },
      spans: [
        { at: recentAt(4), n: 50, project: "1000", is_transaction: 1, transaction: "GET /ping", "span.op": "http.server", "span.status": "ok", "span.duration": 15 },
      ],
    };
    const cold = await render.page({ page: "traces", db: testDb, account: { responses: makeTracesResponder(fixture) } });
    const coldData = tracesData(cold);
    assert.equal(coldData.mode, "overview");
    assert.equal(coldData.header.projects.length, count);

    const warm = await render.page({ page: "traces", db: testDb, account: { responses: makeTracesResponder(fixture) } });
    assert.equal(warm.requests.length, 0, `warm render for ${count} projects must make 0 HTTP requests`);
    const warmData = tracesData(warm);
    assert.equal(warmData.mode, "overview");
    assert.equal(warmData.header.projects.length, count);
  }
});

test("traces computes exact percentiles without grouping by span.status", async () => {
  const spans: Span[] = [
    { at: recentAt(6), n: 999, is_transaction: 1, transaction: "POST /api/pay", "span.op": "http.server", "span.status": "ok", "span.duration": 100, trace: "t-ok" },
    { at: recentAt(5), n: 1, is_transaction: 1, transaction: "POST /api/pay", "span.op": "http.server", "span.status": "internal_error", "span.duration": 10_000, trace: "t-err" },
  ];

  const ov = await render.page({ page: "traces", account: { responses: makeTracesResponder({ spans }) } });
  const ovData = tracesData(ov);
  assert.equal(ovData.mode, "overview");
  assert.equal(ovData.summary.count, 1000);
  assert.equal(ovData.summary.p50, 100);
  assert.equal(ovData.summary.p95, 100);
  assert.equal(ovData.summary.errorCount, 1);
  assert.equal(ovData.rows[0]?.p50, 100);
  assert.equal(ovData.rows[0]?.p95, 100);
  assert.equal(ovData.rows[0]?.errorRate, 0.001);
  for (const url of ov.requests.filter((u) => u.includes("/events/"))) {
    const fields = paramsOf(url).getAll("field");
    assert.ok(!(fields.includes("span.status") && fields.includes("p95(span.duration)")), `overview query grouped percentiles by span.status: ${url}`);
  }

  const dt = await render.page({
    page: "traces",
    account: { responses: makeTracesResponder({ spans }) },
    at: { view: "detail", org: "acme", project: "101", range: "7d", kind: "routes", item: "POST /api/pay", op: "http.server" },
  });
  const dtData = tracesData(dt);
  assert.equal(dtData.mode, "detail");
  assert.equal(dtData.stats.count, 1000);
  assert.equal(dtData.stats.p50, 100);
  assert.equal(dtData.stats.p95, 100);
  assert.equal(dtData.stats.p99, 100);
  assert.equal(dtData.stats.errorCount, 1);
});

test("traces counts only invoke_agent runs, uses gen_ai.cost.total_tokens, and keeps raw exemplars aggregate-free", async () => {
  const spans: Span[] = [
    {
      at: recentAt(4), n: 1, is_transaction: 0, "gen_ai.operation.name": "invoke_agent", "gen_ai.agent.name": "triage-agent",
      "span.status": "ok", "span.duration": 14_000, "gen_ai.usage.input_tokens": 50_000, "gen_ai.usage.output_tokens": 4_000,
      "gen_ai.cost.total_tokens": 0.45, "meh.cost_usd": 999, trace: "ag-trace-1", "span.description": "triage-agent",
    },
    {
      at: recentAt(4), n: 10, is_transaction: 0, "gen_ai.operation.name": "chat", "gen_ai.agent.name": "triage-agent",
      "gen_ai.response.model": "claude-sonnet-5-5", "span.status": "ok", "span.duration": 800, trace: "ag-trace-1",
    },
    {
      at: recentAt(4), n: 3, is_transaction: 0, "gen_ai.operation.name": "execute_tool", "gen_ai.agent.name": "triage-agent",
      "gen_ai.tool.name": "search_docs", "span.status": "ok", "span.duration": 300, trace: "ag-trace-1",
    },
  ];

  const ov = await render.page({ page: "traces", account: { responses: makeTracesResponder({ spans }) } });
  const ovData = tracesData(ov);
  assert.equal(ovData.mode, "overview");
  assert.deepEqual(ovData.kinds.map((k) => k.id), ["agents"]);
  assert.equal(ovData.rows[0]?.item, "triage-agent");
  assert.equal(ovData.rows[0]?.count, 1, "child chat spans must not inflate invoke_agent run count");
  assert.equal(ovData.rows[0]?.totalCost, 0.45);
  assert.equal(ovData.rows[0]?.avgCost, 0.45);
  assert.equal(ovData.summary.totalCost, 0.45);

  const dt = await render.page({
    page: "traces",
    account: { responses: makeTracesResponder({ spans }) },
    at: { view: "detail", org: "acme", project: "101", range: "7d", kind: "agents", item: "triage-agent", op: "gen_ai.invoke_agent" },
  });
  const dtData = tracesData(dt);
  assert.equal(dtData.mode, "detail");
  assert.equal(dtData.stats.count, 1);
  assert.equal(dtData.stats.avgCost, 0.45);
  assert.equal(dtData.childRows.some((r) => r["gen_ai.operation.name"] === "invoke_agent"), false);
  assert.equal(dtData.childRows.find((r) => r["gen_ai.operation.name"] === "chat")?.["count()"], 10);
  assert.equal(dtData.childRows.find((r) => r["gen_ai.operation.name"] === "execute_tool")?.["count()"], 3);

  for (const url of [...ov.requests, ...dt.requests]) {
    assert.ok(!url.includes("meh.cost_usd"), `must not query meh.cost_usd: ${url}`);
    if (url.includes("/events/")) {
      const fields = paramsOf(url).getAll("field");
      if (fields.includes("trace")) {
        assert.ok(fields.every((f) => !isAFunction(f)), `raw exemplar query must not mix aggregates: ${fields.join(",")}`);
      }
    }
  }

  const stdSpans: Span[] = [
    {
      at: recentAt(3), n: 1, is_transaction: 0, "gen_ai.operation.name": "invoke_agent", "gen_ai.agent.name": "std-agent",
      "span.status": "ok", "span.duration": 9_000, trace: "std-trace-1",
    },
    {
      at: recentAt(3), n: 1, is_transaction: 0, "gen_ai.operation.name": "chat", "gen_ai.agent.name": "std-agent",
      "gen_ai.response.model": "claude-sonnet-5-5", "span.status": "ok", "span.duration": 4_000,
      "gen_ai.usage.input_tokens": 50_000, "gen_ai.usage.output_tokens": 4_000, "gen_ai.cost.total_tokens": 0.45, trace: "std-trace-1",
    },
  ];
  const stdOv = tracesData(await render.page({ page: "traces", account: { responses: makeTracesResponder({ spans: stdSpans }) } }));
  assert.equal(stdOv.mode, "overview");
  assert.equal(stdOv.rows[0]?.count, 1);
  assert.equal(stdOv.rows[0]?.avgTokens, 54_000);
  assert.equal(stdOv.rows[0]?.totalCost, 0.45);
  assert.equal(stdOv.rows[0]?.avgCost, 0.45);
  assert.equal(stdOv.summary.totalCost, 0.45);

  const stdDt = tracesData(await render.page({
    page: "traces",
    account: { responses: makeTracesResponder({ spans: stdSpans }) },
    at: { view: "detail", org: "acme", project: "101", range: "7d", kind: "agents", item: "std-agent", op: "gen_ai.invoke_agent" },
  }));
  assert.equal(stdDt.mode, "detail");
  assert.equal(stdDt.stats.count, 1);
  assert.equal(stdDt.stats.avgTokens, 54_000);
  assert.equal(stdDt.stats.avgCost, 0.45);

  const distinctMixed: Span[] = [
    { at: recentAt(3), n: 1, is_transaction: 0, "gen_ai.operation.name": "invoke_agent", "gen_ai.agent.name": "agent-a", "span.status": "ok", "span.duration": 5_000, "gen_ai.cost.total_tokens": 0.2, trace: "mix-a" },
    { at: recentAt(3), n: 1, is_transaction: 0, "gen_ai.operation.name": "invoke_agent", "gen_ai.agent.name": "agent-b", "span.status": "ok", "span.duration": 6_000, trace: "mix-b" },
    { at: recentAt(3), n: 1, is_transaction: 0, "gen_ai.operation.name": "chat", "gen_ai.agent.name": "agent-b", "span.status": "ok", "span.duration": 3_000, "gen_ai.cost.total_tokens": 0.45, trace: "mix-b" },
  ];
  const distinctOv = tracesData(await render.page({ page: "traces", account: { responses: makeTracesResponder({ spans: distinctMixed }) } }));
  assert.equal(distinctOv.mode, "overview");
  assert.equal(distinctOv.rows.find((r) => r.item === "agent-a")?.totalCost, 0.2);
  assert.equal(distinctOv.rows.find((r) => r.item === "agent-b")?.totalCost, 0.45);
  assert.ok(Math.abs((distinctOv.summary.totalCost ?? 0) - 0.65) < 1e-9, `expected exact totalCost 0.65, got ${distinctOv.summary.totalCost}`);

  const sameAgentMixed: Span[] = [
    { at: recentAt(3), n: 1, is_transaction: 0, "gen_ai.operation.name": "invoke_agent", "gen_ai.agent.name": "agent-mix", "span.status": "ok", "span.duration": 5_000, "gen_ai.cost.total_tokens": 0.2, trace: "same-1" },
    { at: recentAt(2), n: 1, is_transaction: 0, "gen_ai.operation.name": "invoke_agent", "gen_ai.agent.name": "agent-mix", "span.status": "ok", "span.duration": 5_000, trace: "same-2" },
    { at: recentAt(2), n: 1, is_transaction: 0, "gen_ai.operation.name": "chat", "gen_ai.agent.name": "agent-mix", "span.status": "ok", "span.duration": 2_000, "gen_ai.cost.total_tokens": 0.45, trace: "same-2" },
  ];
  const sameOv = tracesData(await render.page({ page: "traces", account: { responses: makeTracesResponder({ spans: sameAgentMixed }) } }));
  assert.equal(sameOv.mode, "overview");
  assert.equal(sameOv.rows[0]?.totalCost, null, "mixed conventions on one agent must not show an undercounted total");
  assert.equal(sameOv.rows[0]?.avgCost, null);
  assert.equal(sameOv.summary.totalCost, null);

  const sameDt = tracesData(await render.page({
    page: "traces",
    account: { responses: makeTracesResponder({ spans: sameAgentMixed }) },
    at: { view: "detail", org: "acme", project: "101", range: "7d", kind: "agents", item: "agent-mix", op: "gen_ai.invoke_agent" },
  }));
  assert.equal(sameDt.mode, "detail");
  assert.equal(sameDt.stats.avgCost, null);

  const manyChildOnly: Span[] = [
    ...Array.from({ length: 100 }, (_, i) => ([
      { at: recentAt(3), n: 1, is_transaction: 0, "gen_ai.operation.name": "invoke_agent", "gen_ai.agent.name": `ag-${String(i).padStart(3, "0")}`, "span.status": "ok", "span.duration": 5_000 + i, trace: `m-${i}` },
      { at: recentAt(3), n: 1, is_transaction: 0, "gen_ai.operation.name": "chat", "gen_ai.agent.name": `ag-${String(i).padStart(3, "0")}`, "span.status": "ok", "span.duration": 1_000, "gen_ai.cost.total_tokens": 1, trace: `m-${i}` },
    ])).flat(),
    { at: recentAt(3), n: 1, is_transaction: 0, "gen_ai.operation.name": "invoke_agent", "gen_ai.agent.name": "ag-100", "span.status": "ok", "span.duration": 100, trace: "m-100" },
    { at: recentAt(3), n: 1, is_transaction: 0, "gen_ai.operation.name": "chat", "gen_ai.agent.name": "ag-100", "span.status": "ok", "span.duration": 50, "gen_ai.cost.total_tokens": 100, trace: "m-100" },
  ];
  const manyChildOv = tracesData(await render.page({ page: "traces", account: { responses: makeTracesResponder({ spans: manyChildOnly }) } }));
  assert.equal(manyChildOv.mode, "overview");
  assert.equal(manyChildOv.rows.length, 100);
  assert.equal(manyChildOv.summary.isPartial, true);
  assert.equal(manyChildOv.summary.totalCost, 200, "101 child-only agents must report exact ungrouped $200 total, not top-100 $100");

  const manyMixed: Span[] = [
    ...manyChildOnly,
    { at: recentAt(3), n: 1, is_transaction: 0, "gen_ai.operation.name": "invoke_agent", "gen_ai.agent.name": "ag-101", "span.status": "ok", "span.duration": 50, "gen_ai.cost.total_tokens": 5, trace: "m-101" },
  ];
  const manyMixedOv = tracesData(await render.page({ page: "traces", account: { responses: makeTracesResponder({ spans: manyMixed }) } }));
  assert.equal(manyMixedOv.mode, "overview");
  assert.equal(manyMixedOv.summary.isPartial, true);
  assert.equal(manyMixedOv.summary.totalCost, null, "100+ agents with both invocation and child costs must report null instead of partial sum");

  const truncChatMixed: Span[] = [
    { at: recentAt(4), n: 5, is_transaction: 0, "gen_ai.operation.name": "invoke_agent", "gen_ai.agent.name": "agent-inv-outside-chat", "span.status": "ok", "span.duration": 400, "gen_ai.cost.total_tokens": 0.04, "gen_ai.usage.input_tokens": 80, "gen_ai.usage.output_tokens": 20 },
    { at: recentAt(4), n: 1, is_transaction: 0, "gen_ai.operation.name": "chat", "gen_ai.agent.name": "agent-inv-outside-chat", "span.status": "ok", "span.duration": 100, "gen_ai.cost.total_tokens": 0.45, "gen_ai.usage.input_tokens": 5000, "gen_ai.usage.output_tokens": 500 },
    ...Array.from({ length: 100 }, (_, i) => ({
      at: recentAt(4),
      n: 2,
      is_transaction: 0,
      "gen_ai.operation.name": "chat",
      "gen_ai.agent.name": `chat-only-${String(i).padStart(3, "0")}`,
      "span.status": "ok",
      "span.duration": 120,
      "gen_ai.cost.total_tokens": 0.1,
      "gen_ai.usage.input_tokens": 100,
      "gen_ai.usage.output_tokens": 20,
    })),
  ];
  const truncChatOv = tracesData(await render.page({ page: "traces", account: { responses: makeTracesResponder({ spans: truncChatMixed }) } }));
  assert.equal(truncChatOv.mode, "overview");
  const outsideRow = truncChatOv.rows.find((r) => r.item === "agent-inv-outside-chat");
  assert.equal(outsideRow?.totalCost, null);
  assert.equal(outsideRow?.avgCost, null);
  assert.equal(outsideRow?.avgTokens, null);
  assert.equal(truncChatOv.summary.totalCost, null);
});

test("traces filters MCP tools with has:mcp.tool.name and ignores prompt and resource spans", async () => {
  const spans: Span[] = [
    { at: recentAt(6), n: 890, is_transaction: 0, "span.op": "mcp.server", "mcp.tool.name": "schedule_delivery", "mcp.client.name": "claude-code", "span.status": "ok", "span.duration": 180, trace: "mcp-1" },
    { at: recentAt(5), n: 30, is_transaction: 0, "span.op": "mcp.server", "mcp.tool.name": "schedule_delivery", "mcp.client.name": "claude-code", "span.status": "unavailable", "span.duration": 420, trace: "mcp-2" },
    { at: recentAt(4), n: 80, is_transaction: 0, "span.op": "mcp.server", "mcp.tool.name": "schedule_delivery", "mcp.client.name": "cursor", "span.status": "invalid_argument", "span.duration": 40, trace: "mcp-3" },
    { at: recentAt(3), n: 500, is_transaction: 0, "span.op": "mcp.server", "span.description": "prompts/get", "span.status": "ok", "span.duration": 15, trace: "mcp-prompt" },
    { at: recentAt(3), n: 500, is_transaction: 0, "span.op": "mcp.server", "span.description": "resources/read", "span.status": "ok", "span.duration": 20, trace: "mcp-res" },
  ];

  const ov = await render.page({ page: "traces", account: { responses: makeTracesResponder({ spans }) } });
  const ovData = tracesData(ov);
  assert.equal(ovData.mode, "overview");
  assert.deepEqual(ovData.kinds.map((k) => k.id), ["mcp"]);
  assert.equal(ovData.rows.length, 1);
  assert.equal(ovData.rows[0]?.item, "schedule_delivery");
  assert.equal(ovData.rows[0]?.count, 1000);
  assert.equal(ovData.rows[0]?.serverErrorRate, 0.03);
  assert.equal(ovData.rows[0]?.clientErrorRate, 0.08);

  const dt = await render.page({
    page: "traces",
    account: { responses: makeTracesResponder({ spans }) },
    at: { view: "detail", org: "acme", project: "101", range: "7d", kind: "mcp", item: "schedule_delivery", op: "mcp.server" },
  });
  const dtData = tracesData(dt);
  assert.equal(dtData.mode, "detail");
  assert.equal(dtData.stats.serverErrorCount, 30);
  assert.equal(dtData.stats.clientErrorCount, 80);
  assert.equal(dtData.clientErrRows.length, 2);

  const truncMcpSpans: Span[] = [
    { at: recentAt(4), n: 10, is_transaction: 0, "span.op": "mcp.server", "mcp.tool.name": "tool-000", "span.status": "unavailable", "span.duration": 200 },
    { at: recentAt(4), n: 1, is_transaction: 0, "span.op": "mcp.server", "mcp.tool.name": "tool-000", "span.status": "invalid_argument", "span.duration": 50 },
    ...Array.from({ length: 99 }, (_, i) => ({
      at: recentAt(4),
      n: 2,
      is_transaction: 0,
      "span.op": "mcp.server",
      "mcp.tool.name": `tool-${String(i + 1).padStart(3, "0")}`,
      "span.status": "unavailable",
      "span.duration": 100,
    })),
  ];
  const truncMcp = tracesData(await render.page({ page: "traces", account: { responses: makeTracesResponder({ spans: truncMcpSpans }) } }));
  assert.equal(truncMcp.mode, "overview");
  assert.equal(truncMcp.summary.errorCount, 209);
  assert.equal(truncMcp.summary.isPartial, true);
  assert.ok(truncMcp.rows.every((r) => r.errorRate === null && r.serverErrorRate === null && r.clientErrorRate === null));
});

test("traces preserves atomic stale cache on partial refresh 429, enforces 24h stale limit, and never uses stale cache on 401/403", async () => {
  const testDb = await db.open();
  const initialSpans: Span[] = [
    { at: recentAt(6), n: 100, project: "202", environment: "production", is_transaction: 1, transaction: "POST /api/search", "span.op": "http.server", "span.status": "internal_error", "span.duration": 120, trace: "t-1" },
  ];
  const newerSpans: Span[] = [
    { at: recentAt(2), n: 1, project: "202", environment: "production", is_transaction: 1, transaction: "POST /api/search", "span.op": "http.server", "span.status": "ok", "span.duration": 50, trace: "t-2" },
  ];
  const fixture: TraceFixture = {
    orgs: [{ slug: "acme", region: US }, { slug: "beta", region: "https://de.sentry.io" }],
    projects: {
      acme: [{ id: "101", slug: "api", name: "API", platform: "rust" }],
      beta: [{ id: "202", slug: "web", name: "Web", platform: "javascript" }],
    },
    envs: { "acme/api": ["prod", "staging"], "beta/web": ["production"] },
    spans: initialSpans,
  };

  const cold = await render.page({
    page: "traces",
    db: testDb,
    account: { responses: makeTracesResponder(fixture) },
    at: { view: "overview", org: "beta", project: "202", env: "production", range: "14d" },
  });
  assert.ok(cold.requests.length <= 14, `expected <= 14 cold requests, got ${cold.requests.length}`);
  const coldData = tracesData(cold);
  assert.equal(coldData.mode, "overview");
  assert.equal(coldData.summary.count, 100);
  assert.equal(coldData.summary.errorRate, 1);

  const warm = await render.page({ page: "traces", db: testDb, account: { responses: makeTracesResponder(fixture) } });
  assert.equal(warm.requests.length, 0, `expected 0 warm requests, got ${warm.requests.length}`);

  const oldMs = now - 3 * HOUR;
  await testDb.batch([
    { sql: "UPDATE cache SET fetched_ms=?, expires_ms=?", params: [oldMs, now - 1000] },
  ]);

  const partial = await render.page({
    page: "traces",
    db: testDb,
    account: {
      responses: makeTracesResponder({
        ...fixture,
        spans: newerSpans,
        onRequest: (url) => (url.includes("/events-timeseries/") ? { status: 429 } : undefined),
      }),
    },
  });
  const partialData = tracesData(partial);
  assert.equal(partialData.mode, "overview");
  assert.match(partialData.header.staleNotice ?? "", /rate limited/i);
  assert.equal(partialData.header.fetchedMs, oldMs, "fetchedMs must reflect stale metrics timestamp");
  assert.equal(partialData.summary.count, 100, "atomic rollback must not mix new count=1 with old errors=100");
  assert.equal(partialData.summary.errorRate, 1);
  assert.equal(partialData.rows[0]?.count, 100);
  assert.equal(partialData.rows[0]?.errorRate, 1);

  for (const status of [401, 403]) {
    const denied = await render.page({
      page: "traces",
      db: testDb,
      account: {
        responses: makeTracesResponder({
          ...fixture,
          onRequest: (url) => (url.includes("/events/") ? { status } : undefined),
        }),
      },
      at: { view: "overview", org: "beta", project: "202", env: "production", range: "14d", refresh: status },
    });
    const deniedData = tracesData(denied);
    assert.equal(deniedData.mode, "empty");
    assert.equal(deniedData.reason, "error");
    assert.equal(deniedData.title, "Can't access Sentry");
  }

  const ancientMs = now - 25 * HOUR;
  await testDb.batch([
    { sql: "UPDATE cache SET fetched_ms=?, expires_ms=?", params: [ancientMs, now - 24 * HOUR] },
  ]);
  const tooOld = await render.page({
    page: "traces",
    db: testDb,
    account: {
      responses: makeTracesResponder({
        ...fixture,
        onRequest: (url) => (url.includes("/events/") ? { status: 429 } : undefined),
      }),
    },
  });
  const tooOldData = tracesData(tooOld);
  assert.equal(tooOldData.mode, "empty");
  assert.equal(tooOldData.reason, "error");
});

test("traces refresh returning empty clears superseded overview cache and kv kind", async () => {
  const testDb = await db.open();
  const spans: Span[] = [
    { at: recentAt(4), n: 50, is_transaction: 1, transaction: "GET /health", "span.op": "http.server", "span.status": "ok", "span.duration": 25 },
  ];
  const first = tracesData(await render.page({ page: "traces", db: testDb, account: { responses: makeTracesResponder({ spans }) } }));
  assert.equal(first.mode, "overview");
  assert.equal(first.activeKind, "routes");

  const emptied = tracesData(await render.page({
    page: "traces",
    db: testDb,
    account: { responses: makeTracesResponder({ spans: [] }) },
    at: { view: "overview", org: "acme", project: "101", range: "7d", refresh: 1 },
  }));
  assert.equal(emptied.mode, "empty");
  assert.equal(emptied.reason, "no_spans");

  const reopened = await render.page({
    page: "traces",
    db: testDb,
    account: { responses: makeTracesResponder({ spans }) },
  });
  assert.equal(reopened.requests.length, 0, "reopening after refresh-to-empty must serve cached empty state with 0 HTTP requests");
  const reopenedData = tracesData(reopened);
  assert.equal(reopenedData.mode, "empty");
  assert.equal(reopenedData.reason, "no_spans");
  const kvKind = await testDb.query("SELECT value FROM kv WHERE key='kind'");
  assert.equal(kvKind[0]?.["value"], "");
});

test("traces keeps ungrouped error totals, detects Web independently of 200 failing routes, and marks truncated row errors null", async () => {
  const spans: Span[] = [
    ...Array.from({ length: 100 }, (_, i) => ({
      at: recentAt(5),
      n: 1,
      is_transaction: 1,
      transaction: `GET /slow-fail/${i}`,
      "span.op": "http.server",
      "span.status": "internal_error",
      "span.duration": 5000 + i,
    })),
    ...Array.from({ length: 100 }, (_, i) => ({
      at: recentAt(5),
      n: 2,
      is_transaction: 1,
      transaction: `GET /fast-fail/${i}`,
      "span.op": "http.server",
      "span.status": "internal_error",
      "span.duration": 10,
    })),
    {
      at: recentAt(4),
      n: 1,
      is_transaction: 1,
      transaction: "/landing",
      "span.op": "pageload",
      "span.status": "ok",
      "span.duration": 100,
    },
  ];
  const testDb = await db.open();
  const page = await render.page({
    page: "traces",
    db: testDb,
    account: { responses: makeTracesResponder({ spans }) },
  });
  const data = tracesData(page);
  assert.equal(data.mode, "overview");
  assert.deepEqual(data.kinds.map((k) => k.id), ["routes", "web"], "Web tab must be detected independently of 200 routes");
  assert.equal(data.rows.length, 100);
  assert.equal(data.summary.count, 300);
  assert.equal(data.summary.errorCount, 300);
  assert.equal(data.summary.errorRate, 1, "ungrouped error total must report 100%, not 50%");
  assert.equal(data.summary.isPartial, true);
  assert.ok(data.rows.every((r) => r.errorRate === null), "rows absent from truncated top-100 error table must be null, not 0%");

  const failEvents = (url: string): MockResponse | undefined => (url.includes("/events/") ? { status: 503 } : undefined);
  const coldErr = await render.page({
    page: "traces",
    account: { responses: makeTracesResponder({ spans, onRequest: failEvents }) },
  });
  const coldErrData = tracesData(coldErr);
  assert.equal(coldErrData.mode, "empty");
  assert.equal(coldErrData.reason, "error");
  assert.ok(coldErrData.header?.projects.length, "cold 503 error should preserve header");
  assert.ok(coldErrData.retryAt, "cold 503 error should offer retryAt");

  const warmErr = await render.page({
    page: "traces",
    db: testDb,
    account: { responses: makeTracesResponder({ spans, onRequest: failEvents }) },
    at: { view: "overview", org: "acme", project: "101", range: "7d", refresh: 1 },
  });
  const warmErrData = tracesData(warmErr);
  assert.equal(warmErrData.mode, "overview");
  assert.match(warmErrData.header.staleNotice ?? "", /Couldn't reach Sentry/i);
});

test("traces keeps payload under 307200 bytes for 1100 projects and 100 rows per kind", async () => {
  const projects = Array.from({ length: 1100 }, (_, i) => ({
    id: String(10_000 + i),
    slug: `service-project-${String(i).padStart(4, "0")}`,
    name: `Very Long Human Readable Project Name Number ${i}`,
    platform: "javascript-react",
  }));
  const spans: Span[] = [
    ...Array.from({ length: 100 }, (_, i) => ({
      at: recentAt(5), n: 10, project: "10000", is_transaction: 1, transaction: `POST /api/v1/resource/${i}/action`,
      "span.op": "http.server", "span.status": "ok", "span.duration": 200 + i,
    })),
    ...Array.from({ length: 100 }, (_, i) => ({
      at: recentAt(5), n: 10, project: "10000", is_transaction: 1, transaction: `/dashboard/view/${i}`,
      "span.op": "pageload", "span.status": "ok", "span.duration": 500 + i,
    })),
    ...Array.from({ length: 100 }, (_, i) => ({
      at: recentAt(5), n: 10, project: "10000", is_transaction: 0, "span.op": "mcp.server",
      "mcp.tool.name": `mcp_tool_operation_${i}`, "span.status": "ok", "span.duration": 150 + i,
    })),
    ...Array.from({ length: 100 }, (_, i) => ({
      at: recentAt(5), n: 5, project: "10000", is_transaction: 0, "gen_ai.operation.name": "invoke_agent",
      "gen_ai.agent.name": `agent_worker_${i}`, "span.status": "ok", "span.duration": 4000 + i,
    })),
  ];
  const rendered = await render.page({
    page: "traces",
    account: { responses: makeTracesResponder({ projects: { acme: projects }, envs: { "acme/service-project-0000": ["prod"] }, spans }) },
  });
  const data = tracesData(rendered);
  assert.equal(data.mode, "overview");
  assert.equal(data.header.projects.length, 1100);
  assert.equal(data.kinds.length, 4);
  const bytes = JSON.stringify(rendered.data).length;
  assert.ok(bytes < 307_200, `payload ${bytes} bytes exceeded 307,200 limit`);
});

test("traces treats missing, unknown, and unset span.status as non-error and excludes gen_ai spans from routes", async () => {
  const spans: Span[] = [
    { at: recentAt(4), n: 50, is_transaction: 1, transaction: "GET /no-status", "span.op": "http.server", "span.duration": 90, trace: "ns-1" },
    { at: recentAt(4), n: 90, is_transaction: 1, transaction: "GET /otel-route", "span.op": "http.server", "span.status": "unknown", "span.duration": 80, trace: "ot-1" },
    { at: recentAt(4), n: 5, is_transaction: 1, transaction: "GET /otel-route", "span.op": "http.server", "span.status": "unset", "span.duration": 85, trace: "ot-2" },
    { at: recentAt(4), n: 5, is_transaction: 1, transaction: "GET /otel-route", "span.op": "http.server", "span.status": "internal_error", "span.duration": 500, trace: "ot-3" },
    { at: recentAt(4), n: 20, is_transaction: 1, transaction: "invoke_agent Claude Code", "span.op": "gen_ai.invoke_agent", "gen_ai.operation.name": "invoke_agent", "gen_ai.agent.name": "Claude Code", "span.status": "unknown", "span.duration": 15_000, trace: "ai-1" },
    { at: recentAt(4), n: 80, is_transaction: 1, transaction: "chat opus", "span.op": "gen_ai.chat", "gen_ai.operation.name": "chat", "gen_ai.agent.name": "Claude Code", "span.status": "unknown", "span.duration": 4_000, trace: "ai-1" },
    { at: recentAt(4), n: 100, is_transaction: 1, transaction: "execute_tool Bash", "span.op": "gen_ai.execute_tool", "gen_ai.operation.name": "execute_tool", "span.status": "unknown", "span.duration": 500, trace: "ai-1" },
  ];
  const ov = tracesData(await render.page({ page: "traces", account: { responses: makeTracesResponder({ spans }) } }));
  assert.equal(ov.mode, "overview");
  assert.deepEqual(ov.kinds.map((k) => k.id), ["routes", "agents"]);
  assert.deepEqual(ov.rows.map((r) => r.item).sort(), ["GET /no-status", "GET /otel-route"]);
  assert.equal(ov.summary.count, 150);
  assert.equal(ov.summary.errorCount, 5);
  assert.ok(Math.abs(ov.summary.errorRate - 5 / 150) < 1e-9);
  assert.equal(ov.rows.find((r) => r.item === "GET /no-status")?.errorRate, 0);
  assert.equal(ov.rows.find((r) => r.item === "GET /otel-route")?.errorRate, 0.05);

  const dt = tracesData(await render.page({
    page: "traces",
    account: { responses: makeTracesResponder({ spans }) },
    at: { view: "detail", org: "acme", project: "101", range: "7d", kind: "routes", item: "GET /otel-route", op: "http.server" },
  }));
  assert.equal(dt.mode, "detail");
  assert.equal(dt.stats.count, 100);
  assert.equal(dt.stats.errorCount, 5);
  assert.equal(dt.stats.errorRate, 0.05);
  assert.equal(dt.statuses.find((s) => s.status === "unknown")?.category, "ok");
  assert.equal(dt.statuses.find((s) => s.status === "unset")?.category, "ok");
  assert.equal(dt.statuses.find((s) => s.status === "internal_error")?.category, "server");
});

test("traces detail returns recent durations for histogram and fast failed exemplars alongside slow ones", async () => {
  const testDb = await db.open();
  const spans: Span[] = [
    ...Array.from({ length: 15 }, (_, i) => ({
      at: recentAt(2 + i),
      is_transaction: 1,
      transaction: "POST /api/search",
      "span.op": "http.server",
      "span.status": "ok",
      "span.duration": 2000 + i * 100,
      release: "v2.14.3",
      trace: `slow-${i}`,
      "span.description": "POST /api/search",
    })),
    {
      at: recentAt(1),
      is_transaction: 1,
      transaction: "POST /api/search",
      "span.op": "http.server",
      "span.status": "internal_error",
      "span.duration": 12,
      release: "v2.14.3",
      trace: "fast-fail-1",
      "span.description": "POST /api/search",
    },
    {
      at: recentAt(2),
      n: 300,
      is_transaction: 0,
      transaction: "POST /api/search",
      "span.op": "db.sql.query",
      "span.description": "SELECT * FROM items WHERE id = ?",
      "span.status": "ok",
      "span.duration": 8,
      trace: "slow-0",
    },
  ];

  const cold = await render.page({
    page: "traces",
    db: testDb,
    account: { responses: makeTracesResponder({ spans }) },
    at: { view: "detail", org: "acme", project: "101", range: "7d", kind: "routes", item: "POST /api/search", op: "http.server" },
  });
  assert.ok(cold.requests.length <= 14, `cold detail used ${cold.requests.length} requests`);
  const d = tracesData(cold);
  assert.equal(d.mode, "detail");
  assert.equal(d.source, `${US}|acme|101`);
  assert.equal(d.recentRows.length, 16);
  assert.equal(d.recentRows[0]?.["span.duration"], 12, "recentRows should be ordered newest-first");
  assert.equal(d.slowRows.length, 10);
  assert.equal(d.slowRows[0]?.["trace"], "slow-14");
  assert.equal(d.failedRows.length, 1);
  assert.equal(d.failedRows[0]?.["trace"], "fast-fail-1");
  assert.equal(d.failedRows[0]?.["span.duration"], 12);
  assert.equal(d.childRows[0]?.["span.op"], "db.sql.query");
  assert.equal(d.childRows[0]?.["count_unique(trace)"], 1, "300 child spans sharing trace slow-0 must have count_unique(trace) === 1");

  const warm = await render.page({
    page: "traces",
    db: testDb,
    account: { responses: makeTracesResponder({ spans: [] }) },
    at: { view: "detail", org: "acme", project: "101", range: "7d", kind: "routes", item: "POST /api/search", op: "http.server" },
  });
  assert.equal(warm.requests.length, 0, "warm detail must make 0 HTTP requests");
});

test("traces empty detail and cold 429 error preserve header, detailContext, env, and recovery controls", async () => {
  const emptyDetail = await render.page({
    page: "traces",
    account: { responses: makeTracesResponder({ spans: [] }) },
    at: { view: "detail", org: "acme", project: "101", env: "prod", range: "7d", kind: "routes", item: "GET /missing", op: "http.server" },
  });
  const emptyData = tracesData(emptyDetail);
  assert.equal(emptyData.mode, "empty");
  assert.equal(emptyData.reason, "no_spans");
  assert.equal(emptyData.header?.org, "acme");
  assert.equal(emptyData.header?.project, "101");
  assert.equal(emptyData.header?.env, "prod");
  assert.deepEqual(emptyData.detailContext, { kind: "routes", item: "GET /missing", op: "http.server" });
  assert.equal(emptyData.canTry30d, true);
  assert.equal(emptyData.try30dAt?.view, "detail");
  assert.equal(emptyData.try30dAt?.env, "prod");
  assert.equal(emptyData.try30dAt?.range, "30d");
  assert.equal(emptyData.retryAt?.view, "detail");

  const failedDetail = await render.page({
    page: "traces",
    account: {
      responses: makeTracesResponder({
        spans: [],
        onRequest: (url) => (url.includes("/events/") ? { status: 429 } : undefined),
      }),
    },
    at: { view: "detail", org: "acme", project: "101", env: "prod", range: "7d", kind: "routes", item: "GET /boom", op: "http.server", refresh: 5 },
  });
  const errData = tracesData(failedDetail);
  assert.equal(errData.mode, "empty");
  assert.equal(errData.reason, "error");
  assert.equal(errData.header?.org, "acme");
  assert.equal(errData.header?.env, "prod");
  assert.deepEqual(errData.detailContext, { kind: "routes", item: "GET /boom", op: "http.server" });
  assert.ok(errData.retryAt && errData.retryAt.refresh === undefined && errData.retryAt.view === "detail");

  for (const needle of ["/organizations/", "/projects/?"]) {
    const meta429 = tracesData(await render.page({
      page: "traces",
      account: { responses: makeTracesResponder({ spans: [], onRequest: (url) => (url.includes(needle) ? { status: 429 } : undefined) }) },
    }));
    assert.equal(meta429.mode, "empty");
    assert.equal(meta429.reason, "error");
    assert.equal(meta429.title, "Sentry rate limit");
    assert.ok(meta429.retryAt, `cold metadata 429 (${needle}) must include retryAt`);
  }

  const retryDb = await db.open();
  const detailAt = { view: "detail" as const, org: "acme", project: "101", env: "prod", range: "7d" as const, kind: "routes" as const, item: "GET /arrived", op: "http.server" };
  const cachedEmpty = tracesData(await render.page({
    page: "traces",
    db: retryDb,
    account: { responses: makeTracesResponder({ spans: [] }) },
    at: detailAt,
  }));
  assert.equal(cachedEmpty.mode, "empty");
  assert.equal(cachedEmpty.reason, "no_spans");
  assert.ok(cachedEmpty.retryAt);

  const arrivedSpans: Span[] = [
    { at: recentAt(2), n: 10, project: "101", environment: "prod", is_transaction: 1, transaction: "GET /arrived", "span.op": "http.server", "span.status": "ok", "span.duration": 42, trace: "arr-1" },
  ];
  const retried = await render.page({
    page: "traces",
    db: retryDb,
    account: { responses: makeTracesResponder({ spans: arrivedSpans }) },
    at: { ...cachedEmpty.retryAt, retry: 1 },
  });
  assert.ok(retried.requests.length > 0, "explicit retry on cached empty detail must re-query spans");
  assert.ok(retried.requests.every((u) => !u.endsWith("/organizations/") && !u.includes("/projects/?")), "retry must still reuse cached metadata");
  const retriedData = tracesData(retried);
  assert.equal(retriedData.mode, "detail");
  assert.equal(retriedData.stats.count, 10);
});

test("traces clears environments on 404, persists resolved kind on project switch, and validates Sentry URLs", async () => {
  const testDb = await db.open();
  const spans: Span[] = [
    { at: recentAt(6), n: 40, project: "101", environment: "prod", is_transaction: 1, transaction: "/home", "span.op": "pageload", "span.status": "ok", "span.duration": 300 },
    { at: recentAt(6), n: 50, project: "102", environment: "prod", is_transaction: 1, transaction: "GET /orders", "span.op": "http.server", "span.status": "ok", "span.duration": 90 },
  ];
  const baseFixture: TraceFixture = {
    orgs: [
      { slug: "evil", region: "https://evil.example", organizationUrl: "https://evil.example/org" },
      { slug: "acme", region: US, organizationUrl: "https://acme.sentry.io/" },
      { slug: "fallback", region: US, organizationUrl: "https://phish.example/fallback" },
    ],
    projects: {
      acme: [
        { id: "101", slug: "web", name: "Web", platform: "javascript" },
        { id: "102", slug: "api", name: "API", platform: "rust" },
      ],
      fallback: [{ id: "301", slug: "app", name: "App", platform: "node" }],
    },
    envs: { "acme/web": ["prod", "staging"], "acme/api": ["prod"] },
    spans,
  };

  const first = await render.page({
    page: "traces",
    db: testDb,
    account: { responses: makeTracesResponder(baseFixture) },
    at: { view: "overview", org: "acme", project: "101", env: "prod", range: "7d" },
  });
  const firstData = tracesData(first);
  assert.equal(firstData.mode, "overview");
  assert.deepEqual(firstData.header.orgs.map((o) => o.slug), ["acme", "fallback"]);
  assert.equal(firstData.header.organizationUrl, "https://acme.sentry.io");
  assert.equal(firstData.header.orgs.find((o) => o.slug === "fallback")?.organizationUrl, `${US}/organizations/fallback`);
  assert.equal(firstData.activeKind, "web");
  assert.equal(firstData.header.env, "prod");

  const env404 = await render.page({
    page: "traces",
    db: testDb,
    account: { responses: makeTracesResponder({ ...baseFixture, envs: { "acme/web": 404 } }) },
    at: { view: "overview", org: "acme", project: "101", env: "prod", range: "7d", refresh: 1 },
  });
  const env404Data = tracesData(env404);
  assert.equal(env404Data.mode, "overview");
  assert.deepEqual(env404Data.header.environments, []);
  assert.equal(env404Data.header.env, "");
  const dbEnvs = await testDb.query("SELECT name FROM environments WHERE org_slug=? AND project_id=?", ["acme", "101"]);
  assert.equal(dbEnvs.length, 0);
  const kvEnv = await testDb.query("SELECT value FROM kv WHERE key='env'");
  assert.equal(kvEnv[0]?.["value"], "");

  const switched = await render.page({
    page: "traces",
    db: testDb,
    account: { responses: makeTracesResponder(baseFixture) },
    at: { view: "overview", org: "acme", project: "102", range: "7d" },
  });
  const switchedData = tracesData(switched);
  assert.equal(switchedData.mode, "overview");
  assert.equal(switchedData.activeKind, "routes");
  const kvKind = await testDb.query("SELECT value FROM kv WHERE key='kind'");
  assert.equal(kvKind[0]?.["value"], "routes");
});
