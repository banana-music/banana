'use strict';
// Exercises the wired navigation handlers with the event shape documented for Electron 45.5.0:
// one `details` argument that is also the event, carrying { url, isSameDocument, isMainFrame, frame, ... } and preventDefault().
const test = require('node:test');
const assert = require('node:assert/strict');
const { lockNavigation, NAVIGATION_EVENTS } = require('../lib/guard');

function fakeContents() {
  const handlers = new Map();
  return {
    on(name, fn) {
      handlers.set(name, [...(handlers.get(name) || []), fn]);
    },
    // Fire an event the way Electron 45.5.0 does: a single details object.
    emit(name, url, extra = {}) {
      const details = { url, isSameDocument: false, isMainFrame: true, preventDefault() { this.defaultPrevented = true; }, defaultPrevented: false, ...extra };
      for (const fn of handlers.get(name) || []) fn(details);
      return details;
    },
    handlers,
  };
}

test('the guard listens to all three navigation events and blocks webviews', () => {
  const wc = fakeContents();
  lockNavigation(wc, 'player');
  assert.deepEqual([...wc.handlers.keys()].sort(), [...NAVIGATION_EVENTS, 'will-attach-webview'].sort());
  assert.deepEqual(NAVIGATION_EVENTS, ['will-navigate', 'will-redirect', 'will-frame-navigate']);
  let prevented = false;
  wc.handlers.get('will-attach-webview')[0]({ preventDefault: () => (prevented = true) });
  assert.equal(prevented, true);
});

for (const name of NAVIGATION_EVENTS) {
  test(`popup, ${name}: an Apple sign-in URL passes, anything else is cancelled`, () => {
    const wc = fakeContents();
    const denied = [];
    lockNavigation(wc, 'popup', { onDeny: (r) => denied.push(r) });
    for (const url of [
      'https://authorize.music.apple.com/woa?a=1',
      'https://idmsa.apple.com/appleauth/auth/signin',
      'https://appleid.apple.com/auth/authorize',
    ]) {
      assert.equal(wc.emit(name, url).defaultPrevented, false, url);
    }
    assert.deepEqual(denied, []);
    for (const url of ['https://example.com/', 'http://authorize.music.apple.com/', 'banana-apple://player/index.html', 'javascript:alert(1)', 'https://authorize.music.apple.com.evil.example/']) {
      assert.equal(wc.emit(name, url).defaultPrevented, true, url);
    }
    assert.equal(denied.length, 5);
  });

  test(`player, ${name}: only its own pages pass`, () => {
    const wc = fakeContents();
    lockNavigation(wc, 'player');
    assert.equal(wc.emit(name, 'banana-apple://player/index.html').defaultPrevented, false);
    for (const url of ['https://authorize.music.apple.com/woa', 'https://example.com/', 'banana-apple://player/other.html', 'banana-apple://evil/index.html']) {
      assert.equal(wc.emit(name, url).defaultPrevented, true, url);
    }
  });
}

test('subframe navigations are judged by their url too', () => {
  const wc = fakeContents();
  lockNavigation(wc, 'popup');
  assert.equal(wc.emit('will-frame-navigate', 'https://idmsa.apple.com/appleauth', { isMainFrame: false }).defaultPrevented, false);
  assert.equal(wc.emit('will-frame-navigate', 'https://example.com/', { isMainFrame: false }).defaultPrevented, true);
});

test('a missing or non-string url fails closed, including the old positional-argument shape', () => {
  const wc = fakeContents();
  lockNavigation(wc, 'popup');
  for (const name of NAVIGATION_EVENTS) {
    for (const url of [undefined, null, 42, {}, '']) {
      assert.equal(wc.emit(name, url).defaultPrevented, true, `${name} ${String(url)}`);
    }
  }
  // Legacy shape: the event has no url, the destination is a second argument. That is not honoured.
  const legacy = { preventDefault() { this.defaultPrevented = true; }, defaultPrevented: false };
  for (const fn of wc.handlers.get('will-navigate')) fn(legacy, 'https://authorize.music.apple.com/woa');
  assert.equal(legacy.defaultPrevented, true);
});

