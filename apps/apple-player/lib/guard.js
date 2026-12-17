'use strict';
// Navigation lock for a web contents. No Electron import: `wc` only needs on().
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

module.exports = { lockNavigation, NAVIGATION_EVENTS };
