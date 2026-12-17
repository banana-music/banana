'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const A = require('../lib/allowlist');

const req = (url, resourceType = 'xhr', fromPage = true) => A.decideRequest({ url, resourceType, fromPage });

test('player scheme: only banana-apple://player, no userinfo, no port', () => {
  assert.equal(req('banana-apple://player/index.html', 'mainFrame').allow, true);
  assert.equal(req('banana-apple://other/index.html', 'mainFrame').allow, false);
  assert.equal(req('banana-apple://player:81/index.html', 'mainFrame').allow, false);
  assert.equal(req('banana-apple://u:p@player/index.html', 'mainFrame').allow, false);
  assert.equal(req('banana-apple://player.evil/index.html', 'mainFrame').allow, false);
});

test('MusicKit script: only the recorded host and path, only as a script', () => {
  const ok = req('https://js-cdn.music.apple.com/musickit/v3/musickit.js', 'script');
  assert.deepEqual([ok.allow, ok.status], [true, 'recorded-p0']);
  assert.equal(req('https://js-cdn.music.apple.com/other/x.js', 'script').allow, false);
  assert.equal(req('https://js-cdn.music.apple.com/musickit/v3/x.js', 'mainFrame').allow, false);
  assert.equal(req('https://js-cdn.music.apple.com.evil.example/musickit/v3/musickit.js', 'script').allow, false);
  assert.equal(req('http://js-cdn.music.apple.com/musickit/v3/musickit.js', 'script').allow, false);
  assert.equal(req('https://js-cdn.music.apple.com:8443/musickit/v3/musickit.js', 'script').allow, false);
  assert.equal(req('https://user@js-cdn.music.apple.com/musickit/v3/musickit.js', 'script').allow, false);
});

test('everything else is cancelled: other origins, schemes, websockets', () => {
  for (const url of [
    'https://example.com/', 'https://google.com/', 'http://127.0.0.1:8080/', 'file:///C:/Windows/win.ini', 'ftp://x/',
    'wss://api.music.apple.com/socket', 'ws://x/', 'chrome://gpu', 'devtools://devtools/bundled/inspector.html', 'not a url',
    'https://music.apple.com.evil.example/', 'https://evilmzstatic.com/a.jpg', 'https://mzstatic.com/a.jpg',
  ]) {
    assert.equal(req(url, 'image').allow, false, url);
  }
  assert.equal(req('https://api.music.apple.com/x', 'webSocket').allow, false);
});

test('confirm-p1 candidates are enabled but flagged, and wildcard matching is strict', () => {
  const api = req('https://amp-api.music.apple.com/v1/catalog/us/songs/1', 'xhr');
  assert.deepEqual([api.allow, api.status, api.reason], [true, 'confirm-p1', 'api']);
  assert.equal(req('https://amp-api.music.apple.com/v1/x', 'image').allow, false);
  assert.equal(req('https://play.itunes.apple.com/WebObjects/MZPlay.woa/wa/x', 'xhr').allow, true);
  assert.equal(req('https://itunes.apple.com/x', 'xhr').allow, false);
  assert.equal(req('https://is1-ssl.mzstatic.com/image/a.jpg', 'image').allow, true);
  assert.equal(req('https://is1-ssl.mzstatic.com/image/a.jpg', 'script').allow, false);
  assert.equal(req('https://authorize.music.apple.com/woa?x=1', 'mainFrame').allow, true);
  assert.equal(req('https://idmsa.apple.com/appleauth/auth', 'subFrame').allow, true);
});

test('component updater hosts are only for browser-process requests, never for the page', () => {
  const fromBrowser = req('https://update.googleapis.com/service/update2/json', 'other', false);
  assert.deepEqual([fromBrowser.allow, fromBrowser.reason], [true, 'component-updater']);
  assert.equal(req('https://update.googleapis.com/x', 'xhr', true).allow, false);
  assert.equal(req('https://edgedl.me.gvt1.com/edgedl/x.crx3', 'other', false).allow, true);
  assert.equal(req('https://evil.example/', 'other', false).allow, false);
});

test('data: and blob: are narrow', () => {
  assert.equal(req('data:image/png;base64,AAAA', 'image').allow, true);
  assert.equal(req('data:text/html,<script>', 'mainFrame').allow, false);
  assert.equal(req('data:text/javascript,alert(1)', 'script').allow, false);
  assert.equal(req('blob:banana-apple://player/6a1f', 'media').allow, true);
  assert.equal(req('blob:https://evil.example/6a1f', 'media').allow, false);
  assert.equal(req('blob:null/6a1f', 'media').allow, false);
});

