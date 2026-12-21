'use strict';
// The developer token of Apple's own web player, read from music.apple.com, with the host's stored token as the fallback.
// Pure: no Electron. `fetch` is injected (main.js passes one bound to an in-memory session with its own allowlist).
//
// Secret rules: a token lives only in the TokenKeeper and in the one configure message it is put into. It is never logged,
// never part of an error or a return value meant for the host, and never written to disk.
const { WEB_PLAYER_ORIGIN } = require('./allowlist');

const PAGE_URL = `${WEB_PLAYER_ORIGIN}/us/new`;
// Apple's own token test: 200 or 401, no body, never cached. A catalog read cannot stand in for it, because Apple's caches
// answer popular reads with 200 whatever the token is.
const CHECK_URL = 'https://api.music.apple.com/v1/test';
// The web player's bundle carries several tokens. Only this issuer is the Apple Music one. MusicKit also files the listener's
// sign in under the token's issuer, so taking a token of another issuer would look like a sign out.
const ISSUER = 'AMPWebPlay';
const MIN_REMAINING_S = 2 * 3600; // the same floor the host sets for the stored token
const MAX_LIFETIME_S = 366 * 86400;
const MAX_PAGE_BYTES = 12 * 1024 * 1024;
const MAX_SCRIPT_BYTES = 24 * 1024 * 1024;
const MAX_SCRIPTS = 6;
// The host waits 20 s for a configure. Finding a token must leave time for MusicKit after it.
const BUDGET_MS = 12000;
const CHECK_MS = 5000;
const RECHECK_GAP_MS = 60000;

