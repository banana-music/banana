// The Listen together panel (crates/banana-desktop/assets/listen/panel.js), run the way the app injects it: the file is a
// function, and `panel_script` in listen.rs ends it with the page's origin and whether this is a Mac.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';

const source = readFileSync(new URL('../../crates/banana-desktop/assets/listen/panel.js', import.meta.url), 'utf8');
const LOAD = 'import(';
assert.equal(source.split(LOAD).length, 2, 'the panel loads the modules of the page in one place');
const PC = 'https://banana.localhost', MAC = 'banana://localhost';

/** Just enough of a page for the panel. */
function element(tag) {
  const node = {
    tag, kids: [], attrs: {}, on: {}, dataset: {}, style: {}, own: '', className: '', hidden: false, isConnected: true,
    classList: { add() {}, toggle() {}, contains: () => false },
    get textContent() { return node.own + node.kids.map(kid => kid.textContent).join(' '); },
    set textContent(text) { node.own = text; },
    set innerHTML(_) {},
    append(...kids) { node.kids.push(...kids); },
    insertBefore(kid) { node.kids.push(kid); },
    replaceChildren(...kids) { node.kids = kids; },
    insertAdjacentHTML() {},
    setAttribute(name, value) { node.attrs[name] = value; },
    addEventListener(type, run) { node.on[type] = run; },
    all: () => [node, ...node.kids.flatMap(kid => kid.all())],
    querySelector: wanted => node.all().find(kid => kid.tag === wanted) ?? null,
    contains: other => node.all().includes(other),
    getBoundingClientRect: () => ({ left: 0, right: 0, top: 0, width: 0 }),
    focus() {}
  };
  return node;
}

/** The page at `origin` with the script of an app built for `built`. */
function page(origin, { built = origin, mac = built === MAC, account = false } = {}) {
  const sent = [], asked = [], timers = [], bar = element('div'), body = element('body');
  bar.querySelector = () => element('button');
  const listeners = {};
  const document = {
    readyState: 'complete', body, activeElement: null, adoptedStyleSheets: [], createElement: element,
    documentElement: { classList: { contains: () => false } },
    querySelector: wanted => wanted === '#bar .right' ? bar : null,
    querySelectorAll: () => [],
    addEventListener: (type, run) => { listeners[type] = run; }
  };
  const window = vm.createContext({
    location: { origin }, document, addEventListener() {}, setInterval() {}, setTimeout: run => timers.push(run), clearTimeout() {}, innerWidth: 1000,
    CSSStyleSheet: class { replaceSync() {} }, MutationObserver: class { observe() {} },
    ipc: { postMessage: text => sent.push(JSON.parse(text)) },
    moduleAt: async address => { asked.push(address); throw new Error('no modules here'); }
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

test('a guest on a Mac is never told to turn on Apple Music', async () => {
  const guest = { state: 'together', role: 'guest', title: 'Neon Coast', artist: 'Band', missing: true };
  const mac = page(MAC), pc = page(PC);
  await mac.open();
  await pc.open();
  for (const why of ['noService', 'signedOut', 'notHere', 'failed']) {
    await mac.hears({ ...guest, service: 'apple', why });
    assert.match(mac.text(), /Apple Music isn't available on Mac yet/, why);
    assert.doesNotMatch(mac.text(), /Settings/);
    await mac.hears({ ...guest, service: 'apple', why, role: 'host' });
    assert.match(mac.text(), /Your friend can't play this song/);
  }
  await pc.hears({ ...guest, service: 'apple', why: 'noService' });
  assert.match(pc.text(), /Turn on Apple Music in Settings\. It starts with the next song/);
  // The services that a Mac has keep their lines.
  for (const [service, name] of [['spotify', 'Spotify'], ['soundcloud', 'SoundCloud']]) {
    await mac.hears({ ...guest, service, why: 'noService' });
    assert.match(mac.text(), new RegExp(`Turn on ${name} in Settings`));
  }
  // The next song plays: the line goes.
  await mac.hears({ ...guest, title: 'Next', missing: false });
  assert.doesNotMatch(mac.text(), /Apple Music/);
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
