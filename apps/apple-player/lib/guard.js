'use strict';
// Window, navigation and download guards. No Electron import: `wc`, `session` and `win` only need the few methods used here.
//
// Electron 45.5.0 gives will-navigate, will-redirect and will-frame-navigate one argument, `details`, which is also the
// event: details.url is the destination, details.preventDefault() cancels. will-frame-navigate has no positional url
// (the extra positional arguments of the other two are deprecated). A missing or non-string url is denied: fail closed.
const policy = require('./allowlist');

const NAVIGATION_EVENTS = ['will-navigate', 'will-redirect', 'will-frame-navigate'];

function lockNavigation(wc, role, { decide = policy.decideNavigation, onDeny = () => {} } = {}) {
  const check = (details) => {
    const url = details && typeof details.url === 'string' ? details.url : '';
    if (decide({ url, role }).allow) return;
    if (details && typeof details.preventDefault === 'function') details.preventDefault();
    onDeny(role);
  };
  for (const name of NAVIGATION_EVENTS) wc.on(name, check);
  wc.on('will-attach-webview', (e) => e.preventDefault());
}

/** Default for every web contents Electron reports: no webviews, no window.open. The player and the popup replace the open handler. */
function lockdownContents(wc) {
  wc.on('will-attach-webview', (e) => e.preventDefault());
  wc.setWindowOpenHandler(() => ({ action: 'deny' }));
}

/** Cancel every download on a session. The helper has no download feature, so any will-download is hostile or a bug. */
function denyDownloads(session, onDeny = () => {}) {
  session.on('will-download', (event) => {
    if (event && typeof event.preventDefault === 'function') event.preventDefault();
    onDeny();
  });
}

/**
 * Bring the sign-in popup forward and flash the taskbar until it has focus, so it is not lost behind a full-screen game.
 * The focus listener goes first and the flash starts before focus is requested: a focus event that fires while we ask
 * (or a popup that already has focus) must not leave the taskbar button flashing.
 */
function bringToFront(win) {
  if (typeof win.isDestroyed === 'function' && win.isDestroyed()) return;
  win.once('focus', () => win.flashFrame(false));
  win.flashFrame(true);
  win.moveTop();
  win.focus();
  if (typeof win.isFocused === 'function' && win.isFocused()) win.flashFrame(false);
}

module.exports = { lockNavigation, lockdownContents, denyDownloads, bringToFront, NAVIGATION_EVENTS };
