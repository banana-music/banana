// The Listen together panel (crates/banana-desktop/assets/listen/panel.js), run the way the app injects it: the file is a
// function, and `panel_script` in listen.rs ends it with the page's origin and whether this is a Mac.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import { installEnv } from './env.mjs';

installEnv();
const { AP } = await import('../../ui/js/apple.js');

const source = readFileSync(new URL('../../crates/banana-desktop/assets/listen/panel.js', import.meta.url), 'utf8');
const LOAD = 'import(';
assert.equal(source.split(LOAD).length, 2, 'the panel loads the modules of the page in one place');
const PC = 'https://banana.localhost', MAC = 'banana://localhost';

/** Whether `node` is what a selector of a tag, an attribute or both asks for; any other selector finds nothing. */
function matches(node, wanted) {
  const [, tag, name, value] = /^(\w+)?(?:\[([\w-]+)="([^"]*)"\])?$/.exec(wanted) ?? [];
  if (!tag && !name) return false;
  const has = name?.startsWith('data-') ? node.dataset[name.slice(5)] : node.attrs[name];
  return (!tag || node.tag === tag) && (!name || has === value);
}

/** Just enough of a page for the panel. */
function element(tag, page = {}) {
  const node = {
    tag, kids: [], attrs: {}, on: {}, dataset: {}, style: {}, own: '', value: '', className: '', hidden: false, isConnected: true,
    classList: { add() {}, toggle() {}, contains: () => false },
    get textContent() { return node.own + node.kids.map(kid => kid.textContent).join(' '); },
    set textContent(text) { node.own = text; },
    set innerHTML(_) {},
    append(...kids) { node.kids.push(...kids); },
    insertBefore(kid) { node.kids.push(kid); },
    replaceChildren(...kids) {
      // What leaves the page loses the focus.
      if (node.kids.some(kid => kid.contains(page.activeElement))) page.activeElement = null;
      node.kids = kids;
    },
    insertAdjacentHTML() {},
    setAttribute(name, value) { node.attrs[name] = value; },
    getAttribute: name => node.attrs[name] ?? null,
    addEventListener(type, run) { node.on[type] = run; },
    all: () => [node, ...node.kids.flatMap(kid => kid.all())],
    querySelector: wanted => node.all().find(kid => matches(kid, wanted)) ?? null,
    querySelectorAll: wanted => node.all().filter(kid => matches(kid, wanted)),
    contains: other => node.all().includes(other),
    getBoundingClientRect: () => ({ left: 0, right: 0, top: 0, width: 0 }),
    focus() { page.activeElement = node; },
    setSelectionRange(start, end, direction) { Object.assign(node, { selectionStart: start, selectionEnd: end, selectionDirection: direction }); }
  };
  return node;
}

