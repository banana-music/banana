// Writes banana-update.json for one installer and signs it for Banana's Update button.
//   BANANA_UPDATE_SIGNING_KEY=<secret> BANANA_UPDATE_PUBLIC_KEY=<hex> node tools/sign-update.mjs <version> <installer> <out folder>
// The file holds the version, the installer's name, size and SHA-256. The signature is Ed25519 over "banana-update-v1\0"
// and the file's exact bytes (see crates/banana-desktop/src/self_update.rs). The key comes from the environment only and is
// never printed or written. The signature is checked against BANANA_UPDATE_PUBLIC_KEY before anything is written.
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

const PURPOSE = Buffer.from('banana-update-v1\0', 'latin1');
const MAX_SETUP_BYTES = 300 * 1024 * 1024;

function fail(message) {
  console.error('sign-update: ' + message);
  process.exit(1);
}

function hex32(raw, label) {
  const text = (raw || '').trim();
  if (!/^[0-9a-fA-F]{64}$/.test(text)) fail(label + ' must be 64 hex characters');
  return Buffer.from(text, 'hex');
}

const [version, installer, out] = process.argv.slice(2);
if (!version || !installer || !out) fail('usage: node tools/sign-update.mjs <version> <installer> <out folder>');
if (!/^\d{1,9}(\.\d{1,9}){1,3}$/.test(version)) fail('not a version: ' + version);
const name = path.basename(installer);
if (!name.endsWith('-Setup-' + version + '.exe')) fail('the installer name does not carry version ' + version);

const bytes = fs.readFileSync(installer);
if (bytes.length === 0 || bytes.length > MAX_SETUP_BYTES) fail('installer size out of range');
const sha256 = crypto.createHash('sha256').update(bytes).digest('hex');
const json = Buffer.from(JSON.stringify({schema: 1, version, file: name, size: bytes.length, sha256}), 'utf8');

const seed = hex32(process.env.BANANA_UPDATE_SIGNING_KEY, 'BANANA_UPDATE_SIGNING_KEY');
const expected = hex32(process.env.BANANA_UPDATE_PUBLIC_KEY, 'BANANA_UPDATE_PUBLIC_KEY');
let key;
try {
  key = crypto.createPrivateKey({key: Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), seed]), format: 'der', type: 'pkcs8'});
} catch {
  fail('the signing key could not be loaded as Ed25519');
}
const message = Buffer.concat([PURPOSE, json]);
const signature = crypto.sign(null, message, key);
const publicKey = crypto.createPublicKey({key: Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), expected]), format: 'der', type: 'spki'});
if (signature.length !== 64 || !crypto.verify(null, message, publicKey, signature)) {
  fail('the signature does not verify with BANANA_UPDATE_PUBLIC_KEY: wrong key');
}

fs.mkdirSync(out, {recursive: true});
fs.writeFileSync(path.join(out, 'banana-update.json'), json);
fs.writeFileSync(path.join(out, 'banana-update.json.sig'), signature);
console.log('signed ' + name + ' ' + bytes.length + ' bytes, sha256 ' + sha256);
