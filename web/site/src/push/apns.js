import crypto from "node:crypto";
import http2 from "node:http2";

const PROD_ORIGIN = "https://api.push.apple.com";
const SANDBOX_ORIGIN = "https://api.sandbox.push.apple.com";
const JWT_REFRESH_MS = 50 * 60 * 1000;
const TIMEOUT_MS = 8000;
const FALLBACK_BODY = "A thread needs you";

export function decodePem(raw) {
  if (typeof raw !== "string" || raw.trim().length === 0) {
    throw new Error("APNS_KEY is missing");
  }
  const trimmed = raw.trim();
  const normalized = trimmed.includes("BEGIN ")
    ? trimmed.replace(/\\n/g, "\n")
    : Buffer.from(trimmed, "base64").toString("utf8");
  return crypto.createPrivateKey(normalized);
}

function base64url(value) {
  return Buffer.from(value).toString("base64url");
}

export class ApnsClient {
  constructor({
    keyId,
    teamId,
    privateKey,
    topic,
    prodOrigin = PROD_ORIGIN,
    sandboxOrigin = SANDBOX_ORIGIN,
    now = () => Date.now(),
  }) {
    this.keyId = keyId;
    this.teamId = teamId;
    this.privateKey = typeof privateKey === "string" ? decodePem(privateKey) : privateKey;
    this.topic = topic;
    this.prodOrigin = prodOrigin;
    this.sandboxOrigin = sandboxOrigin;
    this.now = now;
    this.cachedJwt = null;
    this.cachedJwtAt = 0;
    this.sessions = new Map();
  }

  jwt() {
    const current = this.now();
    if (this.cachedJwt && current - this.cachedJwtAt < JWT_REFRESH_MS) {
      return this.cachedJwt;
    }
    const header = base64url(JSON.stringify({ alg: "ES256", kid: this.keyId }));
    const claims = base64url(JSON.stringify({ iss: this.teamId, iat: Math.floor(current / 1000) }));
    const input = `${header}.${claims}`;
    const signature = crypto.sign("sha256", Buffer.from(input, "utf8"), {
      key: this.privateKey,
      dsaEncoding: "ieee-p1363",
    });
    this.cachedJwt = `${input}.${base64url(signature)}`;
    this.cachedJwtAt = current;
    return this.cachedJwt;
  }

  sessionFor(origin) {
    const existing = this.sessions.get(origin);
    if (existing && !existing.closed && !existing.destroyed) {
      return existing;
    }
    const session = http2.connect(origin);
    const drop = () => {
      if (this.sessions.get(origin) === session) {
        this.sessions.delete(origin);
      }
    };
    session.on("close", drop);
    session.on("goaway", drop);
    session.on("error", drop);
    this.sessions.set(origin, session);
    return session;
  }

  async send({ token, sealed, thread, until, silent = false, sandbox = false }) {
    const origin = sandbox ? this.sandboxOrigin : this.prodOrigin;
    const payload = silent
      ? {
          aps: {
            "content-available": 1,
            ...(thread ? { "thread-id": thread } : {}),
          },
          sealed,
        }
      : {
          aps: {
            "mutable-content": 1,
            alert: { body: FALLBACK_BODY },
            sound: "default",
          },
          sealed,
        };
    const body = Buffer.from(JSON.stringify(payload), "utf8");
    const headers = {
      ":method": "POST",
      ":path": `/3/device/${token}`,
      authorization: `bearer ${this.jwt()}`,
      "apns-topic": this.topic,
      "apns-push-type": silent ? "background" : "alert",
      "apns-priority": silent ? "5" : "10",
      "apns-expiration": String(until),
      "content-type": "application/json",
      "content-length": String(body.length),
    };
    if (thread) {
      headers["apns-collapse-id"] = thread;
    }
    const session = this.sessionFor(origin);
    return new Promise((resolve, reject) => {
      const req = session.request(headers);
      let status = 0;
      let apnsId = null;
      const chunks = [];
      req.setTimeout(TIMEOUT_MS, () => {
        req.close(http2.constants.NGHTTP2_CANCEL);
        reject(new Error("apns_timeout"));
      });
      req.on("response", (responseHeaders) => {
        status = Number(responseHeaders[":status"] ?? 0);
        apnsId = responseHeaders["apns-id"] ?? null;
      });
      req.on("data", (chunk) => chunks.push(chunk));
      req.on("error", reject);
      req.on("end", () => {
        const raw = Buffer.concat(chunks).toString("utf8");
        let parsed = null;
        try {
          parsed = JSON.parse(raw);
        } catch {}
        const reason = parsed?.reason ?? null;
        if (status === 200) {
          resolve({ status: 200, ok: true, id: apnsId });
          return;
        }
        if (status === 410 || (status === 400 && reason === "BadDeviceToken")) {
          resolve({ status: 410, reason: "unregistered" });
          return;
        }
        if (status === 429) {
          resolve({ status: 429, reason: "too_many_requests" });
          return;
        }
        resolve({ status: 502, reason: "apns_error" });
      });
      req.end(body);
    });
  }

  close() {
    for (const session of this.sessions.values()) {
      session.close();
    }
    this.sessions.clear();
  }
}
