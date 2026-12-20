const API = 'https://api.soundcloud.com';
const TOKEN_URL = 'https://secure.soundcloud.com/oauth/token';
const REDIRECT_URI = 'banana://soundcloud/callback';
const PRIVATE = new Set(['/me', '/me/playlists', '/me/likes/tracks', '/disconnect']);
const ID_PATH = /^\/(tracks|playlists)\/(soundcloud:(?:tracks|playlists):[0-9]{1,20})$/;
const RATE_HEADERS = ['retry-after', 'x-ratelimit-limit', 'x-ratelimit-remaining', 'x-ratelimit-reset'];

function json(body, status = 200, extra = {}) {
  return Response.json(body, {
    status,
    headers: { 'Cache-Control': 'no-store', 'X-Content-Type-Options': 'nosniff', ...extra },
  });
}

function error(status, code, headers) {
  return json({ error: code }, status, headers);
}

function status(env) {
  const available = Boolean(env.SOUNDCLOUD_CLIENT_ID && env.SOUNDCLOUD_CLIENT_SECRET);
  return json({ available, ...(available && {
    clientId: env.SOUNDCLOUD_CLIENT_ID, redirectUri: REDIRECT_URI,
  }) });
}

function resourcePath(path) {
  const match = ID_PATH.exec(path);
  return Boolean(match && match[2].startsWith('soundcloud:' + match[1] + ':'));
}

function permalink(input) {
  if (typeof input !== 'string' || input.length > 512) return;
  try {
    const url = new URL(input);
    if (url.origin !== 'https://soundcloud.com' || url.username || url.password ||
        url.search || url.hash ||
        !/^\/[\w-]+\/(?:sets\/)?[\w-]+\/?$/.test(url.pathname)) return;
    return url.href;
  } catch {
    return;
  }
}

function apiRequest(url, method) {
  const path = url.pathname;
  if (method === 'POST' && path === '/disconnect') return new URL(path, API);
  if (method !== 'GET') return;
  if (path === '/search') {
    const q = url.searchParams.get('q')?.trim();
    if (!q || q.length > 120) return;
    const target = new URL('/tracks', API);
    target.search = new URLSearchParams({ q, access: 'playable', limit: '25' });
    return target;
  }
  if (path === '/resolve') {
    const link = permalink(url.searchParams.get('url'));
    if (!link) return;
    const target = new URL(path, API);
    target.searchParams.set('url', link);
    return target;
  }
  if (path === '/me' || resourcePath(path)) return new URL(path, API);
  if (path === '/me/playlists' || path === '/me/likes/tracks') {
    const target = new URL(path, API);
    target.searchParams.set('limit', '50');
    target.searchParams.set('linked_partitioning', 'true');
    if (path === '/me/playlists') target.searchParams.set('show_tracks', 'false');
    return target;
  }
}

async function readJson(message, max) {
  if (!message.body) throw new Error('Missing body');
  const reader = message.body.getReader();
  const decoder = new TextDecoder();
  let size = 0;
  let text = '';
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      size += value.byteLength;
      if (size > max) throw new Error('Body too large');
      text += decoder.decode(value, { stream: true });
    }
    return JSON.parse(text + decoder.decode());
  } finally {
    await reader.cancel();
  }
}

function fetchOptions(options) {
  return { ...options, redirect: 'manual', signal: AbortSignal.timeout(8000) };
}

async function tokenRequest(env, grant, fields = {}) {
  const form = new URLSearchParams({ grant_type: grant, ...fields });
  const headers = { Accept: 'application/json', 'Content-Type': 'application/x-www-form-urlencoded' };
  if (grant === 'client_credentials') {
    headers.Authorization = 'Basic ' + btoa(env.SOUNDCLOUD_CLIENT_ID + ':' + env.SOUNDCLOUD_CLIENT_SECRET);
  } else {
    form.set('client_id', env.SOUNDCLOUD_CLIENT_ID);
    form.set('client_secret', env.SOUNDCLOUD_CLIENT_SECRET);
  }
  const response = await fetch(TOKEN_URL, fetchOptions({ method: 'POST', headers, body: form }));
  if (!response.ok) {
    await response.body?.cancel();
    return { status: response.status };
  }
  const value = await readJson(response, 16384);
  if (!isToken(value.access_token) || !isToken(value.refresh_token) ||
      !Number.isSafeInteger(value.expires_in) || value.expires_in <= 0) {
    throw new Error('Invalid token response');
  }
  return { tokens: { access_token: value.access_token, refresh_token: value.refresh_token,
    expires_in: value.expires_in } };
}

