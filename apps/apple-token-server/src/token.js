// Signs short-lived Apple Music developer tokens. The private key stays in the APPLE_PRIVATE_KEY secret.
// Nothing here logs: no addresses, no tokens, no key.

// Banana restarts its Apple player to renew a token one hour before it ends, when nothing is playing (README, "Token life").
export const TOKEN_TTL_S = 12 * 3600;
// One signed token is handed out for this long, so a caller always gets at least 11 hours.
export const REUSE_S = 3600;

export const TOKEN_PATH = '/v1/token';
export const STATUS_PATH = '/v1/status';
const NAMES = ['APPLE_TEAM_ID', 'APPLE_KEY_ID', 'APPLE_PRIVATE_KEY'];
const ID_RE = /^[A-Z0-9]{10}$/;
const ORIGIN_RE = /^[a-z][a-z0-9+.-]*:\/\/[^/\s?#]+$/i;

// Per isolate. It is dropped when Cloudflare recycles the isolate and ignored once a secret changes.
let cache = null;

function reply(status, body, headers = {}) {
  return new Response(typeof body === 'string' ? body : JSON.stringify(body), {
    status,
    headers: {
      'content-type': typeof body === 'string' ? 'text/plain; charset=utf-8' : 'application/json; charset=utf-8',
      'cache-control': 'no-store',
      'x-content-type-options': 'nosniff',
      ...headers,
    },
  });
}

const fail = (status, error, message, headers) => reply(status, { error, message }, headers);

const base64url = (bytes) => btoa(String.fromCharCode(...new Uint8Array(bytes)))
  .replaceAll('+', '-').replaceAll('/', '_').replace(/=+$/, '');
const encode = (value) => base64url(new TextEncoder().encode(JSON.stringify(value)));

const text = (value) => (typeof value === 'string' ? value.trim() : '');
const looksLikeToken = (value) => /^(?:Bearer\s+)?eyJ/.test(value);

/** What is wrong with an ID, or null. */
function idProblem(value) {
  if (!value) return 'missing';
  if (looksLikeToken(value)) return 'this is a token, not an ID';
  return ID_RE.test(value) ? null : 'must be 10 capital letters and digits';
}

/** What is wrong with the pasted key when it could not be read. */
function keyProblem(value) {
  if (!value) return 'missing';
  if (looksLikeToken(value)) return 'this is a token, not a key; paste the text of the AuthKey .p8 file from Apple';
  return 'not a key this server can read; paste the whole text of the AuthKey .p8 file from Apple';
}

/**
 * The key of a pasted .p8 text: with its line breaks, with them lost or turned into spaces or \n, and with or without the
 * BEGIN and END lines. Null for anything else.
 */
async function readKey(value) {
  const body = value
    .replace(/^["']|["']$/g, '')
    .replace(/\\r|\\n/g, '\n')
    .replace(/-----(?:BEGIN|END) PRIVATE KEY-----/g, '')
    .replace(/\s/g, '');
  if (!/^[A-Za-z0-9+/]+={0,2}$/.test(body)) return null;
  try {
    const der = Uint8Array.from(atob(body), (c) => c.charCodeAt(0));
    return await crypto.subtle.importKey('pkcs8', der, { name: 'ECDSA', namedCurve: 'P-256' }, false, ['sign']);
  } catch {
    // The reason could quote the key, so it is not repeated.
    return null;
  }
}

/** The settings, and for each part what is wrong with it or null. The problems are fixed sentences without any value. */
async function readConfig(env) {
  const [teamId, keyId, privateKey] = NAMES.map((name) => text(env[name]));
  const key = privateKey && !looksLikeToken(privateKey) ? await readKey(privateKey) : null;
  const origins = text(env.ORIGINS).split(',').map((o) => o.trim()).filter(Boolean);
  const problems = {
    APPLE_TEAM_ID: idProblem(teamId),
    APPLE_KEY_ID: idProblem(keyId) ?? (keyId === teamId ? 'the same as APPLE_TEAM_ID; one of the two is wrong' : null),
    APPLE_PRIVATE_KEY: key ? null : keyProblem(privateKey),
  };
  if ((env.ORIGINS != null && typeof env.ORIGINS !== 'string') || !origins.every((o) => ORIGIN_RE.test(o))) problems.ORIGINS = 'must be origins with commas between them, or empty';
  return { teamId, keyId, key, origins, problems, ready: Object.values(problems).every((p) => p === null) };
}

async function sign({ teamId, keyId, key, origins }, nowS) {
  const claims = { iss: teamId, iat: nowS, exp: nowS + TOKEN_TTL_S };
  if (origins.length) claims.origin = origins;
  const input = `${encode({ alg: 'ES256', kid: keyId })}.${encode(claims)}`;
  // WebCrypto returns r || s, which is the signature form a JWT wants.
  const signature = await crypto.subtle.sign({ name: 'ECDSA', hash: 'SHA-256' }, key, new TextEncoder().encode(input));
  return { token: `${input}.${base64url(signature)}`, expiresAt: claims.exp };
}

/** A token, or null while the settings are not complete. */
async function tokenFor(env, nowS) {
  const secrets = JSON.stringify([...NAMES, 'ORIGINS'].map((name) => env[name] ?? ''));
  if (cache && cache.secrets === secrets && nowS >= cache.issuedAt && nowS - cache.issuedAt < REUSE_S) return cache.value;
  const config = await readConfig(env);
  if (!config.ready) return null;
  const value = await sign(config, nowS);
  cache = { secrets, issuedAt: nowS, value };
  return value;
}

/** Any value except "false" or "0" turns the server off, also one of Cloudflare's JSON type, such as true. */
const switchedOff = (env) => !['', 'false', '0'].includes(String(env.DISABLED ?? '').trim().toLowerCase());

/** Plain lines for the owner, who opens this address in a browser after adding the secrets. */
async function statusText(env) {
  const { problems, ready } = await readConfig(env);
  const lines = Object.entries(problems).map(([name, problem]) => `${name}: ${problem ?? 'ok'}`);
  if (switchedOff(env)) lines.push('DISABLED: the server is switched off');
  const last = ready && !switchedOff(env)
    ? 'Ready. This page cannot tell whether Apple accepts the key.'
    : 'Not ready. Banana gets no token from here.';
  return `${[...lines, '', last].join('\n')}\n`;
}

/**
 * What the limit counts by: an IPv4 address, or the first half of an IPv6 one, because one connection usually gets that whole
 * range and could otherwise ask from a new address each time.
 */
export function clientKey(ip) {
  if (!ip) return 'unknown';
  if (!ip.includes(':')) return ip;
  const mapped = /^::ffff:(\d+\.\d+\.\d+\.\d+)$/i.exec(ip);
  if (mapped) return mapped[1];
  const [head, tail] = ip.toLowerCase().split('::');
  const left = head ? head.split(':') : [];
  const right = tail ? tail.split(':') : [];
  const full = tail === undefined ? left : [...left, ...Array(Math.max(0, 8 - left.length - right.length)).fill('0'), ...right];
  return `${full.slice(0, 4).map((part) => part.replace(/^0+(?=.)/, '')).join(':')}::/64`;
}

export async function handle(request, env, nowMs) {
  const path = new URL(request.url).pathname;
  if (path !== TOKEN_PATH && path !== STATUS_PATH) return fail(404, 'not_found', `Only ${TOKEN_PATH} and ${STATUS_PATH} exist.`);
  if (request.method !== 'GET') return fail(405, 'method_not_allowed', 'Use GET.', { allow: 'GET' });
  // The address is only the counter's key. A missing or failing limiter refuses the request.
  try {
    const { success } = await env.PER_CLIENT.limit({ key: clientKey(request.headers.get('cf-connecting-ip')) });
    if (!success) return fail(429, 'rate_limited', 'Too many requests. Try again in a minute.', { 'retry-after': '60' });
  } catch {
    return fail(503, 'no_limiter', 'The rate limiter is not available.', { 'retry-after': '3600' });
  }
  if (path === STATUS_PATH) return reply(200, await statusText(env));
  if (switchedOff(env)) return fail(503, 'disabled', 'The token server is switched off.', { 'retry-after': '3600' });
  const value = await tokenFor(env, Math.floor(nowMs / 1000));
  if (!value) return fail(503, 'not_set_up', `The token server is not set up. ${STATUS_PATH} says what is missing.`, { 'retry-after': '3600' });
  return reply(200, value);
}
