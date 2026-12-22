'use strict';
// The developer token of Apple's own web player, read from music.apple.com. When it cannot be used, a build with a token
// server asks it for a backup token, and the host's stored token is the last step.
// Pure: no Electron. `fetch` is injected (main.js passes one bound to an in-memory session with its own allowlist).
//
// Secret rules: a token lives only in the TokenKeeper and in the one configure message it is put into. It is never logged,
// never part of an error or a return value meant for the host, and never written to disk.
const { WEB_PLAYER_ORIGIN, PLAYER_ORIGIN } = require('./allowlist');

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
// With a token server the server is asked after this long, so it still fits inside the host's 20 s for a configure. When it has
// nothing to give, the web token gets the rest of its usual time.
const BACKUP_WEB_BUDGET_MS = 8000;
const SERVER_MS = 4000;
const SERVER_CHECK_MS = 3000;
const MAX_SERVER_BYTES = 8 * 1024;
const TOKEN_PATH = '/v1/token';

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

/** A token server's token, as { token, expiresAt }, or null. The issuer must be a team of its own, never the web player's. */
function readServerToken(text, nowS) {
  let token;
  try {
    token = JSON.parse(text).token;
  } catch (_) {
    return null;
  }
  if (typeof token !== 'string' || token.length > 4096 || (token.match(JWT_RE) || [])[0] !== token) return null;
  const [h, c] = token.split('.');
  const header = part(h);
  const claims = part(c);
  if (!header || !claims || header.alg !== 'ES256' || typeof header.kid !== 'string' || !header.kid) return null;
  if (typeof claims.iss !== 'string' || !/^[A-Z0-9]{10}$/.test(claims.iss) || claims.iss === ISSUER) return null;
  if (!Number.isInteger(claims.exp) || claims.exp < nowS + MIN_REMAINING_S || claims.exp > nowS + MAX_LIFETIME_S) return null;
  return { token, expiresAt: claims.exp };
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

/** What `promise` gives, or null when it takes longer than `ms`. */
async function within(promise, ms) {
  let timer;
  const outOfTime = new Promise((resolve) => {
    timer = setTimeout(resolve, ms, null);
  });
  const value = await Promise.race([promise, outOfTime]);
  clearTimeout(timer);
  return value;
}

class TokenKeeper {
  constructor({ fetch, now = Date.now, budgetMs = BUDGET_MS, askServerMs = BACKUP_WEB_BUDGET_MS, checkMs = CHECK_MS, server = null }) {
    this.fetch = fetch;
    this.server = server; // the token server's origin, or null when this build has none
    this.backup = null; // { token, expiresAt } once the server gave one: kept for the rest of this run
    this.serverRetryAt = 0;
    this.now = now;
    this.budgetMs = budgetMs;
    this.askServerMs = askServerMs;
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
  async check(token, source = 'web', ms = this.checkMs) {
    // The server's token is an official one, so it goes with the player's real origin.
    const from = source === 'server' ? { origin: PLAYER_ORIGIN } : { origin: WEB_PLAYER_ORIGIN, referer: `${WEB_PLAYER_ORIGIN}/` };
    try {
      const response = await this.fetch(CHECK_URL, {
        signal: AbortSignal.timeout(ms),
        headers: { authorization: `Bearer ${token}`, ...from },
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
   * The token server's token, or null: no server, no answer in time, an answer of 429, 503 or anything else that is not a
   * usable token, or a token Apple refuses. After a 429 or 503 the server is left alone for as long as it asks.
   */
  async serverToken() {
    if (!this.server) return null;
    if (this.backup && this.backup.expiresAt >= this.nowS() + MIN_REMAINING_S) return this.backup;
    this.backup = null;
    if (this.now() < this.serverRetryAt) return null;
    let found = null;
    try {
      const response = await this.fetch(this.server + TOKEN_PATH, { signal: AbortSignal.timeout(SERVER_MS), redirect: 'error' });
      if (response.status === 429 || response.status === 503) {
        const seconds = Number(response.headers.get('retry-after'));
        this.serverRetryAt = this.now() + 1000 * (seconds > 0 ? Math.min(seconds, 3600) : 60);
      }
      const text = await boundedText(response, MAX_SERVER_BYTES);
      if (!response.ok && response.body) await response.body.cancel();
      found = text === null ? null : readServerToken(text, this.nowS());
    } catch (_) {
      return null;
    }
    if (!found || (await this.check(found.token, 'server', SERVER_CHECK_MS)) === 'refused') return null;
    this.backup = found;
    return found;
  }

  /**
   * Puts the token to use into a configure payload: the web player's, else the token server's, else the one the host sent,
   * else none. A run that once used the server's token stays with it, so a page made again does not change the issuer.
   * Returns { payload, info: { source, expiresInS? } }, or null when there is no token at all. The host already knows the
   * expiry of its own token, so only the web one comes with it.
   */
  async prepare(payload) {
    let web = null;
    let server = this.backup ? await this.serverToken() : null;
    if (!server) {
      const began = performance.now();
      const search = this.webToken();
      web = await within(search, this.server ? this.askServerMs : this.budgetMs);
      if (!web) server = await this.serverToken();
      const left = this.budgetMs - (performance.now() - began);
      // With no time left this still takes a web token that came while the server was asked.
      if (!web && !server) web = await within(search, Math.max(0, left));
    }
    const found = web || server;
    const token = found ? found.token : payload.developerToken;
    if (!token) return null;
    const source = web ? 'web' : server ? 'server' : 'stored';
    this.inUse = { token, source };
    this.reported = false;
    const info = found ? { source, expiresInS: Math.max(0, found.expiresAt - this.nowS()) } : { source };
    // Only Apple's web player token can read its editorial host, so the page is told not to try with the server's.
    return { payload: { ...payload, developerToken: token, ...(source === 'server' ? { editorial: false } : {}) }, info };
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
      if ((await this.check(used.token, used.source)) !== 'refused' || this.inUse !== used) return false;
      this.reported = true;
      if (used.source === 'web') this.web = null;
      if (used.source === 'server') this.backup = null;
      return true;
    } finally {
      this.checking = false;
    }
  }
}

module.exports = {
  PAGE_URL, CHECK_URL, TOKEN_PATH, ISSUER, MIN_REMAINING_S, RECHECK_GAP_MS, scriptUrls, findToken, readServerToken, TokenKeeper,
};
