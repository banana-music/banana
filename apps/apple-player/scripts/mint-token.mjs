// Mint an Apple Music (MusicKit) developer token on the owner's PC and hand it straight to Banana's token importer.
//
//   node scripts/mint-token.mjs --p8 <private key file> --team-id <10> --key-id <10> [--days 30] [--importer <banana-musickit-token.exe>]
//   env fallbacks: APPLE_P8_PATH, APPLE_TEAM_ID, APPLE_KEY_ID
//
// Claims follow Apple's "Generating developer tokens" page:
//   header   { alg: "ES256", kid: <10 character Key ID> }
//   payload  { iss: <10 character Team ID>, iat, exp }
// There is no `origin` claim: the helper page runs at banana-apple://player, which is not a web origin.
//
// Safety:
//   - the private key file is only read here, into a buffer that is wiped after use. It must not sit inside a git
//     working tree (this repo or any other) or in the folders shared with other agents, judged both by the path as
//     written and by its real location behind junctions, symlinks and subst drives;
//   - a default importer found in a folder other agents can write is refused; pass --importer to a trusted copy;
//   - stray arguments are refused without echoing them, in case they are a pasted token or key;
//   - the token is never printed, never written to a file and never put on a command line or in the environment. It goes
//     to the importer on stdin, and the importer stores it in Windows Credential Manager;
//   - the only output is the importer's own line ("stored, expires <date>"). Errors never contain key or token text.
import { spawnSync } from 'node:child_process';
import { createPrivateKey, createPublicKey, sign, verify } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

/** Apple's maximum developer token lifetime, in seconds (about 6 months). */
export const MAX_TTL_SECONDS = 15777000;
/** Stay clear of "exp more than 6 months after Apple's clock". */
export const SKEW_MARGIN_SECONDS = 3600;
export const DEFAULT_DAYS = 30;
/** Banana treats a token with less than 2 hours left as expired, so a shorter one is pointless. */
export const MIN_TTL_SECONDS = 3 * 3600;
const ID10 = /^[A-Z0-9]{10}$/;

export class MintError extends Error {}
const fail = (m) => {
  throw new MintError(m);
};

const b64url = (buf) => Buffer.from(buf).toString('base64url');
const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..', '..');

/**
 * The path as written and, when its folder exists, the same path with every junction, symlink and subst drive in the
 * folder resolved. A key reached through a junction into a git tree must be judged by where it really is.
 */
function pathsToCheck(p) {
  const full = path.resolve(p);
  const out = [full];
  try {
    out.push(path.join(fs.realpathSync.native(path.dirname(full)), path.basename(full)));
  } catch (_) {
    // The folder does not exist: the key cannot be read from there either, so the written path is all there is.
  }
  return out;
}

/** Why the path sits in a folder other agents can read or write, or null. */
function sharedPlace(full) {
  const lower = full.replace(/\\/g, '/').toLowerCase();
  if (lower.includes('/openbot/shared/') || lower.includes('/openbot/agents/')) return 'a folder shared with other agents';
  return null;
}

/** Why a private key file must not be used from this path, or null when the place is fine. */
export function unsafePlace(p) {
  for (const full of pathsToCheck(p)) {
    const shared = sharedPlace(full);
    if (shared) return shared;
    for (let dir = path.dirname(full); ; dir = path.dirname(dir)) {
      // A worktree has a .git file instead of a folder; both count.
      if (fs.existsSync(path.join(dir, '.git'))) return 'a git working tree';
      if (path.dirname(dir) === dir) break;
    }
  }
  return null;
}

function loadKey(p8Path, p8Pem) {
  // Read from a file as a Buffer, so the key text can be wiped once the key object exists.
  const fromFile = p8Pem === undefined;
  let pem = p8Pem;
  if (fromFile) {
    try {
      pem = fs.readFileSync(p8Path);
    } catch (_) {
      fail('could not read the private key file (check the path)');
    }
  }
  let key;
  try {
    const usable = (typeof pem === 'string' || Buffer.isBuffer(pem)) && pem.includes('BEGIN PRIVATE KEY');
    if (!usable) throw new Error('not pkcs8');
    key = createPrivateKey(pem);
  } catch (_) {
    return fail('that file is not a usable Apple private key');
  } finally {
    if (fromFile && Buffer.isBuffer(pem)) pem.fill(0);
  }
  if (key.asymmetricKeyType !== 'ec' || key.asymmetricKeyDetails.namedCurve !== 'prime256v1') {
    fail('the key is not an ES256 (P-256) key, so Apple would reject it');
  }
  return key;
}