test('every table entry is well formed', () => {
  for (const h of A.HOSTS) {
    assert.match(h.host, /^(\*\.)?[a-z0-9-]+(\.[a-z0-9-]+)+$/, h.host);
    assert.ok(['recorded-p0', 'confirm-p1'].includes(h.status), h.host);
    assert.ok(h.types.length > 0, h.host);
  }
  const recorded = A.HOSTS.filter((h) => h.status === 'recorded-p0').map((h) => h.host);
  assert.deepEqual(recorded, ['js-cdn.music.apple.com']);
});

test('window.open: only Apple auth hosts, from the player, one at a time', () => {
  const open = (url, extra = {}) => A.decideWindowOpen({ url, openerUrl: 'banana-apple://player/index.html', ...extra });
  assert.equal(open('https://authorize.music.apple.com/woa?x=1').allow, true);
  assert.equal(open('https://idmsa.apple.com/appleauth').allow, true);
  assert.equal(open('https://appleid.apple.com/').allow, true);
  for (const url of [
    'https://evil.example/', 'https://music.apple.com/', 'https://api.music.apple.com/', 'http://authorize.music.apple.com/',
    'javascript:alert(1)', 'banana-apple://player/index.html', 'file:///x', 'https://authorize.music.apple.com:444/',
    'https://u:p@authorize.music.apple.com/', 'about:blank',
  ]) {
    assert.equal(open(url).allow, false, url);
  }
  assert.equal(open('https://authorize.music.apple.com/woa', { popupOpen: true }).allow, false);
  assert.equal(A.decideWindowOpen({ url: 'https://authorize.music.apple.com/woa', openerUrl: 'https://authorize.music.apple.com/woa' }).allow, false);
});

test('navigation: the player stays on its own pages, the popup stays on auth hosts', () => {
  const nav = (url, role) => A.decideNavigation({ url, role }).allow;
  assert.equal(nav('banana-apple://player/index.html', 'player'), true);
  assert.equal(nav('banana-apple://player/', 'player'), true);
  assert.equal(nav('banana-apple://player/secret.html', 'player'), false);
  assert.equal(nav('https://authorize.music.apple.com/woa', 'player'), false);
  assert.equal(nav('https://example.com/', 'player'), false);
  assert.equal(nav('https://authorize.music.apple.com/woa', 'popup'), true);
  assert.equal(nav('https://idmsa.apple.com/x', 'popup'), true);
  assert.equal(nav('https://example.com/', 'popup'), false);
  assert.equal(nav('banana-apple://player/index.html', 'popup'), false);
});

test('permissions: only mediaKeySystem, only for the player page', () => {
  const perm = (permission, requestingUrl) => A.decidePermission({ permission, requestingUrl }).allow;
  assert.equal(perm('mediaKeySystem', 'banana-apple://player/index.html'), true);
  assert.equal(perm('mediaKeySystem', 'https://authorize.music.apple.com/'), false);
  for (const p of ['media', 'geolocation', 'notifications', 'clipboard-read', 'midi', 'hid', 'usb', 'fullscreen', 'openExternal', 'pointerLock']) {
    assert.equal(perm(p, 'banana-apple://player/index.html'), false, p);
  }
});

test('CSP matches the table and carries no unsafe keywords', () => {
  const csp = A.buildCsp();
  const dir = Object.fromEntries(csp.split('; ').map((d) => [d.split(' ')[0], d.split(' ').slice(1)]));
  assert.deepEqual(dir['default-src'], ["'none'"]);
  assert.deepEqual(dir['script-src'], ["'self'", 'https://js-cdn.music.apple.com']);
  assert.ok(dir['connect-src'].includes('https://amp-api.music.apple.com'));
  assert.ok(!dir['connect-src'].some((s) => s.includes('authorize') || s.includes('idmsa')));
  assert.deepEqual(dir['frame-src'], ["'none'"]);
  assert.deepEqual(dir['object-src'], ["'none'"]);
  assert.deepEqual(dir['base-uri'], ["'none'"]);
  assert.deepEqual(dir['style-src'], ["'self'"]);
  assert.ok(!/unsafe-|\*\s|\s\*$|https:(\s|$)|http:/.test(csp), csp);
  for (const origin of dir['connect-src'].filter((s) => s.startsWith('https://'))) {
    const host = origin.slice('https://'.length);
    assert.ok(A.HOSTS.some((h) => h.host === host), origin);
  }
});

test('player files map is explicit and local', () => {
  assert.deepEqual(Object.keys(A.PLAYER_FILES).sort(), ['/controller.js', '/index.html', '/player.js']);
  for (const f of Object.values(A.PLAYER_FILES)) assert.ok(!f.name.includes('/') && !f.name.includes('..'));
});
