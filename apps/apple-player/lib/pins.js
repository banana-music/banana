'use strict';
// Pinned build inputs for the helper. package.json, package-lock.json and scripts/setup.mjs are checked against these.
// Source of the values: Apple P0 spike (apple-spike/REPORT.md), verified against castLabs' own checksums.json.
module.exports = Object.freeze({
  ecsTag: 'v45.5.0+wvcus',
  electronVersion: '45.5.0',
  ecsCommit: '8e5ec3a25bf03b02c8bb6a67712b7982e9affaca',
  zipName: 'electron-v45.5.0+wvcus-win32-x64.zip',
  zipSha256: '395da63f026e8327dee5dde28f493290ffd8ef6fa7b428dc46fbcd5ab9913dc5',
  // electron.exe as unpacked from that zip (win32 x64), recorded in the P0 spike.
  electronExeSha256: 'fd99f7cd3b18d607ed743fb7181942637a64d0050df773cf85f47d16c42f1e87',
  // rcedit-x64.exe from https://github.com/electron/rcedit/releases/tag/v2.0.0. It gives the packaged program its name and icon.
  rceditSha256: '3e7801db1a5edbec91b49a24a094aad776cb4515488ea5a4ca2289c400eade2a',
  // Tree digest of lib/dist-manifest.json: SHA-256 over the sorted "path NUL sha256 LF" lines of every file in the unpacked dist/.
  // The manifest lists all files; this value pins the manifest itself, so changing either one without the other fails a test.
  distTreeSha256: '2104bf61f488e3daa3c250cce047ed59539a753f7b74f3c85d484d5b64e607a6',
  // The Widevine CDM is downloaded at runtime by Google's component updater, not shipped. Version seen in P0.
  cdmVersionSeen: '4.10.3112.0',
});
