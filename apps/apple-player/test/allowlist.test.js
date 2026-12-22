'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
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

test('MusicKit playback scripts: hls.js and rtc.js from the CDN, only as scripts', () => {
  // MusicKit 3 loads both at play time from //js-cdn.music.apple.com/hls.js/<version>/ (getHlsJsCdnConfig in musickit.js).
  for (const url of [
    'https://js-cdn.music.apple.com/hls.js/2.910.1/hls.js/hls.js',
    'https://js-cdn.music.apple.com/hls.js/2.910.1/rtc.js/rtc.min.js',
  ]) {
    assert.equal(req(url, 'script').allow, true, url);
    for (const type of ['xhr', 'mainFrame', 'subFrame', 'media', 'other']) assert.equal(req(url, type).allow, false, `${type} ${url}`);
  }
  assert.equal(req('https://js-cdn.music.apple.com/hlsjs/x.js', 'script').allow, false);
  assert.equal(req('https://js-cdn.music.apple.com/x/hls.js/y.js', 'script').allow, false);
  assert.equal(req('https://js-cdn.music.apple.com.evil.example/hls.js/2.910.1/hls.js/hls.js', 'script').allow, false);
  assert.equal(req('https://js-cdn.music.apple.com:8443/hls.js/2.910.1/hls.js/hls.js', 'script').allow, false);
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

test('the commerce hosts of the sign in are auth hosts, and only those: buy.itunes.apple.com and p<1 to 3 digits>-buy.itunes.apple.com', () => {
  const nav = (url) => A.decideNavigation({ url, role: 'popup' }).allow;
  const good = [
    'https://p50-buy.itunes.apple.com/commerce/account/validateMusicKitToken',
    'https://p01-buy.itunes.apple.com/commerce/account/validateMusicKitToken',
    'https://p7-buy.itunes.apple.com/x',
    'https://p123-buy.itunes.apple.com/x',
    'https://buy.itunes.apple.com/commerce/account/validateMusicKitToken',
  ];
  for (const url of good) {
    assert.equal(nav(url), true, 'popup navigation: ' + url);
    assert.equal(req(url, 'mainFrame').allow, true, 'main frame: ' + url);
    assert.equal(req(url, 'subFrame').allow, true, 'frame: ' + url);
    assert.equal(req(url, 'script').allow, true, 'script: ' + url);
    assert.equal(req(url, 'xhr').allow, true, 'fetch: ' + url);
    assert.equal(A.decideRequest({ url, resourceType: 'mainFrame', fromPage: true }).reason, 'auth', url);
  }
  // Not the shard rule: other itunes names, other domains, extra labels, digits out of range, bad shapes.
  const bad = [
    'https://play.itunes.apple.com/x', 'https://itunes.apple.com/x', 'https://p50-play.itunes.apple.com/x',
    'https://p-buy.itunes.apple.com/x', 'https://p1234-buy.itunes.apple.com/x', 'https://pa50-buy.itunes.apple.com/x',
    'https://p50x-buy.itunes.apple.com/x', 'https://p50-p51-buy.itunes.apple.com/x', 'https://xp50-buy.itunes.apple.com/x',
    'https://p50-buy.itunes.apple.com.evil.example/x', 'https://evil-p50-buy.itunes.apple.com/x',
    'https://p50-buy.itunes.apple.org/x', 'https://p50-buy-itunes.apple.com/x', 'https://x.p50-buy.itunes.apple.com/x',
    'https://p50-buy.evil.example/x', 'https://buy.itunes.apple.com.evil.example/x', 'https://evilbuy.itunes.apple.com/x',
  ];
  for (const url of bad) {
    assert.equal(nav(url), false, 'popup navigation: ' + url);
    assert.equal(req(url, 'mainFrame').allow, false, 'main frame: ' + url);
  }
  // Wrong scheme, userinfo, port: refused even on a good host.
  for (const url of [
    'http://p50-buy.itunes.apple.com/x', 'ftp://p50-buy.itunes.apple.com/x', 'https://u:p@p50-buy.itunes.apple.com/x',
    'https://p50-buy.itunes.apple.com:8443/x', 'http://buy.itunes.apple.com/x', 'https://u@buy.itunes.apple.com/x', 'https://buy.itunes.apple.com:444/x',
  ]) {
    assert.equal(nav(url), false, 'popup navigation: ' + url);
    assert.equal(req(url, 'mainFrame').allow, false, 'main frame: ' + url);
  }
  // The page-level navigation lock and the player CSP are unchanged by it.
  assert.equal(A.decideNavigation({ url: good[0], role: 'player' }).allow, false);
  assert.ok(!A.buildCsp().includes('buy.itunes'));
  // The licence and media entry for the other itunes hosts is untouched: not a navigation target, still a media host.
  assert.equal(nav('https://play.itunes.apple.com/WebObjects/MZPlay.woa/wa/x'), false);
  assert.equal(req('https://play.itunes.apple.com/x', 'media').allow, true);
  assert.equal(req('https://p50-buy.itunes.apple.com/x', 'media').allow, true, 'media still comes through the existing wildcard entry');
  // Styles, images and fonts are not part of the validation step.
  for (const host of ['p50-buy.itunes.apple.com', 'buy.itunes.apple.com']) {
    for (const type of ['stylesheet', 'image', 'font']) {
      assert.equal(req(`https://${host}/x`, type).allow, false, host + ' ' + type);
    }
  }
  // A matcher check on its own.
  assert.equal(A.hostMatches('p50-buy.itunes.apple.com', 'p#-buy.itunes.apple.com'), true);
  assert.equal(A.hostMatches('p0-buy.itunes.apple.com', 'p#-buy.itunes.apple.com'), true);
  assert.equal(A.hostMatches('buy.itunes.apple.com', 'p#-buy.itunes.apple.com'), false);
});

test('the web player origin is only for the player window\'s own requests to Apple API and licence hosts, never a navigation', () => {
  const want = (url, type, fromPlayer) => A.wantsWebOrigin(url, type, fromPlayer);
  // Yes: the player page fetching from the API and licence hosts.
  assert.equal(want('https://api.music.apple.com/v1/catalog/us/search', 'xhr', true), true);
  assert.equal(want('https://amp-api.music.apple.com/v1/x', 'xhr', true), true);
  assert.equal(want('https://play.itunes.apple.com/WebObjects/MZPlay.woa/wa/x', 'xhr', true), true);
  assert.equal(want('https://play.itunes.apple.com/x', 'other', true), true);
  assert.equal(want('https://p50-buy.itunes.apple.com/commerce/x', 'xhr', true), true, 'a player fetch is still a player fetch');
  // No: the sign in popup (not the player) on a matching host, as a page or as a fetch.
  assert.equal(want('https://p50-buy.itunes.apple.com/commerce/account/validateMusicKitToken', 'mainFrame', false), false);
  assert.equal(want('https://p50-buy.itunes.apple.com/commerce/account/validateMusicKitToken', 'subFrame', false), false);
  assert.equal(want('https://p50-buy.itunes.apple.com/x', 'xhr', false), false);
  assert.equal(want('https://api.music.apple.com/v1/x', 'xhr', false), false);
  // No: a frame navigation is never rewritten, even when it would come from the player.
  assert.equal(want('https://p50-buy.itunes.apple.com/commerce/account/validateMusicKitToken', 'mainFrame', true), false);
  assert.equal(want('https://api.music.apple.com/x', 'subFrame', true), false);
  // No: fail closed when the caller could not say it is the player, or the type is missing.
  for (const flag of [undefined, null, 0, 1, 'true', {}]) assert.equal(want('https://api.music.apple.com/x', 'xhr', flag), false, String(flag));
  for (const type of [undefined, null, 5, {}]) assert.equal(want('https://api.music.apple.com/x', type, true), false, String(type));
  // No: other hosts, schemes, userinfo, ports, and lookalikes.
  for (const url of [
    'https://example.com/', 'https://music.apple.com/', 'https://authorize.music.apple.com/x', 'https://idmsa.apple.com/x',
    'https://api.music.apple.com.evil.example/x', 'https://evilapi.music.apple.com/x', 'https://itunes.apple.com/x',
    'http://api.music.apple.com/x', 'wss://api.music.apple.com/x', 'banana-apple://player/x', 'https://u:p@api.music.apple.com/x',
    'https://api.music.apple.com:8443/x', 'not a url', '',
  ]) {
    assert.equal(want(url, 'xhr', true), false, url);
  }
});

test('both header listeners decide with the one guard, and the guard checks the player window\'s web contents id', () => {
  const src = fs.readFileSync(path.join(__dirname, '..', 'main.js'), 'utf8');
  const body = /function installWebOrigin\(s\) \{[^]*?\n\}\n/.exec(src);
  assert.ok(body, 'installWebOrigin exists');
  assert.equal((body[0].match(/s\.webRequest\.on(BeforeSendHeaders|HeadersReceived)\(/g) || []).length, 2);
  assert.equal((body[0].match(/if \(!rewriteWebOrigin\(details\)\) return callback\(/g) || []).length, 2, 'each listener starts with the same guard');
  assert.doesNotMatch(body[0], /wantsWebOrigin|WEB_ORIGIN_HOSTS|hostMatches/, 'no second, looser check inside the listeners');
  const guard = /function isPlayerRequest\(details\) \{[^]*?\n\}\n/.exec(src);
  assert.ok(guard, 'isPlayerRequest exists');
  assert.match(guard[0], /playerWin\b[^]*isDestroyed\(\)/, 'the player window exists and is alive');
  assert.match(guard[0], /Number\.isInteger\(details\.webContentsId\)/, 'a missing id fails closed');
  assert.match(guard[0], /details\.webContentsId === playerWin\.webContents\.id/, 'the id is the player window\'s');
  assert.match(src, /function rewriteWebOrigin\(details\) \{\s*return policy\.wantsWebOrigin\(details\.url, details\.resourceType, isPlayerRequest\(details\)\);/);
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
    assert.match(h.host, /^(\*\.|p#-)?[a-z0-9-]+(\.[a-z0-9-]+)+$/, h.host);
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

test('permissions: only mediaKeySystem and speaker-selection, only for the player page', () => {
  const perm = (permission, requestingUrl) => A.decidePermission({ permission, requestingUrl }).allow;
  assert.equal(perm('mediaKeySystem', 'banana-apple://player/index.html'), true);
  assert.equal(perm('mediaKeySystem', 'https://authorize.music.apple.com/'), false);
  assert.equal(perm('speaker-selection', 'banana-apple://player/index.html'), true);
  assert.equal(perm('speaker-selection', 'https://authorize.music.apple.com/'), false);
  // The microphone and camera are `media`, and stay refused.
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

test('CSP media-src carries the media hosts the network table allows, and nothing for sign in', () => {
  // A preview or plain asset is played by setting the audio element's src to an Apple https URL; with only
  // 'self' blob: the page's CSP refused it before the request reached the network policy.
  const csp = A.buildCsp();
  const media = csp.split('; ').find((d) => d.startsWith('media-src ')).split(' ').slice(1);
  assert.deepEqual(media.slice(0, 2), ["'self'", 'blob:']);
  assert.ok(media.includes('https://*.itunes.apple.com'), media.join(' '));
  for (const origin of media.filter((s) => s.startsWith('https://'))) {
    const host = origin.slice('https://'.length);
    assert.ok(A.HOSTS.some((h) => h.host === host && h.role !== 'auth' && h.types.includes('media')), origin);
  }
  assert.ok(!media.some((s) => /authorize|idmsa|appleid|activate|buy\.itunes/.test(s)), media.join(' '));
});

test('player files map is explicit and local', () => {
  assert.deepEqual(Object.keys(A.PLAYER_FILES).sort(), ['/controller.js', '/equalizer.js', '/index.html', '/output.js', '/player.js']);
  for (const f of Object.values(A.PLAYER_FILES)) assert.ok(!f.name.includes('/') && !f.name.includes('..'));
});