test('a throwing-free guard: a null details object does not crash', () => {
  const wc = fakeContents();
  lockNavigation(wc, 'player');
  assert.doesNotThrow(() => wc.handlers.get('will-navigate')[0](null));
});

// ---------- window, download and popup guards ----------
const { lockdownContents, denyDownloads, bringToFront } = require('../lib/guard');

test('every web contents starts locked: no webviews and a deny-all window.open handler', () => {
  const calls = { on: [], open: null };
  const wc = { on: (n, fn) => calls.on.push([n, fn]), setWindowOpenHandler: (fn) => (calls.open = fn) };
  lockdownContents(wc);
  assert.deepEqual(calls.open({ url: 'https://example.com/' }), { action: 'deny' });
  assert.deepEqual(calls.open({ url: 'https://authorize.music.apple.com/woa' }), { action: 'deny' });
  const attach = calls.on.find(([n]) => n === 'will-attach-webview');
  let prevented = false;
  attach[1]({ preventDefault: () => (prevented = true) });
  assert.equal(prevented, true);
});

test('downloads are cancelled on any session through the wired will-download handler', () => {
  const handlers = [];
  const session = { on: (n, fn) => handlers.push([n, fn]) };
  const denied = [];
  denyDownloads(session, () => denied.push(1));
  assert.deepEqual(handlers.map(([n]) => n), ['will-download']);
  // Electron 45.5.0: listener(event, item, webContents); event.preventDefault() cancels the download.
  const event = { prevented: false, preventDefault() { this.prevented = true; } };
  const item = { cancel() { assert.fail('the item is never touched once the event is prevented'); } };
  handlers[0][1](event, item, {});
  assert.equal(event.prevented, true);
  assert.equal(denied.length, 1);
  assert.doesNotThrow(() => handlers[0][1](undefined, item, {}));
});

test('the sign-in popup is brought to the front, flashes the taskbar, and stops flashing once focused', () => {
  const log = [];
  let onFocus;
  const win = {
    isDestroyed: () => false,
    moveTop: () => log.push('moveTop'),
    focus: () => log.push('focus'),
    flashFrame: (on) => log.push(`flash:${on}`),
    once: (name, fn) => {
      assert.equal(name, 'focus');
      onFocus = fn;
    },
  };
  bringToFront(win);
  assert.deepEqual(log, ['flash:true', 'moveTop', 'focus']);
  onFocus();
  assert.equal(log.at(-1), 'flash:false');
  // A popup that is already gone is left alone.
  const gone = { isDestroyed: () => true, moveTop: () => assert.fail('destroyed'), focus() {}, flashFrame() {}, once() {} };
  assert.doesNotThrow(() => bringToFront(gone));
});

function popup({ focusFiresSynchronously, startsFocused }) {
  const log = [];
  let listener = null;
  let focused = startsFocused;
  const win = {
    isDestroyed: () => false,
    isFocused: () => focused,
    moveTop: () => log.push('moveTop'),
    focus: () => {
      log.push('focus');
      if (focusFiresSynchronously) {
        focused = true;
        assert.ok(listener, 'the focus listener is registered before focus is requested');
        const fn = listener;
        listener = null;
        fn();
      }
    },
    flashFrame: (on) => log.push(`flash:${on}`),
    once: (name, fn) => {
      assert.equal(name, 'focus');
      listener = fn;
    },
  };
  return { win, log };
}

test('a focus event that fires while the popup asks for focus does not leave it flashing', () => {
  const { win, log } = popup({ focusFiresSynchronously: true, startsFocused: false });
  bringToFront(win);
  assert.equal(log.at(-1), 'flash:false');
  assert.ok(log.indexOf('flash:true') < log.indexOf('flash:false'));
});

test('a popup that already has focus does not stay flashing', () => {
  const { win, log } = popup({ focusFiresSynchronously: false, startsFocused: true });
  bringToFront(win);
  assert.equal(log.at(-1), 'flash:false');
});