/** The page at `origin` with the script of an app built for `built`. */
function page(origin, { built = origin, mac = built === MAC, account = false, modules = false, late = null } = {}) {
  const sent = [], asked = [], timers = [], bar = element('div'), body = element('body');
  bar.querySelector = () => element('button');
  const listeners = {};
  const document = {
    readyState: 'complete', body, activeElement: null, adoptedStyleSheets: [], createElement: tag => element(tag, document),
    documentElement: { classList: { contains: () => false } },
    querySelector: wanted => wanted === '#bar .right' ? bar : null,
    querySelectorAll: () => [],
    addEventListener: (type, run) => { listeners[type] = run; }
  };
  const window = vm.createContext({
    location: { origin }, document, addEventListener() {}, setInterval() {}, setTimeout: run => timers.push(run), clearTimeout() {}, innerWidth: 1000,
    CSSStyleSheet: class { replaceSync() {} }, MutationObserver: class { observe() {} },
    ipc: { postMessage: text => sent.push(JSON.parse(text)) },
    moduleAt: async address => {
      asked.push(address);
      if (modules && address === origin + '/js/apple.js') {
        await late;
        return import('../../ui/js/apple.js');
      }
      throw new Error('no modules here');
    }
  });
  Object.assign(window, { window, top: window });
  // The account script comes before the panel and leaves this.
  if (account) window.__bananaAccount = () => {};
  // The page's own modules can't load here; the panel goes on without them.
  vm.runInContext(`${source.trimEnd().replace(LOAD, 'moduleAt(')}(${JSON.stringify(built)}, ${mac});\n`, window);
  const panel = () => body.kids.find(kid => kid.id === 'ltPanel');
  const settle = () => new Promise(done => setImmediate(done));
  return {
    window, sent, asked, document, listeners, button: () => bar.kids.find(kid => kid.id === 'ltBtn'),
    async hears(status) { window.__bananaListen(status); await settle(); },
    settle,
    find: tag => panel().all().find(node => node.tag === tag),
    named: label => panel().all().find(node => node.tag === 'button' && node.textContent === label),
    async open() { this.button().on.click(); await settle(); },
    text: () => panel().textContent,
    /** What a screen reader was told since the last time. */
    told() {
      const said = body.kids.find(kid => kid.attrs['aria-live'] === 'polite');
      said.textContent = '';
      for (const run of timers.splice(0)) run();
      return said.textContent;
    },
    buttons: () => panel().all().filter(node => node.tag === 'button').map(node => node.textContent),
    press(label) { panel().all().find(node => node.tag === 'button' && node.textContent === label).on.click(); return sent.at(-1).payload; }
  };
}
const plain = value => JSON.parse(JSON.stringify(value));

test('the panel is there on the page of its own system, and on no other', () => {
  for (const origin of [PC, MAC]) {
    const here = page(origin);
    assert.ok(here.button(), origin);
    assert.deepEqual(plain(here.sent), [{ v: 1, id: 0x40000000, sender: 'ui', op: 'listenTogether', payload: { do: 'status' } }]);
    for (const other of [PC, MAC, 'https://banana.localhost.evil.com', 'http://banana.localhost', 'banana://evil.com', 'null', '']) {
      if (other === origin) continue;
      const there = page(other, { built: origin });
      assert.equal(there.button(), undefined, `${other} in an app built for ${origin}`);
      assert.equal('__bananaListen' in there.window, false);
      assert.deepEqual(there.sent, []);
    }
  }
});

const ASKS = /If your Mac asks about the local network, press Allow\./;
const NO_WAY = /Banana can't reach the local network\. Check your connection\. If your Mac asks, press Allow\. If not, open System Settings, Privacy & Security, Local Network, and turn on Banana\./;

test('a Mac offers a Mash on this network as Windows does, and says first that macOS may ask', async () => {
  for (const origin of [PC, MAC]) {
    const here = page(origin);
    await here.open();
    await here.hears({ state: 'off', internet: true });
    assert.deepEqual(here.buttons(), ['Start a Mash', 'On this network only', 'Join'], origin);
    assert.deepEqual(plain(here.press('Start a Mash')), { do: 'host', over: 'internet' });
    assert.deepEqual(plain(here.press('On this network only')), { do: 'host' });
    assert.equal(ASKS.test(here.text()), origin === MAC, origin);
    // A build that knows no server has only this network.
    await here.hears({ state: 'off' });
    assert.deepEqual(here.buttons(), ['Start a Mash', 'Join'], origin);
    assert.deepEqual(plain(here.press('Start a Mash')), { do: 'host' });
    assert.equal(ASKS.test(here.text()), origin === MAC, origin);
  }
});

test('before the first status a Mac starts nothing that macOS would ask about', async () => {
  const mac = page(MAC), pc = page(PC);
  await mac.open();
  await pc.open();
  assert.deepEqual(mac.buttons(), ['Start a Mash', 'Join']);
  assert.deepEqual(plain(mac.press('Start a Mash')), { do: 'host', over: 'internet' });
  assert.deepEqual(plain(pc.press('Start a Mash')), { do: 'host' });
});

