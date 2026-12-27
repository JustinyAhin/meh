import { lastWords, type Item, type Turn } from "./items.ts";
import type { ReplyTarget } from "./proto.ts";

export type Quote = { seq: number; text: string };

export function quotes(targets: ReplyTarget[], previous: Item | undefined, lookup: (id: string) => string | null | undefined): Quote[] {
  if (targets.length === 1 && previous?.is === "message" && previous.from === "you" && previous.key === targets[0]!.message_id) return [];
  return targets.map(({ message_seq: seq, message_id, excerpt }) => {
    const text = lookup(message_id);
    return { seq, text: text === null ? "Message removed" : (text ?? excerpt) || "Message" };
  });
}

function showsResults(turn: Turn): boolean {
  return turn.state === "done" && !turn.answerPending && !turn.quiet;
}

function visible(item: Item, turn: Turn): boolean {
  switch (item.is) {
    case "message":
      return item.from === "you";
    case "said":
      return showsResults(turn) && item === turn.answer && !turn.failureNote && item === lastWords(turn.items);
    case "card":
    case "gallery":
    case "screen":
    case "pr":
      return showsResults(turn);
    case "reply":
      return !turn.answerPending && !turn.quiet;
    case "question":
      return item.state !== "answered";
    case "secret":
    case "failed":
    case "yourTurn":
      return true;
    case "note":
      return item === turn.failureNote;
    case "pause":
      return !item.over && item.resumed === null;
    case "stopped":
      return item.canResume;
    default:
      return false;
  }
}

export function projectAnswers(all: Turn[], lookup: (id: string) => string | null | undefined) {
  const turns: Turn[] = [];
  let previous: Item | undefined;
  let news = 0;
  for (const turn of all) {
    const items = turn.items.filter((item) => visible(item, turn));
    if (!items.length) continue;
    const answerQuotes = new Map<string, Quote[]>();
    for (const item of items) {
      if (item.is === "reply" || item.is === "said" || item.is === "failed" || item === turn.failureNote) {
        const targets = item.is === "reply" || item.is === "said" ? item.targets : turn.targets;
        answerQuotes.set(item.key, quotes(targets ?? [], previous, lookup));
      }
      previous = item;
    }
    news += items.length;
    const pr = showsResults(turn) ? turn.pr : null;
    turns.push({ ...turn, items, answerQuotes, begun: false, leadCount: items.length, plan: null, card: pr && turn.card, pr });
  }
  return { turns, news };
}
