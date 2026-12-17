// Tests for scripts/mint-token.mjs. Every key here is generated for the test; no real Apple key or token is used.
import test from 'node:test';
import assert from 'node:assert/strict';
import { generateKeyPairSync, verify } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  mintToken,
  unsafePlace,
  importToken,
  defaultImporter,
  main,
  MintError,
  MAX_TTL_SECONDS,
  SKEW_MARGIN_SECONDS,
  MIN_TTL_SECONDS,
  DEFAULT_DAYS,
} from '../scripts/mint-token.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const cli = path.join(here, '..', 'scripts', 'mint-token.mjs');
const { privateKey, publicKey } = generateKeyPairSync('ec', { namedCurve: 'prime256v1' });
const pem = privateKey.export({ type: 'pkcs8', format: 'pem' });
const TEAM = 'ABCDE12345';
const KEY = 'KEYID12345';
const NOW = Date.UTC(2026, 11, 17, 12, 0, 0);

const decode = (part) => JSON.parse(Buffer.from(part, 'base64url').toString());

/** A private temp folder outside any git tree, removed after the test. */
function privateDir(t) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'mint-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  assert.equal(unsafePlace(path.join(dir, 'k.p8')), null, 'the temp folder must count as private');
  return dir;
}

/** A fake importer: a node script that reads stdin and records what it got, standing in for banana-musickit-token. */
function fakeImporter(dir, { status = 0 } = {}) {
  const got = path.join(dir, 'got.txt');
  const script = path.join(dir, 'importer.cjs');
  fs.writeFileSync(
    script,
    `let s='';process.stdin.on('data',d=>s+=d);process.stdin.on('end',()=>{require('fs').writeFileSync(${JSON.stringify(got)},s);` +
      `process.stdout.write(${status} === 0 ? 'stored, expires 2027-01-16 12:00 UTC\\n' : '');` +
      `if (${status} !== 0) process.stderr.write('banana-musickit-token: not stored: test\\n');process.exit(${status});});`,
  );
  return { importer: { command: process.execPath, args: [script] }, got };
}

test('claims follow Apple with no origin: alg ES256, kid, iss, iat, exp only', () => {
  const { token } = mintToken({ p8Pem: pem, teamId: TEAM, keyId: KEY, now: NOW, origin: 'ignored' });
  const [h, p] = token.split('.').slice(0, 2).map(decode);
  assert.deepEqual(h, { alg: 'ES256', kid: KEY });
  assert.deepEqual(Object.keys(p), ['iss', 'iat', 'exp']);
  assert.equal(p.iss, TEAM);
  assert.equal(p.iat, Math.floor(NOW / 1000));
  assert.ok(!('origin' in p));
});

test('the default lifetime is 30 days', () => {
  assert.equal(DEFAULT_DAYS, 30);
  const { token } = mintToken({ p8Pem: pem, teamId: TEAM, keyId: KEY, now: NOW });
  const p = decode(token.split('.')[1]);
  assert.equal(p.exp - p.iat, 30 * 86400);
});

test('the signature is a 64 byte ES256 value that verifies with the public key', () => {
  const { token } = mintToken({ p8Pem: pem, teamId: TEAM, keyId: KEY, now: NOW });
  const [a, b, sig] = token.split('.');
  const raw = Buffer.from(sig, 'base64url');
  assert.equal(raw.length, 64);
  assert.equal(verify('sha256', Buffer.from(`${a}.${b}`), { key: publicKey, dsaEncoding: 'ieee-p1363' }, raw), true);
});

test('the lifetime stays between 3 hours and Apple\'s maximum with a clock margin', () => {
  const max = MAX_TTL_SECONDS - SKEW_MARGIN_SECONDS;
  assert.doesNotThrow(() => mintToken({ p8Pem: pem, teamId: TEAM, keyId: KEY, ttlSeconds: max }));
  assert.doesNotThrow(() => mintToken({ p8Pem: pem, teamId: TEAM, keyId: KEY, ttlSeconds: MIN_TTL_SECONDS }));
  for (const ttl of [MAX_TTL_SECONDS, max + 1, MIN_TTL_SECONDS - 1, 60, 0, -5, 1.5, NaN]) {
    assert.throws(() => mintToken({ p8Pem: pem, teamId: TEAM, keyId: KEY, ttlSeconds: ttl }), MintError, String(ttl));
  }
});

test('team and key ids must be 10 capital letters or digits', () => {
  for (const bad of ['', 'abcde12345', 'ABCDE1234', 'ABCDE123456', 'ABCDE-2345', undefined, 5]) {
    assert.throws(() => mintToken({ p8Pem: pem, teamId: bad, keyId: KEY }), MintError);
    assert.throws(() => mintToken({ p8Pem: pem, teamId: TEAM, keyId: bad }), MintError);
  }
});

test('wrong keys are refused without leaking key text', () => {
  const rsa = generateKeyPairSync('rsa', { modulusLength: 2048 }).privateKey.export({ type: 'pkcs8', format: 'pem' });
  const p384 = generateKeyPairSync('ec', { namedCurve: 'secp384r1' }).privateKey.export({ type: 'pkcs8', format: 'pem' });
  for (const bad of [rsa, p384, 'not a key', pem.slice(0, 80)]) {
    try {
      mintToken({ p8Pem: bad, teamId: TEAM, keyId: KEY });
      assert.fail('should throw');
    } catch (e) {
      assert.ok(e instanceof MintError);
      assert.ok(!e.message.includes('BEGIN'));
      assert.ok(!e.message.includes(pem.split('\n')[1]));
    }
  }
});

