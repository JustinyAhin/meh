const DEFAULT_WINDOW_MS = 60 * 60 * 1000;
const MAX_TRACKED_KEYS = 10000;

export class RateLimiter {
  constructor({ limit, windowMs = DEFAULT_WINDOW_MS }) {
    this.limit = limit;
    this.windowMs = windowMs;
    this.hits = new Map();
  }

  peek(key, nowMs) {
    const recent = this.recent(key, nowMs);
    if (recent.length < this.limit) {
      return { allowed: true };
    }
    return { allowed: false, retryAfter: Math.max(1, Math.ceil((recent[0] + this.windowMs - nowMs) / 1000)) };
  }

  take(key, nowMs) {
    if (this.hits.size >= MAX_TRACKED_KEYS) {
      this.prune(nowMs - this.windowMs);
    }
    const answer = this.peek(key, nowMs);
    if (answer.allowed) {
      this.hits.set(key, [...this.recent(key, nowMs), nowMs]);
    }
    return answer;
  }

  recent(key, nowMs) {
    return (this.hits.get(key) ?? []).filter((ts) => ts > nowMs - this.windowMs);
  }

  prune(cutoff) {
    for (const [key, stamps] of this.hits) {
      const kept = stamps.filter((ts) => ts > cutoff);
      if (kept.length === 0) {
        this.hits.delete(key);
      } else {
        this.hits.set(key, kept);
      }
    }
  }
}
