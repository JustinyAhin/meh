import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { htmlToMarkdown, llmsTxt } from "./markdown.js";

const mdPathOf = (slug) => (slug === "docs" ? "/docs/index.md" : `/${slug}.md`);

export function markdownPages(sidebar, origin) {
  return {
    name: "meh-markdown-pages",
    hooks: {
      "astro:build:done"({ dir }) {
        const root = fileURLToPath(dir);
        const groups = [];
        for (const group of sidebar) {
          const pages = [];
          for (const slug of group.items) {
            const md = htmlToMarkdown(readFileSync(join(root, slug, "index.html"), "utf8"), { origin });
            const nonCode = md
              .split(/^(````?[\s\S]*?^````?)$/m)
              .filter((_, i) => i % 2 === 0)
              .join("");
            if (/^<|^import |\]\(\//m.test(nonCode)) {
              throw new Error(`Invalid Markdown generated for ${slug}`);
            }
            const mdPath = mdPathOf(slug);
            writeFileSync(join(root, mdPath), md);
            const lines = md.split("\n");
            const title = lines[0].replace(/^# /, "");
            const description = lines[2] && !lines[2].startsWith("#") ? lines[2] : "";
            pages.push({ title, mdPath, description });
          }
          groups.push({ label: group.label, pages });
        }
        writeFileSync(join(root, "llms.txt"), llmsTxt(groups, { origin }));
      },
    },
  };
}
