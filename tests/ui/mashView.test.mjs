// The Mash in the interface: the host's queue in a guest's Up next, and the pop-up's own parts (Sync, the door, the host's
// controls, the split cover). All data here is made up; the pixels were looked at in a real browser.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv } from './env.mjs';

installEnv();
const mq = await import('../../ui/js/player/mashQueue.js');
const panel = readFileSync(new URL('../../crates/banana-desktop/assets/listen/panel.js', import.meta.url), 'utf8');
const people = [{ id: 'p0', name: 'Nate', handle: 'nate', host: true }, { id: 'p1', name: 'Ana <b>', handle: 'ana' }];

test('outside a Mash there is no host queue, so the own Up next shows', () => {
  mq.setMashQueue(null, people);
  assert.equal(mq.mashQueueHtml(), null);
  assert.equal(mq.mashQueueOn(), false);
  assert.equal(mq.mashQueueKey(), '');
});

test("a guest's Up next is the host's queue, with a small picture of the guest who added a song", () => {
  mq.setMashQueue([{ id: 'q1', title: 'Midnight City', artist: 'M83' }, { id: 'q2', title: 'Neon <i>', artist: 'Robin', by: 'p1' }], people);
  const html = mq.mashQueueHtml();
  assert.equal((html.match(/class="uprow mashrow"/g) || []).length, 2);
  assert.equal((html.match(/data-mash-person=/g) || []).length, 1, 'only the song a guest added has a picture');
  assert.match(html, /Added by Ana &lt;b&gt;/);
  assert.doesNotMatch(html, /<i>|<b>/, 'titles and names are escaped');
  assert.doesNotMatch(html, /data-act=/, 'the host plays these songs; the rows have no buttons of their own');
  assert.notEqual(mq.mashQueueKey(), '');
});

test('a song of somebody who left has no picture, and the pictures of the others stay theirs', () => {
  const queue = [{ id: 'q1', title: 'One', artist: 'A', by: 'p1' }, { id: 'q2', title: 'Two', artist: 'B', by: 'p2' }, { id: 'q3', title: 'Three', artist: 'C', by: 'p9' }];
  const host = { id: 'p0', name: 'Host', host: true }, bo = { id: 'p2', name: 'Bo' };
  const marks = () => [...mq.mashQueueHtml().matchAll(/title="Added by ([^"]*)"|class="uprow mashrow"/g)].flatMap(x => x[1] || []);
  mq.setMashQueue(queue, [host, { id: 'p1', name: 'Ana' }, bo]);
  assert.deepEqual(marks(), ['Ana', 'Bo']);
  const key = mq.mashQueueKey();
  mq.setMashQueue(queue, [host, bo]);
  assert.notEqual(mq.mashQueueKey(), key, 'the list is drawn again when somebody leaves');
  assert.deepEqual(marks(), ['Bo']);
  // Ana is back under a new number: her old songs stay nobody's.
  mq.setMashQueue(queue, [host, bo, { id: 'p3', name: 'Ana' }]);
  assert.deepEqual(marks(), ['Bo']);
  mq.setMashQueue(null, []);
});

test('an empty host queue reads as empty, and at most 50 songs come in', () => {
  mq.setMashQueue([], people);
  assert.match(mq.mashQueueHtml(), /Nothing queued\./);
  mq.setMashQueue(Array.from({ length: 80 }, (_, i) => ({ id: 'q' + i, title: 'T' + i, artist: 'A' })), people);
  assert.equal((mq.mashQueueHtml().match(/mashrow/g) || []).length, 50);
  mq.setMashQueue(null, []);
});

test('Sync shows only while the guest plays a song of their own, and sends sync', () => {
  const together = panel.slice(panel.indexOf('case "together"'), panel.indexOf('default: {'));
  assert.match(together, /const own = !host && status\.own === true/);
  assert.match(together, /if \(own && status\.hostSong\) parts\.push\(hostRow\(m\)\)/);
  // Sync sits at the end of the host's song row, sized to its word, not as a full-width button.
  const host = panel.slice(panel.indexOf('function hostRow'), panel.indexOf('function content'));
  assert.match(host, /row\.append\(tx, btn\("Sync", "primary lt-sync", \(\) => send\(\{ do: "sync" \}\)\)\)/);
  assert.doesNotMatch(panel, /"primary wide lt-sync"/);
});

