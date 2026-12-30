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
//     written and by its real location behind junctions, file symlinks and subst drives. A file that cannot be
//     resolved, or that has other names (hard links), is refused, and the resolved file is the one that is read;
//   - the importer, the default one or one given with --importer (the path of an existing file, extension included, not
//     a name looked up on PATH or completed to .exe), gets the same checks: it is refused in a folder other agents can
//     write, also behind a junction or file link, and the resolved file is the one launched. On Windows that file must be
//     a .exe, since Windows launches name.com or name.exe for any other name. It may have one second name, the copy
//     cargo keeps beside it in deps/ (same file id), and no other;
//   - stray arguments are refused without echoing them, in case they are a pasted token or key;
//   - the token is never printed, never written to a file and never put on a command line or in the environment. It goes
//     to the importer on stdin, and the importer stores it in Windows Credential Manager, or on a Mac in Banana's data folder;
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

const UNRESOLVED = 'a path that cannot be resolved to a real file';
const HARD_LINKED = 'a file that has other names (hard links), so it may also live somewhere else';
const NOT_EXE = 'a file without the .exe extension, so Windows could launch a different file in its place';

const WIN = process.platform === 'win32';
/** The name cargo gives the importer's copy in target/<profile>/deps/: no hash on Windows (MSVC), a 16 hex hash elsewhere. */
const CARGO_TWIN = new RegExp(`^banana_musickit_token(-[0-9a-f]{16})?${WIN ? '\\.exe' : ''}$`);
const samePath = (a, b) => (WIN ? a.toLowerCase() === b.toLowerCase() : a === b);

/**
 * True when the second name of the file at `real` (already resolved, `st` its bigint stat) is the copy cargo itself keeps
 * in the deps/ folder beside it: exactly two names, the deps/ folder is a real folder there (not a junction elsewhere),
 * and exactly one regular file in it under the cargo name has the same file id on the same volume. Anything else, or any
 * error, is false, so the caller keeps refusing.
 */
function onlyCargoTwin(real, st) {
  if (st.nlink !== 2n || st.ino === 0n) return false;
  try {
    const deps = path.join(path.dirname(real), 'deps');
    if (!samePath(fs.realpathSync.native(deps), deps)) return false;
    const twins = fs.readdirSync(deps).filter((name) => {
      if (!CARGO_TWIN.test(name)) return false;
      const t = fs.lstatSync(path.join(deps, name), { bigint: true });
      return t.isFile() && t.ino === st.ino && t.dev === st.dev;
    });
    return twins.length === 1;
  } catch (_) {
    return false;
  }
}

/**
 * Where a path really leads. For an existing file the whole path is resolved (`real`), so a file symlink, a junction or a
 * subst drive anywhere in it cannot hide the real location; if that fails, `problem` says so and the caller must refuse
 * (fail closed). For a missing file only the folder can be resolved; the file cannot be read from there anyway.
 * `cargoTwin` (importers only) lets a file keep the one extra name cargo gives it in deps/; key files never get that.
 */
function locate(p, { cargoTwin = false } = {}) {
  const written = path.resolve(p);
  if (fs.existsSync(written)) {
    try {
      const real = fs.realpathSync.native(written);
      // A hard link is the same file under another name, possibly inside a repo or a shared folder. It cannot be followed,
      // so a file with more than one name is refused, except for an importer whose only other name is cargo's own copy.
      const st = fs.statSync(real, { bigint: true });
      if (st.nlink > 1n && !(cargoTwin && onlyCargoTwin(real, st))) return { written, real, problem: HARD_LINKED };
      return { written, real, problem: null };
    } catch (_) {
      return { written, real: null, problem: UNRESOLVED };
    }
  }
  try {
    return { written, real: path.join(fs.realpathSync.native(path.dirname(written)), path.basename(written)), problem: null };
  } catch (_) {
    return { written, real: null, problem: null };
  }
}

/** Why the path sits in a folder other agents can read or write, or null. */
function sharedPlace(full) {
  const lower = full.replace(/\\/g, '/').toLowerCase();
  if (lower.includes('/openbot/shared/') || lower.includes('/openbot/agents/')) return 'a folder shared with other agents';
  return null;
}

