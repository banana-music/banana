// Asks a running token server for a token and asks Apple whether it takes it. The token is never printed.
//   node scripts/check.mjs https://tokens.example.com
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { TOKEN_PATH } from '../src/token.js';

const APPLE_TEST = 'https://api.music.apple.com/v1/test';
// The origin Banana's Apple player sends with this server's token.
const PLAYER_ORIGIN = 'banana-apple://player';
const get = (fetch, url, headers = {}) => fetch(url, { headers, redirect: 'error', signal: AbortSignal.timeout(10000) }).catch(() => null);

/** { ok, lines }: what the server and Apple said, without the token. */
export async function check(server, fetch = globalThis.fetch, nowS = Date.now() / 1000) {
  const answer = await get(fetch, server + TOKEN_PATH);
  if (!answer) return { ok: false, lines: ['The server did not answer.'] };
  const body = await answer.json().catch(() => null);
  if (answer.status !== 200) {
    const why = body && /^[a-z_]{1,30}$/.test(body.error) ? `, ${body.error}` : '';
    return { ok: false, lines: [`The server gave no token (${answer.status}${why}).`] };
  }
  let claims;
  try {
    claims = JSON.parse(Buffer.from(body.token.split('.')[1], 'base64url').toString('utf8'));
  } catch {
    return { ok: false, lines: ['The server answered without a token.'] };
  }
  const lines = [`The server gave a token, valid for ${Math.round((claims.exp - nowS) / 3600)} hours.`];
  const apple = await get(fetch, APPLE_TEST, { authorization: `Bearer ${body.token}`, origin: PLAYER_ORIGIN });
  if (!apple) return { ok: false, lines: [...lines, 'Apple did not answer. Try again later.'] };
  if (!apple.ok) return { ok: false, lines: [...lines, `Apple refused it (${apple.status}). Check the two IDs, and that the key has MusicKit switched on.`] };
  return { ok: true, lines: [...lines, 'Apple accepts it.'] };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const server = (process.argv[2] || '').replace(/\/$/, '');
  if (!/^https:\/\/[a-z0-9.-]+$/.test(server)) {
    console.error('Give the address of the server, such as https://tokens.example.com');
    process.exitCode = 1;
  } else {
    const { ok, lines } = await check(server);
    console.log(lines.join('\n'));
    if (!ok) process.exitCode = 1;
  }
}
