'use strict';
// SHA-256 manifest of the whole unpacked Electron dist/ folder. Pure Node: used by setup, by the verify-dist command at packaging,
// and by tests. The pinned manifest is lib/dist-manifest.json (written by scripts/make-manifest.mjs when the ECS tag is bumped).
const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');

function sha256File(file) {
  const hash = crypto.createHash('sha256');
  const fd = fs.openSync(file, 'r');
  try {
    const buf = Buffer.allocUnsafe(1 << 20);
    for (;;) {
      const n = fs.readSync(fd, buf, 0, buf.length, null);
      if (n === 0) break;
      hash.update(buf.subarray(0, n));
    }
  } finally {
    fs.closeSync(fd);
  }
  return hash.digest('hex');
}

/** Relative paths with forward slashes, sorted by code unit. Symlinks are reported, never followed. */
function listFiles(dir) {
  const files = [];
  const symlinks = [];
  const walk = (current) => {
    for (const entry of fs.readdirSync(current, { withFileTypes: true })) {
      const full = path.join(current, entry.name);
      const rel = path.relative(dir, full).split(path.sep).join('/');
      if (entry.isSymbolicLink()) symlinks.push(rel);
      else if (entry.isDirectory()) walk(full);
      else if (entry.isFile()) files.push(rel);
    }
  };
  walk(dir);
  files.sort();
  symlinks.sort();
  return { files, symlinks };
}

/** One digest over the sorted "path NUL sha256 LF" lines: a single value that pins the set of files and every byte. */
function treeDigest(entries) {
  const hash = crypto.createHash('sha256');
  for (const p of Object.keys(entries).sort()) hash.update(`${p}\0${entries[p]}\n`);
  return hash.digest('hex');
}

function buildManifest(distDir) {
  const { files, symlinks } = listFiles(distDir);
  if (symlinks.length) throw new Error(`dist contains symbolic links: ${symlinks.join(', ')}`);
  const entries = {};
  for (const rel of files) entries[rel] = sha256File(path.join(distDir, ...rel.split('/')));
  return { files: entries, treeSha256: treeDigest(entries) };
}

/**
 * Compare dist/ with a pinned manifest { files, treeSha256 }.
 * `ignore` lists relative paths allowed to be absent (for example resources/default_app.asar after packaging removed it).
 */
function verifyDist(distDir, manifest, { ignore = [] } = {}) {
  const result = { ok: false, missing: [], extra: [], mismatched: [], symlinks: [], checked: 0 };
  if (!manifest || typeof manifest.files !== 'object' || typeof manifest.treeSha256 !== 'string') {
    result.error = 'manifest is malformed';
    return result;
  }
  if (treeDigest(manifest.files) !== manifest.treeSha256) {
    result.error = 'manifest tree digest does not match its own file list';
    return result;
  }
  if (!fs.existsSync(distDir)) {
    result.error = 'dist folder not found';
    return result;
  }
  const { files, symlinks } = listFiles(distDir);
  result.symlinks = symlinks;
  const have = new Set(files);
  const ignored = new Set(ignore);
  for (const rel of Object.keys(manifest.files)) {
    if (!have.has(rel)) {
      if (!ignored.has(rel)) result.missing.push(rel);
      continue;
    }
    result.checked += 1;
    if (sha256File(path.join(distDir, ...rel.split('/'))) !== manifest.files[rel]) result.mismatched.push(rel);
  }
  for (const rel of files) if (!Object.hasOwn(manifest.files, rel)) result.extra.push(rel);
  result.ok = !result.error && !result.missing.length && !result.extra.length && !result.mismatched.length && !result.symlinks.length;
  return result;
}

module.exports = { sha256File, listFiles, treeDigest, buildManifest, verifyDist };