function isToken(value) {
  return typeof value === 'string' && value.length <= 4096 && /^[A-Za-z0-9._~+\/=-]+$/.test(value);
}

function item(value) {
  const link = permalink(value?.permalink_url);
  const urn = value?.urn;
  const title = value?.title;
  const uploader = value?.user?.username;
  if (!link || typeof urn !== 'string' || !/^soundcloud:(tracks|playlists):\d{1,20}$/.test(urn) ||
      value.sharing === 'private' || value.embeddable_by === 'none' ||
      typeof title !== 'string' || !title.trim() ||
      typeof uploader !== 'string' || !uploader.trim()) return;
  return { urn, permalink: link, title: title.slice(0, 256), uploader: uploader.slice(0, 256),
    durationMs: Number.isSafeInteger(value.duration) && value.duration > 0 ? value.duration : 0 };
}

function collection(value, limit) {
  const rows = Array.isArray(value) ? value : value?.collection;
  if (!Array.isArray(rows)) throw new Error('Invalid collection');
  return { items: rows.slice(0, limit).map(row => item(row?.track ?? row)).filter(Boolean),
    more: Boolean(value?.next_href) || rows.length > limit };
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (request.method === 'GET' && url.pathname === '/v1/status') return status(env);
    if (!url.pathname.startsWith('/v1/') || request.url.length > 1024) return error(404, 'notFound');
    if (!env.SOUNDCLOUD_CLIENT_ID || !env.SOUNDCLOUD_CLIENT_SECRET) return error(503, 'disabled');
    try {
      const ip = request.headers.get('CF-Connecting-IP') ?? 'local';
      if (!(await env.PER_IP.limit({ key: ip })).success) return error(429, 'rateLimited', { 'Retry-After': '60' });
      return await env.APP.get(env.APP.idFromName('soundcloud')).fetch(request);
    } catch {
      return error(503, 'unavailable');
    }
  },
};

export class App {
  constructor(state, env) {
    this.state = state;
    this.env = env;
  }

  async reserve(key, limit, windowMs) {
    return this.state.storage.transaction(async storage => {
      const now = Date.now();
      const times = (await storage.get(key) ?? []).filter(time => time > now - windowMs);
      if (times.length >= limit) return Math.ceil((times[0] + windowMs - now) / 1000);
      await storage.put(key, [...times, now]);
      return 0;
    });
  }

  async appToken() {
    return this.state.blockConcurrencyWhile(async () => {
      const now = Date.now();
      const storage = this.state.storage;
      const saved = await storage.get('token');
      if (saved && saved.clientId === this.env.SOUNDCLOUD_CLIENT_ID && saved.expiresAt > now + 60000) {
        return saved.access_token;
      }
      if ((await storage.get('tokenRetryAt') ?? 0) > now) return;
      await storage.put('tokenRetryAt', now + 60000);
      const refresh = saved?.clientId === this.env.SOUNDCLOUD_CLIENT_ID && saved.refresh_token;
      let result = refresh && await tokenRequest(this.env, 'refresh_token', { refresh_token: refresh });
      if (!result || result.status === 400 || result.status === 401) {
        if (await this.reserve('tokenMints', 20, 12 * 60 * 60 * 1000)) return;
        result = await tokenRequest(this.env, 'client_credentials');
      }
      if (!result.tokens) return;
      const token = { ...result.tokens, clientId: this.env.SOUNDCLOUD_CLIENT_ID,
        expiresAt: now + result.tokens.expires_in * 1000 };
      await storage.put('token', token);
      await storage.delete('tokenRetryAt');
      return token.access_token;
    });
  }

  async userToken(request, path) {
    if (request.method !== 'POST') return error(404, 'notFound');
    let body;
    try {
      body = await readJson(request, 8192);
    } catch {
      return error(400, 'invalidRequest');
    }
    const exchange = path === '/oauth/exchange';
    if (exchange ? !isToken(body?.code) || typeof body?.verifier !== 'string' ||
        !/^[A-Za-z0-9._~-]{43,128}$/.test(body.verifier) : !isToken(body?.refreshToken)) {
      return error(400, 'invalidRequest');
    }
    const delay = await this.reserve('oauth', 20, 60000);
    if (delay) return error(429, 'rateLimited', { 'Retry-After': String(delay) });
    const result = exchange
      ? await tokenRequest(this.env, 'authorization_code',
        { code: body.code, code_verifier: body.verifier, redirect_uri: REDIRECT_URI })
      : await tokenRequest(this.env, 'refresh_token', { refresh_token: body.refreshToken });
    if (result.tokens) return json(result.tokens);
    if (result.status === 400 || result.status === 401) return error(401, 'authorizationFailed');
    if (result.status === 429) return error(429, 'rateLimited');
    return error(502, 'upstreamError');
  }

