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

/**
 * On a Mac the helper is no app of its own in the Dock, except while the sign-in window is open: then it has an icon and a menu
 * bar, as the window has a button on the taskbar on Windows. Without them, nothing leads back to a hidden or minimized window.
 */
function macSignIn({ app, Menu, powerMonitor }) {
  let win = null;
  let quits = false; // the next request to quit ends the helper, also with the window open
  const open = () => !!win && !win.isDestroyed();
  const back = () => {
    if (!open()) return;
    app.show(); // after Command+H
    if (win.isMinimized()) win.restore();
    bringToFront(win);
  };
  // Electron's own menu would end the helper with Command+Q. Edit has to stay: the keys to paste a password work through it.
  Menu.setApplicationMenu(Menu.buildFromTemplate([
    { label: 'Banana Music Player', submenu: [
      { role: 'hide' }, { role: 'hideOthers' }, { role: 'unhide' }, { type: 'separator' },
      { label: 'Cancel Sign-in', accelerator: 'Command+Q', click: () => { if (open()) win.close(); } },
    ] },
    { role: 'fileMenu' },
    { role: 'editMenu' },
    // Electron's View menu, without the developer tools.
    { label: 'View', submenu: [
      { role: 'reload' }, { role: 'forceReload' }, { type: 'separator' },
      { role: 'resetZoom' }, { role: 'zoomIn' }, { role: 'zoomOut' }, { type: 'separator' }, { role: 'togglefullscreen' },
    ] },
    { role: 'windowMenu' },
  ]));
  app.on('activate', back); // a click on the icon in the Dock
  // Quit in the Dock's menu closes the window, as the taskbar does on Windows. macOS asks the same way when the Mac shuts down or
  // the user logs out, but it says so first, and then nothing may hold it up. Banana ends the helper another way (startStdin).
  powerMonitor.on('shutdown', () => (quits = true));
  app.on('before-quit', (event) => {
    if (!open()) return;
    if (quits) {
      win.destroy(); // unlike close(), no page can refuse it
      return;
    }
    quits = true;
    event.preventDefault();
    win.close();
  });
  return {
    opened(popup) {
      win = popup;
      quits = false;
      app.setActivationPolicy('regular');
    },
    closed() {
      win = null;
      app.setActivationPolicy('accessory');
    },
    back,
  };
}

module.exports = { lockNavigation, lockdownContents, denyDownloads, bringToFront, macSignIn, NAVIGATION_EVENTS };
