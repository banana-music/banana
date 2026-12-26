// SoundCloud in the page: a pasted link becomes one host request, and every SoundCloud item shows
// its uploader, SoundCloud's logo linked to the work and a link to the original page before it plays.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv } from './env.mjs';

const env = installEnv();
const { onBridge } = await import('../../ui/js/host.js');
const { S, Lib, metaOf, song, store } = await import('../../ui/js/state.js');
const { RECENT_SONGS } = await import('../../ui/js/logic/recentSongs.js');
const { renderNP } = await import('../../ui/js/player/nowplaying.js');
const { nowHtml } = await import('../../ui/js/player/bar.js');
const { setRoute } = await import('../../ui/js/router.js');
const { viewSearch } = await import('../../ui/js/views/search.js');
const sc = await import('../../ui/js/soundcloud.js');
const { SC, addLink, parseLink, looksLikeSoundCloud, MESSAGES, LOOKUP_TIMEOUT_MS, PLAYLIST_TIMEOUT_MS } = sc;
const { esc } = await import('../../ui/js/ui/dom.js');
// Messages appear in markup, so apostrophes arrive escaped.
const M = Object.fromEntries(Object.entries(MESSAGES).map(([k, v]) => [k, esc(v)]));

const BAD = '"><img src=x onerror=alert(1)>';
const ESCAPED = '&quot;&gt;&lt;img src=x onerror=alert(1)&gt;';
const TRACK = 'https://soundcloud.com/artist/track';
const MIX = 'https://soundcloud.com/curator/sets/mix';
const SONG = 'https://soundcloud.com/curator/song';
const ART = '/art/0123456789abcdef0123456789abcdef.jpg';
const entry = (id, link, extra = {}, origin = {}) => ({
  entry: { id, track: { identity: { soundCloud: link }, title: 'Title', artist: 'Uploader', album: null, durationMs: null, ...extra }, origin: { soundCloud: origin } },
  availability: { state: 'confirmed' }
});
const snapshot = (current, picks = []) => onBridge({ op: 'snapshot', payload: { state: 'open', rev: 1, current, picks, lane: [], playing: true, positionMs: 0, shuffle: false, repeat: 'off', canNext: picks.length > 0, hasHistory: false } });
const links = html => [...html.matchAll(/<a\b[^>]*>/g)].map(m => m[0]);
const hrefs = html => links(html).map(a => /href="([^"]*)"/.exec(a)[1]);

test('pasted links become the canonical public permalink or a named problem', () => {
  for (const [text, link] of [
    ['https://soundcloud.com/artist/track', TRACK],
    ['  https://www.soundcloud.com/artist/track/?si=abc&utm_source=clipboard  ', TRACK],
    ['soundcloud.com/artist/track#t=1:00', TRACK],
    ['https://m.soundcloud.com/curator/song', SONG],
    ['http://soundcloud.com/artist/track?in=curator/sets/mix', TRACK],
    [MIX, MIX],
    ['https://m.soundcloud.com/curator/sets/mix/?si=1', MIX],
  ]) assert.deepEqual(parseLink(text), { link }, text);
  for (const [text, error] of [
    ['https://on.soundcloud.com/AbCd', 'short'],
    ['https://soundcloud.com/artist/track/s-AbC123', 'private'],
    ['https://soundcloud.com/curator/sets/mix/s-AbC123', 'private'],
    ['https://soundcloud.com/artist/track?secret_token=s-AbC', 'private'],
    ['https://soundcloud.com/artist', 'notTrack'],
    ['https://soundcloud.com/artist/likes', 'notTrack'],
    ['https://soundcloud.com/discover/sets/new', 'notTrack'],
    ['https://soundcloud.com/search/sounds', 'notTrack'],
    ['https://soundcloud.com:8443/artist/track', 'notTrack'],
    ['https://user@soundcloud.com/artist/track', 'notTrack'],
    ['https://soundcloud.com/art%2fist/track', 'notTrack'],
    ['https://soundcloud.com.evil.test/artist/track', 'notTrack'],
    ['https://example.com/artist/track', 'notTrack'],
  ]) assert.deepEqual(parseLink(text), { error }, text);
  assert.equal(looksLikeSoundCloud('lo-fi beats'), false);
  assert.equal(looksLikeSoundCloud('https://soundcloud.com.evil.test/a/b'), false);
  assert.equal(looksLikeSoundCloud('on.soundcloud.com/x'), true);
});