test('unsafePlace flags git trees, worktrees and the shared agent folders', (t) => {
  assert.match(unsafePlace('C:/Users/x/OpenBot/Shared/keys/AuthKey.p8'), /shared/);
  assert.match(unsafePlace('C:/Users/x/OpenBot/Agents/a/AuthKey.p8'), /shared/);
  assert.ok(unsafePlace(path.join(here, 'AuthKey.p8')), 'inside this repo');
  const dir = privateDir(t);
  fs.mkdirSync(path.join(dir, 'repo', 'sub'), { recursive: true });
  fs.mkdirSync(path.join(dir, 'repo', '.git'));
  assert.equal(unsafePlace(path.join(dir, 'repo', 'sub', 'k.p8')), 'a git working tree');
  fs.mkdirSync(path.join(dir, 'wt'));
  fs.writeFileSync(path.join(dir, 'wt', '.git'), 'gitdir: elsewhere\n');
  assert.equal(unsafePlace(path.join(dir, 'wt', 'k.p8')), 'a git working tree');
});

test('the token reaches the importer on stdin only, and the console shows only the importer line', (t) => {
  const dir = privateDir(t);
  const p8 = path.join(dir, 'AuthKey_TEST.p8');
  fs.writeFileSync(p8, pem);
  const { importer, got } = fakeImporter(dir);
  let out = '';
  let err = '';
  const code = main(['--p8', p8, '--team-id', TEAM, '--key-id', KEY, '--days', '45'], {
    importer,
    env: {},
    write: (s) => (out += s),
    writeErr: (s) => (err += s),
  });
  assert.equal(code, 0);
  const token = fs.readFileSync(got, 'utf8').trim();
  assert.equal(token.split('.').length, 3);
  const p = decode(token.split('.')[1]);
  assert.equal(p.exp - p.iat, 45 * 86400);
  assert.equal(out, 'stored, expires 2027-01-16 12:00 UTC\n');
  assert.equal(err, '');
  for (const part of token.split('.')) {
    assert.ok(!out.includes(part) && !err.includes(part));
  }
  assert.ok(!importer.args.some((arg) => arg.includes(token)), 'never on the command line');
});

test('an importer failure is reported with its own text and a non-zero exit', (t) => {
  const dir = privateDir(t);
  const p8 = path.join(dir, 'AuthKey_TEST.p8');
  fs.writeFileSync(p8, pem);
  const { importer } = fakeImporter(dir, { status: 2 });
  let err = '';
  const code = main(['--p8', p8, '--team-id', TEAM, '--key-id', KEY], { importer, env: {}, write: () => {}, writeErr: (s) => (err += s) });
  assert.equal(code, 3);
  assert.match(err, /not stored/);
});

test('importToken scrubs the token if an importer ever echoed it', (t) => {
  const dir = privateDir(t);
  const script = path.join(dir, 'echo.cjs');
  fs.writeFileSync(script, "process.stdin.pipe(process.stdout);");
  const r = importToken('aaa.bbb.ccc', { command: process.execPath, args: [script] });
  assert.equal(r.stdout.trim(), '[token]');
});

test('CLI refusals: no key, a key inside the repo, unknown options, never printing a token', (t) => {
  const run = (args) => spawnSync(process.execPath, [cli, ...args], { encoding: 'utf8', env: { PATH: process.env.PATH } });
  let r = run(['--team-id', TEAM, '--key-id', KEY]);
  assert.equal(r.status, 2);
  assert.match(r.stderr, /missing --p8/);

  const inRepo = path.join(here, 'AuthKey_INREPO.p8');
  r = run(['--p8', inRepo, '--team-id', TEAM, '--key-id', KEY]);
  assert.equal(r.status, 2);
  assert.match(r.stderr, /inside a (git working tree|folder shared)/);
  assert.ok(!fs.existsSync(inRepo));

  r = run(['--out', 'x.txt']);
  assert.equal(r.status, 2);
  assert.match(r.stderr, /unknown option --out/);

  const dir = privateDir(t);
  const p8 = path.join(dir, 'AuthKey_TEST.p8');
  fs.writeFileSync(p8, pem);
  r = run(['--p8', p8, '--team-id', TEAM, '--key-id', KEY, '--importer', path.join(dir, 'missing.exe')]);
  assert.equal(r.status, 2);
  assert.match(r.stderr, /could not start the token importer/);
  assert.equal(r.stdout, '');
  assert.ok(!/eyJ/.test(r.stdout + r.stderr), 'nothing token-shaped is printed');
});

test('the default importer is looked up only in this repo\'s target folders', (t) => {
  const dir = privateDir(t);
  assert.equal(defaultImporter(dir), null);
  const exe = process.platform === 'win32' ? 'banana-musickit-token.exe' : 'banana-musickit-token';
  fs.mkdirSync(path.join(dir, 'target', 'debug'), { recursive: true });
  fs.writeFileSync(path.join(dir, 'target', 'debug', exe), '');
  assert.equal(defaultImporter(dir), path.join(dir, 'target', 'debug', exe));
});