  async fetch(request) {
    const url = new URL(request.url);
    const path = url.pathname.slice(3);
    if (path === '/oauth/exchange' || path === '/oauth/refresh') return this.userToken(request, path);
    if (path.startsWith('//') || path.includes('\\')) return error(400, 'invalidRequest');
    url.pathname = path;
    const target = apiRequest(url, request.method);
    if (!target) return error(400, 'invalidRequest');
    const account = PRIVATE.has(path);
    const provided = request.headers.get('Authorization')?.match(/^Bearer (.+)$/)?.[1];
    if (account && !isToken(provided)) return error(401, 'authorizationRequired');
    const token = account ? provided : await this.appToken();
    if (!token) return error(503, 'unavailable');
    const headers = { Accept: 'application/json', Authorization: 'OAuth ' + token };
    const options = fetchOptions({ method: request.method, headers });
    const response = await this.readApi(target, options, path);
    return response;
  }

  async readApi(target, options, path) {
    const group = path === '/search' ? 'search' : path === '/me/likes/tracks' ? 'likes' : 'catalog';
    const cooldownKey = 'cooldown:' + group;
    const cooldown = await this.state.storage.get(cooldownKey) ?? 0;
    if (cooldown > Date.now()) {
      return error(429, 'rateLimited', { 'Retry-After': String(Math.ceil((cooldown - Date.now()) / 1000)) });
    }
    for (let hop = 0; hop < 2; hop++) {
      const delay = await this.reserve('reads', 40, 60000);
      if (delay) return error(429, 'rateLimited', { 'Retry-After': String(delay) });
      const response = await fetch(target, options);
      const limits = Object.fromEntries(RATE_HEADERS.flatMap(name => {
        const value = response.headers.get(name);
        return value && /^\d+$/.test(value) ? [[name, value]] : [];
      }));
      if (response.status === 429 || limits['x-ratelimit-remaining'] === '0') {
        const now = Date.now();
        const reset = Number(limits['x-ratelimit-reset'] ?? 0) * 1000;
        const retry = Number(limits['retry-after'] ?? 0) * 1000;
        const until = Math.max(reset, now + retry, now + 1000);
        await this.state.storage.put(cooldownKey, Math.min(until, now + 24 * 60 * 60 * 1000));
      }
      if (hop === 0 && path === '/resolve' && [301, 302, 303, 307, 308].includes(response.status)) {
        const location = response.headers.get('Location');
        await response.body?.cancel();
        if (!location) return error(502, 'upstreamError', limits);
        const next = new URL(location, API);
        const nextPath = decodeURIComponent(next.pathname);
        if (next.origin !== API || next.username || next.password || !resourcePath(nextPath)) {
          return error(502, 'upstreamError', limits);
        }
        target = new URL(nextPath, API);
        continue;
      }
      if (!response.ok) {
        await response.body?.cancel();
        const status = [404, 429].includes(response.status) ||
          (PRIVATE.has(path) && [400, 401, 403].includes(response.status)) ? response.status : 502;
        return error(status, status === 429 ? 'rateLimited' : 'upstreamError', limits);
      }
      if (path === '/disconnect') {
        await response.body?.cancel();
        return json({ disconnected: true }, 200, limits);
      }
      const value = await readJson(response, 1024 * 1024);
      if (path === '/me') {
        const username = typeof value?.username === 'string' ? value.username.slice(0, 256) : '';
        return username ? json({ username }, 200, limits) : error(502, 'upstreamError', limits);
      }
      if (path === '/search' || path.startsWith('/me/')) return json(collection(value, 50), 200, limits);
      const entry = item(value);
      if (!entry) return error(404, 'unavailable', limits);
      if (entry.urn.startsWith('soundcloud:playlists:') && Array.isArray(value.tracks)) {
        entry.tracks = collection(value.tracks, 200);
      }
      return json(entry, 200, limits);
    }
    return error(502, 'upstreamError');
  }
}
