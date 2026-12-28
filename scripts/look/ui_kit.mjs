import { execFileSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

export const MANIFEST = {
  name: 'ui-kit',
  description: 'Native UI kit specimen gallery',
  extensions: {
    'tools.meh': {
      api: 19,
      name: 'UI Kit',
      icon: 'activity',
      panel: { name: 'UI Kit', icon: 'activity' },
      page: { name: 'UI Kit', icon: 'activity', of: 'project' },
    },
  },
};

export const MAIN = `import { extension, ui, type Chart, type Point, type Row, type Share, type Stat, type View } from "meh";

type At = { range?: "24h" | "7d"; step?: "finding"; id?: string } | null;

const trend = (values: (number | null)[], unit: string): Point[] =>
  values.map((value, i) => ({ value, says: value === null ? \`\${i}h: no data\` : \`\${i}h: \${value} \${unit}\` }));

const overview = (range: "24h" | "7d"): View => {
  const stats: Stat[] =
    range === "24h"
      ? [
          { label: "Errors", value: "142", detail: "+18% vs yesterday", tone: "bad" },
          { label: "p95 latency", value: "184 ms", detail: "+12 ms", tone: "warn" },
          { label: "Crash-free", value: "99.94%", detail: "+0.02%", tone: "good" },
          { label: "Throughput", value: "4.2k/m", detail: "steady" },
        ]
      : [
          { label: "Errors", value: "918", detail: "-9% vs prior week", tone: "good" },
          { label: "p95 latency", value: "162 ms", detail: "within budget", tone: "good" },
          { label: "Crash-free", value: "99.91%", detail: "-0.01%", tone: "warn" },
          { label: "Throughput", value: "29.1k/m", detail: "+6%" },
        ];

  const chart: Chart = {
    label: "Checkout latency",
    labels: ["00:00", "02:00", "04:00", "06:00", "08:00", "10:00", "12:00", "14:00", "16:00", "18:00", "20:00", "22:00"],
    series: [
      { label: "p95", values: [120, 118, 125, 132, null, 195, 240, 210, 184, 176, 168, 184], tone: "warn" },
      { label: "p50", values: [42, 41, 44, 46, 48, 54, 68, 61, 52, 49, 47, 50] },
    ],
    markers: [
      { at: 5, label: "v2.4.1", detail: "Deployed checkout worker" },
      { at: 9, label: "v2.4.2", detail: "Rolled back cache change" },
    ],
    unit: "ms",
  };

  const rows: Row<At>[] = [
    {
      title: "CALC-4 TypeError in add()",
      tone: "bad",
      detail: "calc.py:2 · 312 events · 40 users",
      trend: trend([12, 18, 22, null, 68, 104, 88], "events"),
      says: "312",
      open: { range, step: "finding", id: "CALC-4" },
      buttons: [ui.prompt("Investigate", "Investigate CALC-4 TypeError in calc.py:2 and propose a minimal fix.", { primary: true })],
    },
    {
      title: "POST /checkout p95 regression",
      tone: "warn",
      detail: "184 ms (+34% after v2.4.1)",
      trend: trend([120, 124, 128, 195, 240, 210, 184], "ms"),
      says: "184 ms",
      open: { range, step: "finding", id: "PERF-9" },
      buttons: [ui.prompt("Profile", "Profile POST /checkout latency regression after v2.4.1.")],
    },
    {
      title: "Worker queue backlog cleared",
      tone: "good",
      detail: "Recovered 14m ago",
      trend: trend([45, 38, 29, 18, 9, 4, 1], "jobs"),
      says: "1",
    },
  ];

  const shares: Share[] = [
    { label: "POST /checkout", value: 58, says: "58%" },
    { label: "GET /catalog", value: 27, says: "27%" },
    { label: "POST /webhooks", value: 15, says: "15%" },
  ];

  return ui.column(
    ui.pick(
      "Range",
      [
        { label: "Last 24h", value: { range: "24h" } },
        { label: "Last 7d", value: { range: "7d" } },
      ],
      { chosen: { range } },
    ),
    ui.stats(stats),
    ui.chart(chart),
    ui.heading("Findings"),
    ui.rows(rows, { find: "Filter findings" }),
    ui.heading("Traffic share"),
    ui.shares(shares),
    ui.heading("Endpoints"),
    ui.table(
      ["Route", "p50", "p95", "Errors"],
      [
        ["POST /checkout", "50 ms", "184 ms", "1.4%"],
        ["GET /catalog", "18 ms", "62 ms", "0.1%"],
        ["POST /webhooks", "24 ms", "91 ms", "0.0%"],
      ],
    ),
  );
};

const detail = (range: "24h" | "7d", id: string): View =>
  ui.under(
    { range },
    ui.column(
      ui.stats([
        { label: "Finding", value: id, detail: "Active", tone: "bad" },
        { label: "Affected users", value: "40", detail: "Last 24h", tone: "warn" },
        { label: "First seen", value: "v2.4.1", detail: "3h ago" },
      ]),
      ui.chart({
        label: \`\${id} occurrences\`,
        labels: ["10:00", "11:00", "12:00", "13:00", "14:00", "15:00"],
        series: [{ label: "events", values: [12, 18, 68, 104, 88, 22], tone: "bad" }],
        markers: [{ at: 2, label: "v2.4.1", detail: "Introduced regression" }],
        unit: "count",
      }),
      ui.facts({
        Location: "calc.py:2",
        Release: "v2.4.1",
        Owner: "checkout",
      }),
      ui.buttons(
        ui.prompt("Fix in new thread", \`Fix \${id} in calc.py:2 and add a regression test.\`, { primary: true }),
        ui.link("Open in tracker", "https://acme.example/issues/" + id),
      ),
    ),
    {
      trail: [
        { label: "UI Kit", open: { range } },
        { label: "Findings", open: { range } },
        { label: id },
      ],
    },
  );

const draw = (at?: At): View => {
  const range = at?.range === "7d" ? "7d" : "24h";
  if (at?.step === "finding" && at.id) return detail(range, at.id);
  return overview(range);
};

export default extension({
  panel: { render: (_thread, at) => draw(at as At) },
  page: {
    glance: () => ({ latest: "ui-kit-v1", tone: "warn" }),
    render: (_project, at) => draw(at as At),
  },
});
`;

export function writeFixture(folder) {
  mkdirSync(join(folder, 'tools.meh'), { recursive: true });
  writeFileSync(join(folder, 'plugin.json'), `${JSON.stringify(MANIFEST, null, 2)}\n`);
  writeFileSync(join(folder, 'tools.meh/main.ts'), MAIN);
}

if (process.argv[1] === import.meta.filename) {
  const repo = resolve(import.meta.dirname, '../..');
  const look = (...args) => execFileSync('mise', ['look', ...args], { cwd: repo, stdio: 'inherit' });
  const themes = process.argv.slice(2);
  const runThemes = themes.length ? themes : ['meh_dark', 'meh_light'];
  for (const theme of runThemes) {
    const tag = theme === 'meh_light' ? 'light' : 'dark';
    try {
      look('start', '--ready', '--agents', 'claude', '--theme', theme, '--size', '1440x960');
      look(
        'do',
        'click:Message',
        'type:panel ui-kit',
        'key:enter',
        'wait:Open UI Kit',
        'click:Open UI Kit',
        'wait:Investigate',
        `shot:ui-kit-panel-${tag}`,
        'click:Keep it',
        'wait:Cancel',
        'click:Keep it#2',
        'wait:UI Kit',
        `shot:ui-kit-unread-${tag}`,
        'click:UI Kit',
        'wait:Investigate',
        `shot:ui-kit-page-${tag}`,
        'click:CALC-4 TypeError in add()',
        'wait:Fix in new thread',
        `shot:ui-kit-detail-${tag}`,
        'click:Fix in new thread',
        'wait:Send',
        `shot:ui-kit-prompt-${tag}`,
      );
    } finally {
      try {
        look('stop');
      } catch {
      }
    }
  }
}