const SCRIPT_RE = /<script\b[^>]*\bsrc=["'](\/assets\/[A-Za-z0-9~._-]+\.js)["']/g;
const JWT_RE = /eyJ[A-Za-z0-9_-]{10,1000}\.eyJ[A-Za-z0-9_-]{10,3000}\.[A-Za-z0-9_-]{20,1000}/g;

function part(text) {
  try {
    const value = JSON.parse(Buffer.from(text, 'base64url').toString('utf8'));
    return value !== null && typeof value === 'object' && !Array.isArray(value) ? value : null;
  } catch (_) {
    return null;
  }
}

/** The script URLs of the web player page, in page order. Only its own /assets/ scripts. */
function scriptUrls(html) {
  const found = [];
  for (const m of String(html).matchAll(SCRIPT_RE)) {
    const url = WEB_PLAYER_ORIGIN + m[1];
    if (!found.includes(url)) found.push(url);
    if (found.length >= MAX_SCRIPTS) break;
  }
  return found;
}

/** The web player's Apple Music token in a script, as { token, expiresAt }, or null. */
function findToken(text, nowS) {
  for (const m of String(text).matchAll(JWT_RE)) {
    const [h, c] = m[0].split('.');
    const header = part(h);
    const claims = part(c);
    if (!header || !claims || header.alg !== 'ES256' || typeof header.kid !== 'string' || !header.kid) continue;
    if (claims.iss !== ISSUER || !Number.isInteger(claims.exp)) continue;
    if (claims.exp < nowS + MIN_REMAINING_S || claims.exp > nowS + MAX_LIFETIME_S) continue;
    return { token: m[0], expiresAt: claims.exp };
  }
  return null;
}

async function boundedText(response, maxBytes) {
  if (!response.ok || !response.body) return null;
  const chunks = [];
  let size = 0;
  for await (const chunk of response.body) {
    size += chunk.length;
    if (size > maxBytes) return null;
    chunks.push(Buffer.from(chunk));
  }
  return Buffer.concat(chunks).toString('utf8');
}

class TokenKeeper {
  constructor({ fetch, now = Date.now, budgetMs = BUDGET_MS, checkMs = CHECK_MS }) {
    this.fetch = fetch;
    this.now = now;
    this.budgetMs = budgetMs;
    this.checkMs = checkMs;
    this.web = null; // { token, expiresAt } once Apple's page gave one
    this.webRefused = false; // Apple refused this run's web token twice: the stored one is used until the next helper run
    this.loading = null;
    this.inUse = null; // { token, source }
    this.checking = false;
    this.lastCheck = -Infinity;
    this.reported = false;
  }

  nowS() {
    return Math.floor(this.now() / 1000);
  }

  /** Starts reading the web token early, so a configure rarely has to wait for it. */
  prefetch() {
    if (!this.loading) {
      this.loading = this.load(AbortSignal.timeout(this.budgetMs)).then(
        (found) => {
          this.loading = null;
          this.web = found;
          return found;
        },
        () => {
          this.loading = null;
          return null;
        },
      );
    }
    return this.loading;
  }

  async load(signal) {
    const html = await boundedText(await this.fetch(PAGE_URL, { signal }), MAX_PAGE_BYTES);
    if (html === null) return null;
    for (const url of scriptUrls(html)) {
      const text = await boundedText(await this.fetch(url, { signal }), MAX_SCRIPT_BYTES);
      const found = text === null ? null : findToken(text, this.nowS());
      if (found) return found;
    }
    return null;
  }

  /** 'accepted', 'refused' (Apple said 401 or 403 to the token alone), or 'unknown' (no answer that says either). */
  async check(token) {
    try {
      const response = await this.fetch(CHECK_URL, {
        signal: AbortSignal.timeout(this.checkMs),
        headers: { authorization: `Bearer ${token}`, origin: WEB_PLAYER_ORIGIN, referer: `${WEB_PLAYER_ORIGIN}/` },
      });
      if (response.body) await response.body.cancel();
      if (response.ok) return 'accepted';
      return response.status === 401 || response.status === 403 ? 'refused' : 'unknown';
    } catch (_) {
      return 'unknown';
    }
  }

  /** The web token to use now, or null. Read once more when the first try found none or Apple refused it. */
  async webToken() {
    for (let attempt = 0; attempt < 2 && !this.webRefused; attempt += 1) {
      const fresh = this.web && this.web.expiresAt >= this.nowS() + MIN_REMAINING_S;
      const found = fresh ? this.web : await this.prefetch();
      if (found && (await this.check(found.token)) !== 'refused') return found;
      this.webRefused = !!found && attempt === 1;
      this.web = null;
    }
    return null;
  }

  /**
   * Puts the token to use into a configure payload: the web player's, else the one the host sent, else none.
   * Returns { payload, info: { source, expiresInS? } }, or null when there is no token at all. The host already knows the
   * expiry of its own token, so only the web one comes with it.
   */
  async prepare(payload) {
    let timer;
    const outOfTime = new Promise((resolve) => {
      timer = setTimeout(resolve, this.budgetMs, null);
    });
    const web = await Promise.race([this.webToken(), outOfTime]);
    clearTimeout(timer);
    const token = web ? web.token : payload.developerToken;
    if (!token) return null;
    const source = web ? 'web' : 'stored';
    this.inUse = { token, source };
    this.reported = false;
    const info = web ? { source, expiresInS: Math.max(0, web.expiresAt - this.nowS()) } : { source };
    return { payload: { ...payload, developerToken: token }, info };
  }

  /**
   * An Apple API request was answered 401 or 403. That can also be about the listener's sign in, so Apple is asked about the
   * token alone. Resolves true once per configured token, when Apple refuses it. At most one question a minute.
   */
  async onRefusal() {
    const used = this.inUse;
    if (!used || this.reported || this.checking || this.now() - this.lastCheck < RECHECK_GAP_MS) return false;
    this.checking = true;
    this.lastCheck = this.now();
    try {
      if ((await this.check(used.token)) !== 'refused' || this.inUse !== used) return false;
      this.reported = true;
      if (used.source === 'web') this.web = null;
      return true;
    } finally {
      this.checking = false;
    }
  }
}

module.exports = { PAGE_URL, CHECK_URL, ISSUER, MIN_REMAINING_S, RECHECK_GAP_MS, scriptUrls, findToken, TokenKeeper };