test('a SoundCloud item credits its uploader with a linked logo and the original page everywhere it plays', () => {
  snapshot(entry(5, TRACK, { title: BAD, artist: BAD, durationMs: 200000 }, { thumbnailUrl: ART }), [entry(6, SONG, { title: 'Song', artist: 'Curator' })]);
  assert.equal(S.cur.song, 'sc.5');
  renderNP();
  const np = env.el('#np').innerHTML;
  const npMain = np.slice(0, np.indexOf('class="uplist"'));
  const escaped = ESCAPED.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  assert.match(npMain, new RegExp('<div class="sub ellipsis"><span data-artist-name="' + escaped + '" data-artist-source="soundcloud">' + escaped + '</span></div>'), 'uploader appears in the artist line, escaped, as an artist menu target');
  assert.ok(!np.includes('From SoundCloud, uploaded by'), 'redundant credit sentence is removed');
  assert.ok(!np.includes('class="scby"'), 'removed sentence class is absent');
  assert.ok(!np.includes('<img src=x'), 'host text never becomes markup');
  assert.ok(!np.includes('Open on SoundCloud'), 'no visible Open on SoundCloud link in Now playing');
  assert.ok(np.includes('src="' + ART + '"'), 'artwork comes from the local art route');
  assert.ok(!np.includes('data-act="like"'), 'the panel has no heart for any song; the bar has it');
  assert.deepEqual(links(np), [], 'Now playing and Up next keep SoundCloud logos non-clickable');
  assert.deepEqual(hrefs(np), []);
  assert.match(np, /<span class="sclogo sclogo-static sclogo-row" role="img" aria-label="SoundCloud"><svg class="scmark"/);
  assert.match(np, /<img class="logo-dark" alt="" src="\/img\/soundcloud-logo-white\.png"/);
  assert.match(np, /<img class="logo-light" alt="" src="\/img\/soundcloud-logo-black\.png"/);
  const bar = nowHtml(song(S.cur.song));
  assert.ok(bar.includes(ESCAPED), 'the bar keeps the uploader');
  assert.deepEqual(hrefs(bar), [], 'the bar logo is non-clickable');
  // The logo lives inside the text column, after the title and uploader, never as a sibling that
  // takes the column's width (live testing found the title and uploader rendered at 0px).
  assert.match(bar, /^<div class="now" id="barNow"><div class="barcover"><button class="open" data-act="openFS"[^>]*><span class="art[^"]*">.*?<\/span><\/button><button class="coverarrow up" data-act="showCover" aria-label="Show bigger cover"[^>]*><svg[^>]*>.*?<\/svg><\/button><\/div><div class="ellipsis sctext"><div class="tl ellipsis" tabindex="0">[^<]*<\/div><div class="ar ellipsis"><span data-artist-name="[^"]*" data-artist-source="soundcloud">[^<]*<\/span><\/div><span class="sclogo sclogo-static sclogo-bar"[^>]*>.*<\/span><\/div><button class="heart "[^>]*>.*<\/button><\/div>$/);
});

