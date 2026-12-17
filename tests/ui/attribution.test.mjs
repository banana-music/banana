// SoundCloud in the page: a pasted link becomes one host request, and every SoundCloud item shows
// its uploader, SoundCloud's logo linked to the work and a link to the original page before it plays.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv } from './env.mjs';

const env = installEnv();
const { onBridge } = await import('../../ui/js/host.js');
const { S, Lib, metaOf, song, store } = await import('../../ui/js/state.js');
const { renderNP } = await import('../../ui/js/player/nowplaying.js');
const { nowHtml } = await import('../../ui/js/player/bar.js');
const { setRoute } = await import('../../ui/js/router.js');
const { viewSearch } = await import('../../ui/js/views/search.js');
const sc = await import('../../ui/js/soundcloud.js');
const { SC, addLink, parseLink, looksLikeSoundCloud, MESSAGES, LOOKUP_TIMEOUT_MS } = sc;
const { esc } = await import('../../ui/js/ui/dom.js');
// Messages appear in markup, so apostrophes arrive escaped.
const M = Object.fromEntries(Object.entries(MESSAGES).map(([k, v]) => [k, esc(v)]));

const BAD = '"><img src=x onerror=alert(1)>';
const ESCAPED = '&quot;&gt;&lt;img src=x onerror=alert(1)&gt;';
const TRACK = 'https://soundcloud.com/artist/track';
const MIX = 'https://soundcloud.com/curator/sets/mix';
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
    ['https://m.soundcloud.com/curator/sets/mix', MIX],
    ['http://soundcloud.com/artist/track?in=curator/sets/mix', TRACK],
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
  snapshot(entry(5, TRACK, { title: BAD, artist: BAD, durationMs: 200000 }, { thumbnailUrl: ART }), [entry(6, MIX, { title: 'Mix', artist: 'Curator' })]);
  assert.equal(S.cur.song, 'sc.5');
  renderNP();
  const np = env.el('#np').innerHTML;
  assert.ok(np.includes('From SoundCloud, uploaded by ' + ESCAPED), 'uploader credit, escaped');
  assert.ok(!np.includes('<img src=x'), 'host text never becomes markup');
  assert.ok(np.includes('>Open on SoundCloud</a>'), 'a plain link to the original page');
  assert.ok(np.includes('src="' + ART + '"'), 'artwork comes from the local art route');
  assert.ok(!np.includes('data-act="like"'), 'no like for an item outside the library');
  for (const a of links(np)) {
    assert.match(a, / target="_blank" rel="noopener noreferrer"/, a);
    assert.match(a, /href="https:\/\/soundcloud\.com\/(?:artist\/track|curator\/sets\/mix)"/, a);
  }
  assert.deepEqual(hrefs(np), [TRACK, TRACK, MIX], 'Now playing: logo and text link; Up next: the row logo');
  assert.match(np, /class="sclogo row" href="https:\/\/soundcloud\.com\/curator\/sets\/mix"[^>]*aria-label="Open Mix by Curator on SoundCloud"/);
  assert.match(np, /<img class="logo-dark" alt="" src="\/img\/soundcloud-logo-white\.png"/);
  assert.match(np, /<img class="logo-light" alt="" src="\/img\/soundcloud-logo-black\.png"/);
  const bar = nowHtml(song(S.cur.song));
  assert.ok(bar.includes(ESCAPED), 'the bar keeps the uploader');
  assert.deepEqual(hrefs(bar), [TRACK], 'the bar links the logo to the work');
});

test('a playlist credits the sound playing now and keeps the playlist on the album line', () => {
  snapshot(entry(7, MIX, { title: 'First song', artist: 'Guest', album: 'Mix' }, { soundUrl: 'https://soundcloud.com/guest/first-song' }));
  renderNP();
  const np = env.el('#np').innerHTML;
  assert.ok(np.includes('Guest · Mix'));
  assert.ok(np.includes('uploaded by Guest'));
  assert.deepEqual(hrefs(np).slice(0, 2), ['https://soundcloud.com/guest/first-song', 'https://soundcloud.com/guest/first-song']);
  // The widget names the next sound: the same entry re-renders with the new credit.
  snapshot(entry(7, MIX, { title: 'Second song', artist: 'Other', album: 'Mix' }));
  const np2 = env.el('#np').innerHTML;
  assert.ok(np2.includes('uploaded by Other'));
  assert.deepEqual(hrefs(np2).slice(0, 2), [MIX, MIX], 'without a public page for the sound, the credit links the playlist');
});

test('remote artwork and malformed links from a snapshot never reach markup', () => {
  snapshot(entry(8, TRACK, {}, { thumbnailUrl: 'https://i1.sndcdn.com/artworks-x.jpg', soundUrl: 'javascript:alert(1)' }));
  renderNP();
  const np = env.el('#np').innerHTML;
  assert.ok(!np.includes('sndcdn'), 'the page only loads same-origin artwork');
  assert.ok(!np.includes('javascript:'));
  assert.deepEqual([...new Set(hrefs(np))], [TRACK]);
  snapshot(entry(9, 'https://evil.test/a/b'));
  assert.notEqual(S.cur.song, 'sc.9', 'a malformed identity is not treated as SoundCloud');
  assert.equal(song(S.cur.song).sc, undefined);
});

test('SoundCloud items cannot be sent back to the host by id or counted as plays', () => {
  snapshot(entry(10, TRACK));
  assert.equal(metaOf('sc.10'), null, 'no playNow or playNext can carry a SoundCloud identity');
  assert.ok(!store.recent.includes('sc.10'));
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
    addLink(MIX);
    const [f, ms] = timers.find(([, ms]) => ms === LOOKUP_TIMEOUT_MS);
    assert.equal(ms, LOOKUP_TIMEOUT_MS);
    f();
    assert.equal(SC.state, 'failed');
    assert.ok(viewSearch(MIX).includes(M.timeout));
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
