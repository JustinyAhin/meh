import type { IconName } from "./icons.ts";

export const PR_STATUS = {
  conflicts: ["git-merge-conflict", "failed", "Has conflicts"],
  checks_failed: ["git-pull-request", "failed", "Checks failed"],
  changes_requested: ["git-pull-request", "failed", "Changes requested"],
  dequeued: ["git-pull-request", "failed", "Dropped from the merge queue"],
  draft: ["git-pull-request-draft", "quiet", "Draft"],
  checks_running: ["git-pull-request", "quiet", "Checks are running"],
  in_review: ["git-pull-request", "quiet", "Waiting for review"],
  blocked: ["git-pull-request", "quiet", "Blocked by branch rules"],
  open: ["git-pull-request", "quiet", "Open"],
  auto_merge: ["git-pull-request-arrow", "green", "Merges when it's ready"],
  queued: ["git-pull-request-arrow", "needs-you", "In the merge queue"],
  ready: ["git-pull-request", "green", "Ready to merge"],
  behind: ["git-pull-request", "green", "Behind its base branch"],
  merged: ["git-merge", "magenta", "Merged"],
  closed: ["git-pull-request-closed", "quiet", "Closed"],
} as const satisfies Record<string, readonly [IconName, string, string]>;

export type PrStatusName = keyof typeof PR_STATUS;