test('a SoundCloud Up next row puts the cloud mark and uploader under the title and keeps the duration at the right', () => {
  const LONG = 'A SoundCloud Title Long Enough To Truncate In The Queue Panel';
  snapshot(entry(20, SONG, { title: 'Playing Now', artist: 'Curator', durationMs: 100000 }), [entry(21, TRACK, { title: LONG, artist: 'inoqx', durationMs: 200000 })]);
  renderNP();
  const np = env.el('#np').innerHTML;
  const row = /<div class="uprow sc"[^]*?<\/div>/.exec(np.slice(np.indexOf('class="uplist"')))[0];
  const btn = /<button class="upbtn"[^]*?<\/button>/.exec(row)[0];
  assert.equal((btn.match(/<button\b/g) || []).length, 1, 'the row jump button holds no nested button');
  assert.ok(btn.includes(esc(LONG)), 'the long title stays inside the jump button');
  assert.match(btn, /<\/span><span class="ar ellipsis db"><span class="sclogo sclogo-static sclogo-row" role="img" aria-label="SoundCloud"><svg class="scmark"[^]*?<\/svg><\/span><span data-artist-name="inoqx" data-artist-source="soundcloud">inoqx<\/span>\s*<\/span><\/span><\/button>$/);
  assert.match(row, /<\/button><button class="iconbtn" data-act="rowMore"/, 'the More button follows the jump button');
  assert.match(row, /<span class="upend"><span class="upside"><span class="tm">3:20<\/span><button class="upact"/, 'the duration is back in the end column');
  assert.equal((row.match(/class="sclogo /g) || []).length, 1, 'one cloud mark in the row, on the artist line');
  assert.ok(!/<span class="upend">[^]*?sclogo/.exec(row), 'the end column holds only the duration and remove control');
});

// Every class on SoundCloud credit markup is SoundCloud-specific or a shared text class. The first
// build reused "bar" and "row" as modifiers; "bar" is the player bar's own grid, which made the logo
// a 640px grid and pushed the title and uploader out of view.
test('SoundCloud credit markup reuses no layout class', () => {
  snapshot(entry(12, TRACK, { title: 'T', artist: 'U' }), [entry(13, SONG, { title: 'S', artist: 'C' })]);
  renderNP();
  const shared = new Set(['ellipsis', 'tl', 'ar', 'db', 'warn', 'textlink', 'mini', 'now', 'un', 'nowin', 'nowfix', 'art', 'tx', 'upbtn', 'uprow', 'upend', 'upside', 'upgrip', 'upact', 'nptitle', 'sub', 'bigart', 'npwarn', 'open', 'barcover', 'coverarrow', 'up', 'sleepbtn', 'sleepon', 'sleepleft']);
  const markup = [env.el('#np').innerHTML, nowHtml(song(S.cur.song)), sc.linkPanel(TRACK)].join('');
  const used = new Set([...markup.matchAll(/class="([^"]*)"/g)].flatMap(m => m[1].split(/\s+/)).filter(Boolean));
  const odd = [...used].filter(c => !shared.has(c) && !/^(?:sc|logo-)/.test(c) && !['h3', 'pagehead', 'sec', 'sr', 'btn', 'primary', 'rule', 'uphead', 'linkbtn', 'uplist', 'nphead', 'nphbtns', 'iconbtn', 'blank', 'npblank', 'heart', 'hburst'].includes(c));
  assert.deepEqual(odd, []);
  assert.ok(!used.has('bar') && !used.has('row'), 'no player-bar or row class on credit markup');
});

test('an unavailable SoundCloud item keeps its uploader, logo and links beside the error', () => {
  const down = (id, link, extra) => ({ ...entry(id, link, extra), availability: { state: 'unavailable', reason: 'soundCloudUnavailable' } });
  onBridge({ op: 'snapshot', payload: { state: 'open', rev: 2, current: down(14, TRACK, { title: 'Gone', artist: 'Uploader A' }), picks: [down(15, SONG, { title: 'Later', artist: 'Uploader B' })], lane: [], playing: false, positionMs: 0, shuffle: false, repeat: 'off', canNext: true, hasHistory: false } });
  renderNP();
  const np = env.el('#np').innerHTML;
  const reason = esc("SoundCloud couldn't play this");
  // Up next: the uploader stays above the reason, the logo links the work, Retry stays available.
  const row = /<div class="uprow sc"[^]*?<\/div>/.exec(np.slice(np.indexOf('class="uplist"')))[0];
  assert.match(row, /<span class="ar ellipsis db"><span class="sclogo sclogo-static sclogo-row" role="img" aria-label="SoundCloud"><svg class="scmark"[^]*?<\/svg><\/span><span data-artist-name="Uploader B" data-artist-source="soundcloud">Uploader B<\/span><\/span><span class="ar warn ellipsis db">/);
  assert.ok(row.includes(reason));
  assert.match(row, /<span class="sclogo sclogo-static sclogo-row" role="img" aria-label="SoundCloud">/);
  assert.match(row, /data-act="retryU" data-key="15">Retry/);
  // Now playing: the uploader stays in the artist line once, and the logo stays non-clickable.
  const npTop = np.slice(0, np.indexOf('class="uplist"'));
  assert.equal(npTop.split('>Uploader A<').length - 1, 1, 'Uploader A appears once in artist line');
  assert.ok(!np.includes('From SoundCloud, uploaded by'));
  assert.ok(!np.includes('Open on SoundCloud'));
  assert.ok(np.includes('class="npwarn"'));
  // The bar: uploader beside the reason, logo non-clickable.
  const bar = nowHtml(song(S.cur.song));
  assert.match(bar, /<div class="ar ellipsis"><span data-artist-name="Uploader A" data-artist-source="soundcloud">Uploader A<\/span> · <span class="warn">/);
  assert.ok(bar.includes(reason));
  assert.deepEqual(hrefs(bar), []);
  assert.match(bar, /data-act="retryU" data-key="14">Retry/);
});

test('a playlist link goes to the host once, and the answer says what was added and what was left out', () => {
  sc.resetLink(); env.take();
  assert.match(viewSearch(MIX + '?si=abc'), /data-act="scAdd">Add to queue</);
  addLink(MIX + '?si=abc');
  assert.deepEqual(env.take(), [['addSoundCloudLink', { permalink: MIX }]]);
  assert.ok(viewSearch(MIX).includes(M.addingPlaylist));
  // The songs reaching Up next do not end the wait: only the host's playlist answer does.
  snapshot(null, [entry(21, SONG)]);
  assert.equal(SC.state, 'adding');
  onBridge({ op: 'soundCloudPlaylist', payload: { queued: 3, total: 130, skipped: [{ position: 2, title: BAD, reason: 'preview' }, { position: 5, reason: 'credit' }], omitted: 1, capped: true } });
  assert.equal(SC.state, 'added');
  const html = viewSearch(MIX);
  assert.ok(html.includes('Added 3 songs to Up next. 3 songs were left out. The playlist has 130 songs, and only the first 6 were taken.'));
  assert.ok(html.includes('<li>Song 2, ' + ESCAPED + ': SoundCloud only plays a preview of it.</li>'));
  assert.ok(html.includes('<li>Song 5: its uploader could not be confirmed.</li>'));
  assert.ok(html.includes('<li>1 more song was left out for the same kinds of reasons.</li>'));
  assert.ok(!html.includes('<img src=x'), 'a skipped song title is escaped');
  assert.doesNotMatch(html, /scmsg warn/, 'songs added is not a warning');
  assert.ok(!viewSearch(SONG).includes('scskips'), 'the list belongs to that link only');
});

test('a playlist with no usable song says so, and an answer nobody waits for is ignored', () => {
  sc.resetLink(); env.take();
  addLink(MIX); env.take();
  onBridge({ op: 'soundCloudPlaylist', payload: { queued: 0, total: 2, skipped: [{ position: 1, title: 'A', reason: 'unavailable' }, { position: 2, reason: 'not-a-reason' }], omitted: 0, capped: false } });
  assert.equal(SC.state, 'failed');
  const html = viewSearch(MIX);
  assert.ok(html.includes(M.none));
  assert.ok(html.includes('<li>Song 1, A: private, removed, or not available here.</li>'));
  assert.ok(html.includes('<li>Song 2: private, removed, or not available here.</li>'), 'an unknown reason reads as the plain one');
  assert.match(html, /scmsg warn/);
  // Nothing waits: the answer changes nothing.
  sc.resetLink();
  onBridge({ op: 'soundCloudPlaylist', payload: { queued: 1, total: 1, skipped: [], omitted: 0, capped: false } });
  assert.equal(SC.state, 'idle');
  // A single track's lookup is not ended by a playlist answer.
  addLink(TRACK); env.take();
  onBridge({ op: 'soundCloudPlaylist', payload: { queued: 1, total: 1, skipped: [], omitted: 0, capped: false } });
  assert.equal(SC.state, 'adding');
  onBridge({ op: 'error', payload: { code: 'soundCloudLookupFailed' } });
  // Junk in the answer reads as zeros and plain text.
  addLink(MIX); env.take();
  onBridge({ op: 'soundCloudPlaylist', payload: { queued: 'x', total: -4, skipped: 'no', omitted: null, capped: 'yes' } });
  assert.equal(SC.state, 'failed');
  assert.deepEqual(SC.result, { queued: 0, total: 0, skipped: [], omitted: 0, capped: false, placement: 'next' });
});

test('a playlist is given longer than a track to answer', () => {
  const timers = [];
  const real = globalThis.setTimeout;
  globalThis.setTimeout = (f, ms) => { timers.push([f, ms]); return timers.length; };
  try {
    sc.resetLink();
    addLink(MIX);
    assert.ok(PLAYLIST_TIMEOUT_MS > LOOKUP_TIMEOUT_MS);
    const [f] = timers.find(([, ms]) => ms === PLAYLIST_TIMEOUT_MS);
    assert.ok(!timers.some(([, ms]) => ms === LOOKUP_TIMEOUT_MS), 'not the track window');
    f();
    assert.equal(SC.state, 'failed');
    assert.ok(viewSearch(MIX).includes(M.timeout));
  } finally { globalThis.setTimeout = real; env.take(); }
});

test('remote artwork and malformed links from a snapshot never reach markup', () => {
  snapshot(entry(8, TRACK, {}, { thumbnailUrl: 'https://i1.sndcdn.com/artworks-x.jpg', soundUrl: 'javascript:alert(1)' }));
  renderNP();
  const np = env.el('#np').innerHTML;
  assert.ok(!np.includes('sndcdn'), 'the page only loads same-origin artwork');
  assert.ok(!np.includes('javascript:'));
  assert.deepEqual([...new Set(hrefs(np))], []);
  snapshot(entry(9, 'https://evil.test/a/b'));
  assert.notEqual(S.cur.song, 'sc.9', 'a malformed identity is not treated as SoundCloud');
  assert.equal(song(S.cur.song).sc, undefined);
});

test('SoundCloud items cannot be sent back to the host by id or counted as plays', () => {
  snapshot(entry(10, TRACK));
  assert.equal(metaOf('sc.10'), null, 'no playNow or playNext can carry a SoundCloud identity');
  // Recently played (on since 0.2.0) lists it for Jump back in; it is still not counted as a play.
  assert.equal(store.recent.includes('sc.10'), RECENT_SONGS.on);
  assert.equal(store.songPlays['sc.10'], undefined);
  assert.ok([...Lib.songs.values()].filter(s => s.sc).every(s => s.transient), 'search does not list them');
});

test('Add to queue sends one canonical link, holds a busy state and reports each host answer', () => {
  setRoute({ name: 'search', q: TRACK });
  env.take();
  assert.match(viewSearch(TRACK + '?si=1'), /data-act="scAdd">Add to queue</);
  addLink('https://www.soundcloud.com/artist/track/?si=1');
  assert.deepEqual(env.take(), [['addSoundCloudLink', { permalink: TRACK }]]);
  const busy = viewSearch(TRACK);
  assert.match(busy, /data-act="scAdd" disabled aria-busy="true">Adding</);
  assert.ok(busy.includes(M.adding));
  addLink(TRACK);
  assert.deepEqual(env.take(), [], 'one request at a time');
  // The host's own error is shown in place, not as the generic toast.
  env.el('#toast').hidden = true;
  onBridge({ op: 'error', payload: { code: 'soundCloudLookupFailed' } });
  assert.equal(env.el('#toast').hidden, true);
  assert.ok(viewSearch(TRACK).includes(M.lookup));
  addLink(TRACK); env.take();
  onBridge({ op: 'error', payload: { code: 'soundCloudLookupBusy' } });
  assert.ok(viewSearch(TRACK).includes(M.busy));
  addLink(TRACK); env.take();
  snapshot(null, [entry(11, TRACK)]);
  assert.equal(SC.state, 'added');
  assert.ok(viewSearch(TRACK).includes(M.added));
});

test('a link SoundCloud never answers fails after the lookup window', () => {
  const timers = [];
  const real = globalThis.setTimeout;
  globalThis.setTimeout = (f, ms) => { timers.push([f, ms]); return timers.length; };
  try {
    sc.resetLink();
    addLink(SONG);
    const [f, ms] = timers.find(([, ms]) => ms === LOOKUP_TIMEOUT_MS);
    assert.equal(ms, LOOKUP_TIMEOUT_MS);
    f();
    assert.equal(SC.state, 'failed');
    assert.ok(viewSearch(SONG).includes(M.timeout));
  } finally { globalThis.setTimeout = real; env.take(); }
});

test('problem links say what is wrong and never reach the host', () => {
  sc.resetLink(); env.take();
  for (const [text, key] of [['https://on.soundcloud.com/x', 'short'], ['https://soundcloud.com/a/b/s-x1', 'private'], ['https://soundcloud.com/artist', 'notTrack']]) {
    const html = viewSearch(text);
    assert.ok(html.includes(M[key]), text);
    assert.match(html, /data-act="scAdd" disabled>/, text);
    addLink(text);
    assert.deepEqual(env.take(), [], text);
  }
  assert.ok(!viewSearch('https://on.soundcloud.com/' + BAD).includes('<img src=x'), 'the pasted text is escaped');
});

test('a SoundCloud Up next row shows the small cloud, linked, and Skip and Retry are not hidden by the mini player rule', async () => {
  const { readFileSync } = await import('node:fs');
  const css = f => readFileSync(new URL('../../ui/styles/' + f, import.meta.url), 'utf8');
  // The row link keeps its address and its label but carries the cloud, not the wordmark images.
  const mark = sc.scLogo(SONG, 'Open Song by Curator on SoundCloud', 'sclogo-row', true);
  assert.match(mark, /^<a class="sclogo sclogo-row" href="https:\/\/soundcloud\.com\/curator\/song" target="_blank" rel="noopener noreferrer" aria-label="Open Song by Curator on SoundCloud"><svg class="scmark"[^>]*aria-hidden="true">/);
  assert.doesNotMatch(mark, /<img/);
  assert.match(sc.scLogo(SONG, 'x', ''), /<img class="logo-dark"/, 'Now playing keeps the wordmark');
  // The mini player's root rule reaches only that section. The class mini is also on the Skip and Retry buttons.
  const views = css('nowplaying-views.css');
  assert.match(views, /(^|\n)section\.mini\{position:fixed;inset:0;[^}]*display:none/);
  assert.doesNotMatch(views, /(^|\n)\.mini\{position:fixed/);
  assert.match(views, /html\.mini-mode section\.mini:not\(\[hidden\]\)\{display:flex\}/);
});

test('SoundCloud songs that left the queue leave the page song list, except the last ones', async () => {
  const { SC_KEPT } = await import('../../ui/js/scQueueSongs.js');
  const link = n => 'https://soundcloud.com/artist/long-' + n;
  const held = () => [...Lib.songs.keys()].filter(id => /^sc\.\d+$/.test(id));
  const all = Array.from({ length: 400 }, (_, i) => entry(1000 + i, link(i)));
  for (let i = 0; i < 400; i++) snapshot(all[i], all.slice(i + 1, i + 31));
  assert.ok(held().length <= SC_KEPT + 1, String(held().length));
  assert.equal(song(S.cur.song).title, 'Title', 'the queue is never touched');
  assert.ok(song('sc.1398'), 'the one before it is still there');
  assert.equal(song('sc.1000'), undefined);
  // Previous far back: the entry brings its song again.
  snapshot(all[0], all.slice(1, 31));
  assert.equal(song('sc.1000').title, 'Title');
  assert.ok(S.up.every(e => song(e.song)));
});