test('the first status of a build that knows no server moves the button of a Mac to this network', async () => {
  const mac = page(MAC);
  await mac.open();
  assert.deepEqual(plain(mac.press('Start a Mash')), { do: 'host', over: 'internet' });
  // Nothing else in this status is new to the panel, so only the first word from the app can draw it again.
  await mac.hears({ state: 'off' });
  assert.deepEqual(mac.buttons(), ['Start a Mash', 'Join']);
  assert.deepEqual(plain(mac.press('Start a Mash')), { do: 'host' });
});

// Without a connection the error is the same, so the panel can't know that macOS refused.
const CLAIM = /Mac (keeps|kept|blocks|blocked|refused)|didn't let/;

test('who waits on a Mac reads that Banana does not reach the network, and where to allow it', async () => {
  const mac = page(MAC);
  await mac.open();
  for (const waits of [{ state: 'waiting', role: 'host', code: 'ABC-DEF' }, { state: 'joining', role: 'guest' }]) {
    await mac.hears(waits);
    assert.doesNotMatch(mac.text(), /local network/i, waits.state);
    await mac.hears({ ...waits, blocked: true });
    assert.match(mac.text(), NO_WAY, waits.state);
    assert.doesNotMatch(mac.text(), CLAIM, waits.state);
    // The way out stays, and so does the code: it works the moment macOS lets Banana in.
    if (waits.code) assert.match(mac.text(), /ABC-DEF/);
    else assert.deepEqual(mac.buttons(), ['Cancel']);
    await mac.hears(waits);
    assert.doesNotMatch(mac.text(), /local network/i, `${waits.state}, let in`);
  }
  await mac.hears({ state: 'ended', role: 'guest', reason: 'blocked' });
  assert.match(mac.text(), /Banana couldn't reach the local network\. Check your connection\. For local network access, open System Settings, Privacy & Security, Local Network, and turn on Banana\./);
  assert.doesNotMatch(mac.text(), CLAIM);
  assert.deepEqual(mac.buttons(), ['Start a Mash', 'Join']);
});

test('a screen reader hears once that Banana does not reach the network, and again when that comes back', async () => {
  for (const waits of [{ state: 'waiting', role: 'host', code: 'ABC-DEF' }, { state: 'joining', role: 'guest' }]) {
    const mac = page(MAC);
    await mac.open();
    await mac.hears(waits);
    assert.equal(mac.told(), '', waits.state);
    for (const time of ['first', 'second']) {
      await mac.hears({ ...waits, blocked: true });
      assert.match(mac.told(), NO_WAY, `${waits.state}, ${time}`);
      // The next status says the same, and nobody wants to hear it over and over.
      await mac.hears({ ...waits, blocked: true });
      assert.equal(mac.told(), '', `${waits.state}, ${time}, still blocked`);
      await mac.hears(waits);
      assert.equal(mac.told(), '', `${waits.state}, ${time}, let in`);
    }
  }
});

/* The page knows of Apple Music only once the app has told where it stands (apple.js), which an app without the helper never
   does on a Mac. Settings has no row for it then. */
test('a guest on a Mac reads the lines of Windows for Apple Music, and without the helper is not sent to Settings', async t => {
  t.after(() => { AP.status = null; });
  const guest = { state: 'together', role: 'guest', title: 'Neon Coast', artist: 'Band', missing: true };
  const mac = page(MAC, { modules: true }), pc = page(PC);
  await mac.open();
  await pc.open();
  const lines = {
    noService: /Turn on Apple Music in Settings\. It starts with the next song/,
    signedOut: /Sign in to Apple Music in Settings, then join again/,
    notHere: /This song can't play here/,
    tooMany: /The host is changing songs quickly\. Banana waits a moment/,
    slowDown: /Apple Music asked Banana to slow down\. Banana tries again later/,
    failed: /Couldn't load this song/,
    noRecording: /Couldn't find this version on your services/
  };
  for (const status of [null, { state: 'signedOut' }]) {
    AP.status = status;
    for (const [why, line] of Object.entries(lines)) {
      const nowhere = !status && (why === 'noService' || why === 'signedOut');
      await mac.hears({ ...guest, service: 'apple', why });
      assert.match(mac.text(), nowhere ? /This copy of Banana doesn't have Apple Music/ : line, why);
      if (!status) assert.doesNotMatch(mac.text(), /Settings/);
      await pc.hears({ ...guest, service: 'apple', why });
      assert.match(pc.text(), line, why);
      await mac.hears({ ...guest, service: 'apple', why, role: 'host' });
      assert.match(mac.text(), /Your friend can't play this song/);
    }
  }
  // The app tells where Apple Music stands while the panel is open.
  AP.status = null;
  await mac.hears({ ...guest, service: 'apple', why: 'signedOut' });
  assert.doesNotMatch(mac.text(), /Settings/);
  AP.status = { state: 'signedOut' };
  await mac.hears({ ...guest, service: 'apple', why: 'signedOut' });
  assert.match(mac.text(), lines.signedOut);
  // The other services keep their lines, with the helper and without it.
  for (const status of [null, { state: 'connected' }]) {
    AP.status = status;
    for (const [service, name] of [['spotify', 'Spotify'], ['soundcloud', 'SoundCloud']]) {
      await mac.hears({ ...guest, service, why: 'noService' });
      assert.match(mac.text(), new RegExp(`Turn on ${name} in Settings`));
    }
  }
  // The next song plays: the line goes.
  await mac.hears({ ...guest, title: 'Next', missing: false });
  assert.doesNotMatch(mac.text(), /Apple Music/);
  // Windows never asks for that module.
  assert.ok(mac.asked.includes(MAC + '/js/apple.js') && !pc.asked.some(address => address.endsWith('/js/apple.js')));
});

test('a typed code stays when the app first tells where Apple Music stands', async t => {
  t.after(() => { AP.status = null; });
  AP.status = null;
  const mac = page(MAC, { modules: true });
  await mac.open();
  await mac.hears({ state: 'off' });
  const field = mac.find('input');
  field.value = 'ABCDE-FGHJKL';
  AP.status = { state: 'signedOut' };
  await mac.hears({ state: 'off' });
  assert.equal(mac.find('input'), field);
  assert.equal(field.value, 'ABCDE-FGHJKL');
  // The line about a missing song does change, with the same status of the Mash.
  AP.status = null;
  const missing = { state: 'together', role: 'guest', title: 'Neon Coast', artist: 'Band', missing: true, service: 'apple', why: 'signedOut' };
  await mac.hears(missing);
  assert.match(mac.text(), /This copy of Banana doesn't have Apple Music/);
  AP.status = { state: 'signedOut' };
  await mac.hears(missing);
  assert.match(mac.text(), /Sign in to Apple Music in Settings, then join again/);
});

/** The panel of one system, open at the code field. */
async function atTheCode(origin, options) {
  const here = page(origin, options);
  await here.open();
  await here.hears({ state: 'off', internet: true });
  return here;
}
function type(here, code) {
  const field = here.find('input');
  field.value = code;
  field.focus();
  field.setSelectionRange(2, 5, 'backward');
  return field;
}
const friends = online => ({ detail: online && { online: [], loaded: true, invited: [], invites: [] } });

test('a typed code stays when the panel is drawn again, with the caret and the focus where they were', async () => {
  for (const origin of [PC, MAC]) {
    const here = await atTheCode(origin);
    let field = type(here, 'K7MQ4-XP2');
    const redraws = {
      'no internet': () => here.hears({ state: 'off' }),
      'the friends come': () => { here.listeners['banana-mash'](friends(true)); return here.settle(); },
      'the friends go': () => { here.listeners['banana-mash'](friends(false)); return here.settle(); },
      'the last Mash ended': () => here.hears({ state: 'ended', role: 'guest', reason: 'wrongCode' })
    };
    for (const [why, redraw] of Object.entries(redraws)) {
      await redraw();
      const now = here.find('input');
      assert.notEqual(now, field, `${origin}, ${why}: drawn again`);
      assert.equal(now.value, 'K7MQ4-XP2', `${origin}, ${why}`);
      assert.equal(here.document.activeElement, now, `${origin}, ${why}`);
      assert.deepEqual([now.selectionStart, now.selectionEnd, now.selectionDirection], [2, 5, 'backward'], `${origin}, ${why}`);
      field = now;
    }
    // It went nowhere but the field, until Join.
    assert.doesNotMatch(JSON.stringify(here.sent), /K7MQ4/);
    here.find('form').on.submit({ preventDefault() {} });
    assert.deepEqual(plain(here.sent.at(-1).payload), { do: 'join', code: 'K7MQ4-XP2' });
  }
});

test('beside a typed code the focus stays on its button, on the panel or outside', async () => {
  for (const origin of [PC, MAC]) {
    const here = await atTheCode(origin);
    type(here, 'K7MQ4-XP2');
    const button = () => here.find('button');
    button().focus();
    await here.hears({ state: 'ended', reason: 'failed', internet: true });
    assert.equal(here.document.activeElement, button(), `${origin}, on Start a Mash`);
    // A button that is gone leaves the focus on the panel: its key must not press Join.
    here.named('On this network only').focus();
    await here.hears({ state: 'ended', reason: 'failed' });
    assert.equal(here.document.activeElement.id, 'ltPanel', `${origin}, the button is gone`);
    here.document.activeElement = null;
    await here.hears({ state: 'off', internet: true });
    assert.equal(here.document.activeElement, null, `${origin}, outside`);
    assert.equal(here.find('input').value, 'K7MQ4-XP2');
  }
});

test('a typed code does not come back after a Mash, a Cancel or a closed panel', async () => {
  for (const origin of [PC, MAC]) {
    const off = { state: 'off', internet: true };
    const passes = {
      joined: [{ state: 'joining', role: 'guest' }, { state: 'together', role: 'guest' }, { state: 'ended', role: 'guest', reason: 'left' }],
      cancelled: [{ state: 'joining', role: 'guest' }, off],
      hosted: [{ state: 'waiting', role: 'host', code: 'ABC-DEF' }, off]
    };
    for (const [what, statuses] of Object.entries(passes)) {
      let here = await atTheCode(origin);
      type(here, 'K7MQ4-XP2');
      for (const status of statuses) await here.hears(status);
      assert.equal(here.find('input').value, '', `${origin}, ${what}`);
      // All of it before the panel is drawn again.
      here = await atTheCode(origin);
      type(here, 'K7MQ4-XP2');
      for (const status of statuses) here.window.__bananaListen(status);
      await here.hears({ state: 'ended', reason: 'failed' });
      assert.equal(here.find('input').value, '', `${origin}, ${what}, at once`);
    }
    const closes = {
      button: here => here.button().on.click(),
      Escape: here => here.listeners.keydown({ key: 'Escape', stopPropagation() {} }),
      'a click outside': here => here.listeners.pointerdown({ target: null })
    };
    for (const [what, close] of Object.entries(closes)) {
      const here = await atTheCode(origin);
      const field = type(here, 'K7MQ4-XP2');
      close(here);
      assert.equal(field.value, '', `${origin}, ${what}: nothing waits in the closed panel`);
      await here.open();
      assert.equal(here.find('input').value, '', `${origin}, ${what}`);
    }
  }
});

test('the code of a link takes the place of a typed one, and stays too', async () => {
  for (const origin of [PC, MAC]) {
    const here = await atTheCode(origin), panel = () => here.document.activeElement?.id;
    type(here, 'K7MQ4-XP2');
    const offer = { n: 1, code: 'ABCDE-FGHJKL' };
    await here.hears({ state: 'off', internet: true, offer });
    assert.equal(here.find('input').value, 'ABCDE-FGHJKL', origin);
    assert.equal(panel(), 'ltPanel', origin);
    // Drawn again, it is the same code, and a key meant for the page still can't press Join.
    await here.hears({ state: 'off', offer });
    assert.equal(here.find('input').value, 'ABCDE-FGHJKL', origin);
    assert.equal(panel(), 'ltPanel', origin);
    // What the person makes of it stays as well: the link doesn't come back over it.
    type(here, 'ABCDE-FGH');
    await here.hears({ state: 'off', internet: true, offer });
    assert.equal(here.find('input').value, 'ABCDE-FGH', origin);
  }
});

test('the first drawing on a Mac waits until the page can say where Apple Music stands', async t => {
  t.after(() => { AP.status = null; });
  AP.status = { state: 'signedOut' };
  let loaded;
  const mac = page(MAC, { modules: true, late: new Promise(done => { loaded = done; }) });
  await mac.open();
  await mac.hears({ state: 'together', role: 'guest', title: 'Neon Coast', artist: 'Band', missing: true, service: 'apple', why: 'signedOut' });
  assert.doesNotMatch(mac.text(), /This copy of Banana/);
  loaded();
  await mac.settle();
  assert.match(mac.text(), /Sign in to Apple Music in Settings, then join again/);
});

test('the panel names the computer it is on', async () => {
  const mac = page(MAC), pc = page(PC);
  await mac.open();
  await pc.open();
  await mac.hears({ state: 'ended', role: 'host', reason: 'portBusy' });
  assert.match(mac.text(), /Another Mash is open on this Mac\./);
  await pc.hears({ state: 'ended', role: 'host', reason: 'portBusy' });
  assert.match(pc.text(), /Another Mash is open on this PC\./);
  await mac.hears({ state: 'ended', role: 'guest', reason: 'wrongCode' });
  await pc.hears({ state: 'ended', role: 'guest', reason: 'wrongCode' });
  for (const here of [mac, pc]) assert.match(here.text(), /That code didn't work\.(?! Codes)/);
  assert.equal((source.match(/\bPC\b/g) ?? []).length, 1, 'no other line of the panel names a PC');
});

/* On a Mac the script that the app injects has no address of its own, so a bare path leads nowhere: no cover, no toast. */
test('the panel asks for the modules of the page by their whole address', async () => {
  for (const origin of [PC, MAC]) {
    const here = page(origin);
    await here.hears({ state: 'off' });
    assert.ok(here.asked.includes(origin + '/js/ui/toast.js') && here.asked.includes(origin + '/js/addons.js'), origin);
    for (const name of here.asked) {
      assert.ok(name.startsWith(origin + '/js/'), name);
      assert.ok(readFileSync(new URL('../../ui' + name.slice(origin.length), import.meta.url)).length, name);
    }
  }
});

test('the panel speaks to the account only in a build that has one', async () => {
  const wanted = [true, false, true, false, true, false].map(on => ({ do: 'mashPopup', on }));
  for (const origin of [PC, MAC]) {
    for (const account of [false, true]) {
      const here = page(origin, { account });
      await here.open();
      here.document.visibilityState = 'hidden';
      here.listeners.visibilitychange();
      here.document.visibilityState = 'visible';
      here.listeners.visibilitychange();
      here.button().on.click();
      await here.open();
      here.button().on.click();
      const told = plain(here.sent.filter(frame => frame.op !== 'listenTogether'));
      assert.deepEqual(told.map(frame => [frame.op, frame.payload]), account ? wanted.map(payload => ['account', payload]) : [], `${origin}, account: ${account}`);
    }
  }
});
