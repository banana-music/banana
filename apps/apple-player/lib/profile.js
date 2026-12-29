'use strict';
// The folder for the helper's profile. Its cookies can keep a sign-in and are not encrypted.
const nodeFs = require('node:fs');
const path = require('node:path');

/**
 * Makes the folder if it is missing. On a Mac only the user can open it then, also when it was there before. False when that can't
 * be done or something else is in its place. A link counts as that, because chmod would close the folder it leads to.
 * On Windows the folder keeps the rights of the one it is in, and an error is thrown.
 */
function openProfile(dir, { platform = process.platform, fs = nodeFs } = {}) {
  if (platform !== 'darwin') {
    fs.mkdirSync(dir, { recursive: true });
    return true;
  }
  // A slash at the end would follow a link.
  const folder = path.resolve(dir);
  try {
    fs.mkdirSync(folder, { recursive: true });
    if (!fs.lstatSync(folder).isDirectory()) return false;
    fs.chmodSync(folder, 0o700);
    return true;
  } catch (_) {
    return false;
  }
}

module.exports = { openProfile };
