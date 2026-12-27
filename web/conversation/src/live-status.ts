import type { Event } from "./proto.ts";

export const CLEARS_THOUGHT: ReadonlySet<Event["kind"]> = new Set([
  "agent_message",
  "asked",
  "delivered",
  "paused",
  "replied",
  "secret_asked",
  "sign_in_needed",
  "turn_finished",
  "turn_started",
]);

export const CLEARS_TROUBLE: ReadonlySet<Event["kind"]> = new Set([
  "agent_message",
  "asked",
  "compacted",
  "delivered",
  "paused",
  "plan",
  "replied",
  "responded",
  "resumed",
  "screen_used",
  "secret_asked",
  "shown",
  "sign_in_needed",
  "step",
  "turn_finished",
  "turn_started",
]);