/** Mints and self-checks a token. Returns it with its expiry; the caller must not print it. */
export function mintToken({ p8Path, p8Pem, teamId, keyId, ttlSeconds = DEFAULT_DAYS * 86400, now = Date.now() }) {
  if (!ID10.test(String(teamId || ''))) fail('the Team ID must be 10 capital letters or digits');
  if (!ID10.test(String(keyId || ''))) fail('the Key ID must be 10 capital letters or digits');
  const max = MAX_TTL_SECONDS - SKEW_MARGIN_SECONDS;
  if (!Number.isInteger(ttlSeconds) || ttlSeconds < MIN_TTL_SECONDS || ttlSeconds > max) {
    fail(`the lifetime must be between ${MIN_TTL_SECONDS} and ${max} seconds`);
  }
  const key = loadKey(p8Path, p8Pem);
  const iat = Math.floor(now / 1000);
  const header = { alg: 'ES256', kid: keyId };
  const payload = { iss: teamId, iat, exp: iat + ttlSeconds };
  const signingInput = `${b64url(JSON.stringify(header))}.${b64url(JSON.stringify(payload))}`;
  const signature = sign('sha256', Buffer.from(signingInput), { key, dsaEncoding: 'ieee-p1363' });
  if (signature.length !== 64) fail('unexpected signature length');
  const ok = verify('sha256', Buffer.from(signingInput), { key: createPublicKey(key), dsaEncoding: 'ieee-p1363' }, signature);
  if (!ok) fail('the minted token failed its own signature check');
  return { token: `${signingInput}.${b64url(signature)}`, expiresAt: new Date((iat + ttlSeconds) * 1000).toISOString() };
}

/**
 * The importer next to a local build of this repo: `{ command }`, or `{ refused }` when that build sits in a folder other
 * agents can write (they could replace the importer and receive the token), or null when there is no build.
 */
export function defaultImporter(root = repoRoot) {
  const exe = process.platform === 'win32' ? 'banana-musickit-token.exe' : 'banana-musickit-token';
  for (const profile of ['release', 'debug']) {
    const candidate = path.join(root, 'target', profile, exe);
    if (!fs.existsSync(candidate)) continue;
    for (const full of pathsToCheck(candidate)) {
      const shared = sharedPlace(full);
      if (shared) return { refused: shared };
    }
    return { command: candidate };
  }
  return null;
}

/** Sends the token to the importer on stdin. The importer's own output is returned for the caller to show. */
export function importToken(token, { command, args = [] }) {
  const input = Buffer.from(`${token}\n`, 'utf8');
  let r;
  try {
    r = spawnSync(command, args, { input, encoding: 'utf8', windowsHide: true, shell: false, timeout: 30000 });
  } finally {
    input.fill(0);
  }
  if (r.error) fail('could not start the token importer');
  // The importer never echoes its input; scrub anyway so nothing token-shaped can reach the console from here.
  const scrub = (s) => String(s || '').split(token).join('[token]');
  return { status: r.status, stdout: scrub(r.stdout), stderr: scrub(r.stderr) };
}

const OPTIONS = ['p8', 'team-id', 'key-id', 'days', 'importer'];

function parseArgs(argv) {
  const out = {};
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    // Never echo a stray value: it may be a pasted token or key.
    if (!a.startsWith('--')) fail('unexpected argument (its value is not shown). Options take the form --name value');
    const name = a.slice(2);
    if (!OPTIONS.includes(name)) {
      fail(/^[a-z][a-z-]{0,19}$/.test(name) ? `unknown option --${name}` : 'unknown option (its text is not shown)');
    }
    if (i + 1 >= argv.length) fail(`--${name} needs a value`);
    out[name] = argv[++i];
  }
  return out;
}

/** The command-line flow, with the importer injectable for tests. Returns the exit code. */
export function main(argv, { env = process.env, importer, write = (s) => process.stdout.write(s), writeErr = (s) => process.stderr.write(s), now } = {}) {
  const a = parseArgs(argv);
  const p8Path = a.p8 || env.APPLE_P8_PATH;
  const teamId = a['team-id'] || env.APPLE_TEAM_ID;
  const keyId = a['key-id'] || env.APPLE_KEY_ID;
  if (!p8Path) fail('missing --p8 (or APPLE_P8_PATH)');
  const bad = unsafePlace(p8Path);
  if (bad) fail(`the private key file is inside ${bad}. Move it to a private folder first`);
  const days = a.days === undefined ? DEFAULT_DAYS : Number(a.days);
  if (!Number.isFinite(days)) fail('--days must be a number');
  let target = importer || (a.importer ? { command: a.importer } : null);
  if (!target) {
    const found = defaultImporter();
    if (!found) fail('could not find banana-musickit-token. Build Banana first or pass --importer <path>');
    if (found.refused) fail(`the built banana-musickit-token sits in ${found.refused}. Pass --importer <path> to a copy you trust`);
    target = found;
  }
  const { token } = mintToken({ p8Path, teamId, keyId, ttlSeconds: Math.round(days * 86400), now });
  const r = importToken(token, target);
  if (r.stdout) write(r.stdout);
  if (r.stderr) writeErr(r.stderr);
  return r.status === 0 ? 0 : 3;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    process.exitCode = main(process.argv.slice(2));
  } catch (e) {
    process.stderr.write(`mint-token: ${e instanceof MintError ? e.message : 'failed'}\n`);
    process.exitCode = e instanceof MintError ? 2 : 1;
  }
}