/** Why a file at `full` would be unsafe: inside a shared folder or a git working tree. */
function placeProblem(full) {
  const shared = sharedPlace(full);
  if (shared) return shared;
  for (let dir = path.dirname(full); ; dir = path.dirname(dir)) {
    // A worktree has a .git file instead of a folder; both count.
    if (fs.existsSync(path.join(dir, '.git'))) return 'a git working tree';
    if (path.dirname(dir) === dir) break;
  }
  return null;
}

/** Checks a key file path, as written and as resolved. Returns `{ problem }` or `{ path }`, the real path to read. */
export function checkKeyPath(p) {
  const loc = locate(p);
  for (const full of [loc.written, loc.real]) {
    const problem = full && placeProblem(full);
    if (problem) return { problem };
  }
  if (loc.problem) return { problem: loc.problem };
  return { path: loc.real || loc.written };
}

/** Why a private key file must not be used from this path, or null when the place is fine. */
export function unsafePlace(p) {
  return checkKeyPath(p).problem || null;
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
 * Checks an importer path, as written and as resolved: `{ command }`, the resolved file to launch (so the program that runs
 * is the one that was checked), or `{ refused }` when it sits in a folder other agents can write (they could replace it and
 * receive the token), cannot be resolved, or has a second name other than cargo's deps/ copy. The path must name an
 * existing regular file exactly: a missing path or a folder is refused, so Windows never completes it to a .com or .exe
 * that was not checked.
 */
export function resolveImporter(p) {
  const loc = locate(p, { cargoTwin: true });
  for (const full of [loc.written, loc.real]) {
    const shared = full && sharedPlace(full);
    if (shared) return { refused: shared };
  }
  if (loc.problem) return { refused: loc.problem };
  if (!isExistingFile(loc)) return { refused: UNRESOLVED };
  // On Windows an extensionless path is launched as name.com or name.exe, even when the bare file exists; only a name
  // with an extension is launched as written. So the file that runs is the one checked only when it is a .exe.
  if (WIN && path.extname(loc.real).toLowerCase() !== '.exe') return { refused: NOT_EXE };
  return { command: loc.real };
}

/** True when the written path exists and resolves to a regular file. Any error is false. */
function isExistingFile(loc) {
  try {
    return Boolean(loc.real) && fs.existsSync(loc.written) && fs.statSync(loc.real).isFile();
  } catch (_) {
    return false;
  }
}

/**
 * The importer next to a local build of this repo, checked by resolveImporter, or null when there is no build.
 */
export function defaultImporter(root = repoRoot) {
  const exe = WIN ? 'banana-musickit-token.exe' : 'banana-musickit-token';
  for (const profile of ['release', 'debug']) {
    const candidate = path.join(root, 'target', profile, exe);
    if (fs.existsSync(candidate)) return resolveImporter(candidate);
  }
  return null;
}

/** The user-facing sentence for a refused importer. The path is not repeated: it may be a pasted secret. */
function importerRefusal(problem, flag) {
  const what = flag ? 'the importer given with --importer is refused' : 'the built banana-musickit-token is refused';
  const fix = flag ? 'Use a copy in a private folder' : 'Pass --importer <path> to a copy you trust';
  const isFileProblem = problem === UNRESOLVED || problem === HARD_LINKED || problem === NOT_EXE;
  return isFileProblem ? `${what}: it is ${problem}. ${fix}` : `${what}: it sits in ${problem}. ${fix}`;
}

/** The user-facing sentence for a refused key file. */
function keyRefusal(problem) {
  return problem === UNRESOLVED || problem === HARD_LINKED
    ? `the private key file is refused: it is ${problem}. Copy it to a private folder first`
    : `the private key file is inside ${problem}. Move it to a private folder first`;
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
  const key = checkKeyPath(p8Path);
  if (key.problem) fail(keyRefusal(key.problem));
  const days = a.days === undefined ? DEFAULT_DAYS : Number(a.days);
  if (!Number.isFinite(days)) fail('--days must be a number');
  let target = importer;
  if (!target) {
    const found = a.importer ? resolveImporter(a.importer) : defaultImporter();
    if (!found) fail('could not find banana-musickit-token. Build Banana first or pass --importer <path>');
    if (found.refused) fail(importerRefusal(found.refused, Boolean(a.importer)));
    target = found;
  }
  // Read the resolved file, the one that was checked, not the alias that was written.
  const { token } = mintToken({ p8Path: key.path, teamId, keyId, ttlSeconds: Math.round(days * 86400), now });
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