test('Leave is the door icon, named Leave for a guest and End for the host', () => {
  assert.match(panel, /iconBtn\(DOOR, host \? "End" : "Leave", \(\) => send\(\{ do: "leave" \}\)\)/);
  assert.doesNotMatch(panel, /btn\(host \? "End" : "Leave"/);
});

test("the host's controls and Add people show only to whom they belong", () => {
  const together = panel.slice(panel.indexOf('case "together"'), panel.indexOf('default: {'));
  assert.match(together, /if \(can\.invite\) buttons\.push\(iconBtn\(INVITE, "Add people"/);
  assert.match(together, /if \(host && \["add", "invite"\]\.some\(.*\)\) buttons\.push\(iconBtn\(SLIDERS, "Host controls"/, 'no host controls without a rule the core sends');
  assert.match(together, /if \(host && rulesOpen\) parts\.push\(rulesMenu\(\)\)/);
  const menu = panel.slice(panel.indexOf('function rulesMenu'), panel.indexOf('function morePart'));
  assert.match(menu, /"Add songs"/);
  assert.match(menu, /"Invite people"/);
  assert.match(menu, /const shown = \(key\) => \(now\[key\] === "host" \|\| now\[key\] === "all"\) && [\s\S]*filter\(\(\[key\]\) => shown\(key\)\)/, 'a rule the core does not send is not offered');
  assert.match(menu, /const next = \{ do: "rules" \}/);
});

test('the split cover is only for a guest with a song of their own, and only on the big covers', () => {
  const split = panel.slice(panel.indexOf('function syncSplit'), panel.indexOf('function queueSplit'));
  assert.match(split, /status\.role !== "host" && status\.own === true && status\.hostSong/);
  assert.match(split, /#np \.bigart/);
  assert.doesNotMatch(split, /barcover|\.mini /, 'the bar and mini player keep the own cover');
  assert.match(split, /filter\(\(t\) => !t\.closest\("\.lt-split"\)\)/, 'a half is never split again');
});

test("the host's half keeps the cover heard with the host, and never shows the guest's own", () => {
  const code = panel.slice(panel.indexOf('let hostCover = null;'), panel.indexOf("// The host's song, while the guest plays"));
  let cur = { id: 'a', title: 'Hosts (feat. Ana)', artist: 'Band & Ana' };
  const files = { a: { art: '/art/a' }, 'l.b': { art: '/art/b' } };
  const m = {
    state: { curSong: () => cur, artistName: (s) => s.artist },
    art: { songCover: (id) => files[id] || { cover: ['blank'] } },
    color: { fallbackCover: (key) => ['drawn', key] },
  };
  const make = new Function('M', `let status = {}; ${code} return { tick: keepCover, say(next) { status = next; keepCover(); }, art: () => hostArt(M) };`);
  const page = make(m);
  const hosts = { title: 'Hosts', artist: 'Band' };
  page.say({ state: 'together', role: 'guest', ...hosts });
  // The guest starts a song of another artist whose title begins the same, before the core has said so.
  cur = { id: 'mine', title: 'Hosts of Heaven', artist: 'Me' };
  files.mine = { art: '/art/mine' };
  page.tick();
  page.say({ state: 'together', role: 'guest', own: true, title: 'Mine', artist: 'Me', hostSong: hosts });
  assert.equal(page.art().art, '/art/a');
  // The host's next song was never heard here: a file of this PC has its cover, any other song gets a drawn one.
  page.say({ state: 'together', role: 'guest', own: true, title: 'Mine', artist: 'Me', hostSong: { title: 'Next', artist: 'Band', id: 'l.b' } });
  assert.equal(page.art().art, '/art/b');
  page.say({ state: 'together', role: 'guest', own: true, title: 'Mine', artist: 'Me', hostSong: { title: 'Later', artist: 'Band' } });
  assert.deepEqual(page.art(), { cover: ['drawn', 'Later\u0000Band'] });
});

test("the guest's own cover shows with the accents of its file written another way than the host's", () => {
  const row = panel.slice(panel.indexOf('function songRow'), panel.indexOf('// The cover of the song heard with the host'));
  const kept = panel.slice(panel.indexOf('let hostCover = null;'), panel.indexOf("// The host's song, while the guest plays"));
  const whole = 'Caf\u00e9', apart = 'Cafe\u0301';
  for (const [host, guest] of [[whole, apart], [apart, whole]]) {
    const cur = { id: 'l.1', title: guest, artist: guest };
    const M = {
      state: { curSong: () => cur, artistName: s => s.artist },
      color: { fallbackCover: () => ['drawn'] },
      cover: { coverArt: () => 'own cover' },
      art: { artHtml: () => 'drawn cover', songCover: () => ({ art: '/art/own.jpg' }) }
    };
    const el = () => ({ html: '', insertAdjacentHTML(_, html) { this.html += html; }, append() {} });
    const page = new Function('M', 'el', `let status = {}; ${row} ${kept} return { say(next) { status = next; keepCover(); }, row: () => songRow(M).html, kept: () => hostArt(M) };`)(M, el);
    page.say({ state: 'together', title: host, artist: host });
    assert.equal(page.row(), 'own cover');
    page.say({ state: 'together', own: true, title: 'Mine', artist: 'Me', hostSong: { title: host, artist: host } });
    assert.deepEqual(page.kept(), { art: '/art/own.jpg' });
    // Without the accent it is another song.
    page.say({ state: 'together', title: 'Cafe', artist: 'Cafe' });
    assert.equal(page.row(), 'drawn cover');
  }
});

test("full screen's Up next is the host's queue in a Mash too, without Clear, and the own queue after", async () => {
  const fs = await import('../../ui/js/player/fullscreen.js');
  mq.setMashQueue([{ id: 'q1', title: 'Host Song', artist: 'Nate' }, { id: 'q2', title: 'Guest Pick', artist: 'Ana', by: 'p1' }], people);
  const html = fs.queueHtml();
  assert.equal((html.match(/class="uprow mashrow"/g) || []).length, 2);
  assert.equal((html.match(/data-mash-person=/g) || []).length, 1);
  assert.doesNotMatch(html, /data-act="clearQ"/);
  mq.setMashQueue(null, []);
  assert.doesNotMatch(fs.queueHtml(), /mashrow/);
  const src = readFileSync(new URL('../../ui/js/player/fullscreen.js', import.meta.url), 'utf8');
  assert.match(src, /mashQueueKey\(\)\]\);/, 'a change of the host queue draws full screen again');
  assert.match(src, /q\.innerHTML = queueHtml\(\); fillMashPics\(q\);/);
});

test('each Copy copies the code beside it', () => {
  assert.match(panel, /function codeRow\(code\)[\s\S]*?writeText\(code \|\| ""\)[\s\S]*?row\.append\(el\("div", "lt-code[^\n]*code\), copy\)/);
  const more = panel.slice(panel.indexOf('function morePart'), panel.indexOf("// Banana's own modules"));
  assert.match(more, /codeRow\(status\.more\)/);
  assert.match(panel, /parts\.push\(el\("div", "mh", "Your code"\), codeRow\(status\.code\)\)/);
  assert.doesNotMatch(panel, /copyBtn|codeRow\(\)/);
});

test("the host's controls: \"Guests can\", two rows with the switch of Settings, on is every guest, off is only the host", () => {
  const menu = panel.slice(panel.indexOf('function rulesMenu'), panel.indexOf('function morePart'));
  assert.match(menu, /el\("div", "mh", "Guests can"\)/);
  assert.match(menu, /\[\["add", "Add songs", ADD_SONGS\], \["invite", "Invite people", INVITE\]\]/);
  assert.match(menu, /kit\.switchHtml\(/, 'the one switch builder of Settings, no second copy');
  assert.match(menu, /on: now\[key\] === "all"/);
  assert.match(menu, /label: "Guests can " \+ head\.toLowerCase\(\)/, 'named "Guests can add songs" for screen readers');
  assert.match(menu, /row\.addEventListener\("click", flip\)/, 'a click anywhere on the row flips it');
  assert.match(menu, /on \? "all" : "host"/);
  assert.match(panel, /import\("\/js\/views\/settingsKit\.js"\)/);
  assert.doesNotMatch(panel, /kseg|Only me|Everyone|Who can/);
});

test('the door is whole, its arrow leaves to the right, and it is not the Sign out icon of Settings', () => {
  const door = /const DOOR = '([^']*)'/.exec(panel)[1];
  assert.match(door, /M13 12h8\.5M18\.5 9l3 3-3 3/);
  const icons = readFileSync(new URL('../../ui/js/ui/icons.js', import.meta.url), 'utf8');
  const logOut = /"log-out": '([^']*)'/.exec(icons)[1];
  assert.notEqual(door.replace(/<\/?svg[^>]*>/g, ''), logOut);
});

test('the split cover has a gap between its halves and names the host\'s song on hover; the online dot is not cut off', () => {
  assert.match(panel, /\.lt-split::after\{[^}]*height:2px;background:var\(--lt-gap,var\(--bg\)\)\}/);
  assert.match(panel, /bot\.title = \[hs\.title, hs\.artist\]\.filter\(Boolean\)\.join\(" \\u00b7 "\)/);
  assert.doesNotMatch(panel, /\.lt-pic\{overflow:hidden\}/, 'the round picture does not clip its own dot');
  assert.match(panel, /\.ltpanel \.lt-pic::after\{content:"";position:absolute;right:0;bottom:0;/);
});

test("a guest's Add to queue goes through the pop-up, and the page itself names nothing of a build without the Mash", () => {
  const page = readFileSync(new URL('../../ui/js/host/commands.js', import.meta.url), 'utf8');
  assert.doesNotMatch(page, /listenTogether|__bananaListen/);
  assert.match(page, /const songs = ids\.map\(mashSong\)\.filter\(Boolean\);\s+if \(songs\.length\) window\.__bananaMash\.add\(songs\);/);
  assert.match(panel, /"__bananaMash"[\s\S]{0,160}status: \(\) => status, add: addSongs \}/);
  // Each Mash counts its answers from 1, so the page keeps no last number.
  assert.doesNotMatch(page, /mashHeard/);
});

// A piece of the panel's own code, run alone.
const piece = (from, to, args, rest) => new Function(...args, panel.slice(panel.indexOf(from), panel.indexOf(to)) + rest);

test('one press sends at most ten songs, as many as a host takes in a minute, and says how many it left out', () => {
  const run = piece('const ADD_MOST', '// The page\'s Add to queue asks', ['send'], 'return addSongs;');
  const add = n => { const sent = []; run(x => sent.push(x))(Array.from({ length: n }, (_, i) => ({ title: 'T' + i }))); return sent; };
  assert.deepEqual(add(1), [{ do: 'add', song: { title: 'T0' } }]);
  assert.deepEqual(add(3), [{ do: 'add', song: { title: 'T0' }, follows: true }, { do: 'add', song: { title: 'T1' }, follows: true }, { do: 'add', song: { title: 'T2' } }]);
  const many = add(14);
  assert.equal(many.length, 10);
  assert.ok(many.slice(0, 9).every(x => x.follows === true && !('left' in x)));
  assert.deepEqual(many[9], { do: 'add', song: { title: 'T9' }, left: 4 });
  assert.deepEqual(add(0), []);
  const one = []; run(x => one.push(x))([{ title: 'T', local: 'l.1' }]);
  assert.deepEqual(one, [{ do: 'add', song: { title: 'T' }, local: 'l.1' }], 'the id of this PC stays beside the song, which crosses');
  const core = readFileSync(new URL('../../crates/banana-desktop/src/listen.rs', import.meta.url), 'utf8');
  assert.equal(/const ADD_MOST = (\d+);/.exec(panel)[1], /const ADDS_PER_GUEST: usize = (\d+);/.exec(core)[1], 'the page and the host agree');
});

test('"Invite people" shows only in a Mash over the internet', () => {
  const src = /const shown = (\(key\) => .*);/.exec(panel)[1];
  const shown = status => ['add', 'invite'].filter(new Function('now', 'status', 'return ' + src)(status.rules, status));
  const rules = { add: 'all', invite: 'host' };
  assert.deepEqual(shown({ rules, overInternet: true }), ['add', 'invite']);
  assert.deepEqual(shown({ rules }), ['add'], 'the core leaves the field out on this network only');
  assert.deepEqual(shown({ rules: { add: 'all' }, overInternet: true }), ['add']);
});

test('a host without an account is named once', () => {
  const src = /const names = sorted\.map\((.*)\);/.exec(panel)[1], name = new Function('return ' + src)();
  assert.equal(name({ name: 'Host', host: true }), 'Host');
  assert.equal(name({ name: 'Nate', handle: 'nate', host: true }), 'Nate (host)');
  assert.equal(name({ name: 'Host', handle: 'host', host: true }), 'Host (host)', 'somebody whose account is named Host');
  assert.equal(name({ name: 'Host', host: true, me: true }), 'You (host)');
  assert.equal(name({ name: 'Guest 1' }), 'Guest 1');
  assert.equal(name({ name: 'Guest 1', me: true }), 'You');
});

// The part of the pop-up that asks for a code, run as it is with a made-up clock, page and Banana.
function codePart() {
  const src = panel.slice(panel.indexOf('const CODE_WAIT_MS'), panel.indexOf("// Banana's own modules"));
  let clock = 0, next = 1;
  const timers = new Map(), sent = [], said = [];
  const node = (cls, text) => ({ cls, text, kids: [], append(...k) { this.kids.push(...k); } });
  const run = new Function('status0', 'send', 'draw', 'say', 'setTimeout', 'clearTimeout', 'el', 'btn', 'codeRow', 'friendsPart',
    'let status = status0;' + src + `return {set(s){status=s; if (status.more || status.state !== "together") codeSettled();}, part: () => morePart().kids};`);
  const page = run({ state: 'together', can: { invite: true } }, m => sent.push(m.do), () => {}, t => said.push(t),
    (fn, ms) => { timers.set(next, { fn, at: clock + ms }); return next++; }, id => timers.delete(id),
    (tag, cls, text) => node(cls, text), (label, kind, click) => ({ text: label, click }), code => node('code', code), () => []);
  return { ...page, sent, said, texts: () => page.part().map(k => k.text), press: () => page.part().find(k => k.click).click(),
    wait(ms) { clock += ms; for (const [id, t] of [...timers]) if (t.at <= clock) { timers.delete(id); t.fn(); } } };
}
assert.match(panel, /if \(status\.more \|\| status\.state !== "together"\) codeSettled\(\);/);
const inMash = extra => ({ state: 'together', can: { invite: true }, ...extra });

test('Get a code says that it waits, and after 20 seconds that no code came, with the button back', () => {
  const p = codePart();
  assert.deepEqual(p.texts(), ['Get a code']);
  p.press();
  assert.deepEqual(p.sent, ['more']);
  assert.deepEqual(p.texts(), ['Getting a code…']);
  p.set(inMash({ title: 'Another song' }));
  p.wait(19999);
  assert.deepEqual(p.texts(), ['Getting a code…'], 'other news does not end the wait');
  p.wait(1);
  assert.deepEqual(p.texts(), ['No code came. Try again', 'Get a code']);
  assert.deepEqual(p.said, ['No code came. Try again']);
  p.press();
  assert.deepEqual(p.texts(), ['Getting a code…']);
  assert.deepEqual(p.sent, ['more', 'more']);
});

test('a code in time ends the wait without a word, and a late one still shows', () => {
  const p = codePart();
  p.press();
  p.set(inMash({ more: 'K7MQ4-XP2RT9' }));
  assert.deepEqual(p.texts(), ['Code for one more', 'K7MQ4-XP2RT9']);
  p.wait(60000);
  assert.deepEqual(p.said, []);
  p.set(inMash());
  assert.deepEqual(p.texts(), ['Get a code'], 'the code was used');
  p.press();
  p.wait(20000);
  p.set(inMash({ more: 'AAAAA-BBBBBB' }));
  assert.deepEqual(p.texts(), ['Code for one more', 'AAAAA-BBBBBB']);
  p.set(inMash());
  assert.deepEqual(p.texts(), ['Get a code'], 'the old line does not come back');
});

test('leaving the Mash, or a host who stops guests from inviting, ends the wait without a word', () => {
  const p = codePart();
  p.press();
  p.set({ state: 'ended' });
  p.wait(60000);
  p.set(inMash());
  p.press();
  p.set(inMash({ can: { invite: false } }));
  p.wait(60000);
  assert.deepEqual(p.said, []);
  p.set(inMash());
  assert.deepEqual(p.texts(), ['Get a code']);
});
