import { test } from 'node:test';
import assert from 'node:assert/strict';
import { eachSong } from '../env.mjs';
import {
  env, browseAct, browseRowPlay, router, back, esc, L, BAD, ESCAPED, view, browses, lastId, ALL, ref,
  songRow, card, page, tok, el, tableOf, titlesOf, connectApple, openLibrary
} from './fixture.mjs';

test('Library albums and artists stay hidden until flagged, then draw album cards, artist circles and library artist albums', () => {
 const on = { ...ALL, libraryAlbums: true, libraryArtists: true, artistAlbums: true };
 connectApple(on);
 openLibrary('albums', 'apple');
 assert.deepEqual(browses(), [{ view: 'libraryAlbums', refresh: false }]);
 let id = lastId('libraryAlbums');
 page(id, 'libraryAlbums', [card('album', 'a1', 'Blonde', 'Frank Ocean', { ns: 'library' }), card('album', 'a2', 'Quiet Album', null, { ns: 'library' })]);
 let html = view();
 assert.match(html, /data-section="songs"[^>]*>Songs<\/button><button class="pilltab" data-act="libSection" data-section="albums"[^>]*aria-pressed="true">Albums<\/button><button class="pilltab" data-act="libSection" data-section="artists"[^>]*>Artists<\/button><button class="pilltab" data-act="libSection" data-section="playlists"[^>]*>Playlists<\/button>/);
 assert.match(html, /<div class="shelf agrid" data-cols="6"><div class="card acard"><button class="open" data-act="appleOpen" data-ai="a\d+" data-fk="i0:o" aria-label="Open Blonde">/);
 assert.match(html, /aria-label="Play Blonde"/);
 assert.match(html, /<div class="meta">2 albums loaded<\/div>/);
 // Artists are circles with the placeholder avatar, never square cards: the library artist carries only its name.
 openLibrary('artists', 'apple');
 assert.deepEqual(browses().slice(-1), [{ view: 'libraryArtists', refresh: false }]);
 id = lastId('libraryArtists');
 page(id, 'libraryArtists', [
  { kind: 'card', reference: ref('artist', 'lib1', 'library'), title: 'Mitski', subtitle: null, trackCount: null },
  { kind: 'card', reference: ref('artist', 'lib2', 'library'), title: 'Bedroom Band', subtitle: null, trackCount: null }
 ]);
 html = view();
 assert.match(html, /<div class="shelf" data-cols="7"><div class="circ" data-fk="i0"><button class="open" data-act="appleOpen" data-ai="a\d+" data-fk="i0:o" aria-label="Open Mitski"><span class="art ">.*viewBox="0 0 100 100".*<\/svg><\/span><\/button><span class="t ellipsis">Mitski<\/span><button class="iconbtn cardmore" data-act="rowMore" aria-haspopup="menu" aria-expanded="false" aria-label="More options for Mitski">.*<\/svg><\/button><\/div>/, 'an apple artist circle that can open also gets its visible More button');
 assert.match(html, /<div class="circ" data-fk="i1"><button class="open" data-act="appleOpen" data-ai="a\d+" data-fk="i1:o" aria-label="Open Bedroom Band">.*Bedroom Band<\/span><button class="iconbtn cardmore" data-act="rowMore" aria-haspopup="menu" aria-expanded="false" aria-label="More options for Bedroom Band">.*<\/svg><\/button><\/div>/);
 assert.doesNotMatch(html, /<img|data-act="applePlay"[^>]*aria-label="Play Mitski"/, 'no fake artist art and artists are not playable cards');
 env.take();
 browseAct('appleOpen', el(/data-act="appleOpen" data-ai="(a\d+)"/.exec(html)[1]));
 assert.equal(router.route.name, 'appleList');
 assert.equal(router.route.view, 'artistAlbums');
 assert.deepEqual(router.route.ref, ref('artist', 'lib1', 'library'));
 assert.deepEqual(browses().slice(-1), [{ view: 'artistAlbums', detail: ref('artist', 'lib1', 'library'), refresh: false }]);
 const artistAlbumsId = lastId('artistAlbums');
 page(artistAlbumsId, 'artistAlbums', [card('album', 'a4', 'Puberty 2', 'Mitski', { ns: 'library' })], { detail: ref('artist', 'lib1', 'library') });
 html = view();
 assert.match(html, /<div class="eyebrow">Apple Music artist<\/div><h1>Mitski<\/h1><div class="meta">1 album shown<\/div>/);
 assert.match(html, /<div class="shelf agrid" data-cols="6"><div class="card acard"><button class="open" data-act="appleOpen" data-ai="a\d+" data-fk="i0:o" aria-label="Open Puberty 2">/);
 back();
 assert.deepEqual(router.route, { name: 'library', source: 'apple', section: 'artists' });
 // Empty sections use their own copy.
 openLibrary('playlists', 'apple');
 page(lastId('libraryPlaylists'), 'libraryPlaylists', []);
 assert.ok(view().includes('<div class="empty"><p>' + esc(L.emptyPlaylists) + '</p></div>'));
});

// ---------- Apple playlist and album detail ----------

test('an Apple playlist detail header shows only supplied values, labels partial collections honestly and queues through Apple', () => {
 connectApple();
 openLibrary('playlists', 'apple');
 page(lastId('libraryPlaylists'), 'libraryPlaylists', [card('playlist', 'p9', 'Late Night', 'Curated by Apple Music', { ns: 'library' })]);
 browseAct('appleOpen', el(tok('appleOpen', 'Open Late Night')));
 const first = lastId('playlistTracks');
 const pref = ref('playlist', 'p9', 'library');
 let html = view();
 assert.equal(router.route.name, 'appleList');
 assert.match(html, /^<div class="colhead"><span class="art cover">.*?<\/span><div class="info"><div class="kind">Playlist<\/div><h1>Late Night<\/h1><div class="madeby">Curated by Apple Music<\/div><div class="chips"><span class="chip">Apple Music<\/span><\/div>/, 'loading keeps the cover, kind, title, supplied byline and provider only');
 assert.doesNotMatch(html, /Made by you|contenteditable|data-act="libToggle"|data-act="more"/, 'no local ownership controls on an Apple collection');
 assert.match(html, /aria-busy="true"><div class="askrows"/);
 // First page: four occurrences with a repeat and an upload; one more page exists.
 page(first, 'playlistTracks', [
  songRow(11, { pos: 0, key: 'o0', ms: 200000 }), songRow(12, { pos: 1, key: 'o1', availability: 'uploadOnly', identity: { libraryUpload: 'i.12' } }),
  songRow(11, { pos: 2, key: 'o2', ms: 220000 }), songRow(13, { pos: 3, key: 'o3', ms: 180000 })
 ], { detail: pref, next_cursor: 'k2' });
 html = view();
 assert.match(html, /<div class="kind">Playlist<\/div><h1>Late Night<\/h1><div class="madeby">Curated by Apple Music<\/div><div class="chips"><span class="chip">4 songs shown<\/span><span class="chip">Apple Music<\/span><\/div><div class="colacts"><button class="btn primary" data-act="appleListPlay"[^>]*data-fk="lp">.*Play<\/button><button class="btn ghost" data-act="appleListShuffle"[^>]*data-fk="ls">.*Shuffle<\/button><span class="spacer"><\/span><button class="roundbtn" data-act="appleMore"[^>]*data-fk="cm" aria-haspopup="menu" aria-expanded="false" aria-label="More options for Late Night">/);
 assert.doesNotMatch(html, /data-act="libToggle"|data-act="more" data-kind="playlist"|contenteditable|Made by you/, 'no local edits, library add or rename controls');
 assert.doesNotMatch(html, /class="albfoot"/, 'no totals while a page is missing');
 assert.deepEqual(titlesOf(html), ['Song 11', 'Song 12', 'Song 11', 'Song 13'], 'order and the repeated occurrence stay');
 assert.equal((tableOf(html).match(/data-act="like"/g) || []).length, 3, 'the shared heart shows on catalog playlist rows, never the upload row');
 assert.match(tableOf(html), /data-like-key="apple:c11"/);
 assert.match(tableOf(html), /<div class="ar note" id="arn1">This song can&#39;t play in Banana\.<\/div>/, 'the upload row stays visible with the honest note');
 assert.match(tableOf(html), /data-fk="i1" class="off">.*aria-label="Play Song 12" disabled/, 'its Play control is disabled');
 // Tint and cover come from the deterministic palette, never a remote address.
 assert.match(env.el('#tint').style.background, /^radial-gradient\(/);
 assert.doesNotMatch(html, /<img|https?:\/\//);
 // Load more appends the second half; the wording stays bounded because a null cursor cannot prove completion.
 browseAct('appleLoadMore', el(/data-act="appleLoadMore" data-ai="(a\d+)"/.exec(html)[1]));
 const second = lastId('playlistTracks');
 assert.deepEqual(browses().slice(-1), [{ view: 'playlistTracks', detail: pref, cursor: 'k2', refresh: false }]);
 page(second, 'playlistTracks', [songRow(14, { pos: 4, key: 'o4', ms: 160000 })], { detail: pref, more: true });
 html = view();
 assert.match(html, /<div class="chips"><span class="chip">5 songs shown<\/span><span class="chip">Apple Music<\/span><\/div>/);
 assert.match(html, /data-act="appleListPlay"[^>]*data-fk="lp">.*Play<\/button><button class="btn ghost" data-act="appleListShuffle"[^>]*data-fk="ls">.*Shuffle<\/button>/, 'actions stay loaded-only');
 assert.doesNotMatch(html, /class="albfoot"/, 'no totals without a verified completion signal');
 assert.doesNotMatch(html, /appleLoadMore/);
 // Collection More -> Add to queue queues every playable loaded row, in order, with no new request.
 env.take();
 browseAct('appleMore', el(/data-act="appleMore" data-ai="(a\d+)"/.exec(html)[1]));
 env.el('#menu')._onPick('queue');
 let calls = env.take();
 assert.deepEqual(calls.filter(c => c[0] === 'appleBrowse'), [], 'the loaded list is reused');
 assert.deepEqual(calls.filter(c => c[0] === 'addToEnd').map(c => c[1].track.identity.catalog), ['c11', 'c11', 'c13', 'c14'], 'addToEnd is sent first to last; the upload is skipped and the repeat is kept');
 assert.deepEqual(calls.filter(c => c[0] === 'playNow' || c[0] === 'startList'), [], 'Add to queue never interrupts current playback');
 // Row Play on the repeated occurrence starts at that occurrence.
 env.take();
 const rowAi = /data-ai="(a\d+)" data-fk="i2"/.exec(tableOf(view()))[1];
 browseRowPlay({ dataset: { ai: rowAi } });
 calls = eachSong(env.take());
 assert.deepEqual(calls.map(c => [c[0], c[1].track.identity.catalog]), [['startList', 'c11'], ['startList', 'c13'], ['startList', 'c14']], 'the picked third row starts the queue, with only what follows');
});

test('an Apple album detail from the Albums grid omits an unknown duration and escapes hostile supplied text', () => {
 connectApple({ ...ALL, libraryAlbums: true });
 openLibrary('albums', 'apple');
 page(lastId('libraryAlbums'), 'libraryAlbums', [card('album', 'a7', BAD, BAD, { ns: 'library' })]);
 const html = view();
 assert.ok(html.includes(ESCAPED), 'the hostile title and byline are text');
 assert.doesNotMatch(html, /<img src=x/);
 assert.match(html, /<div class="shelf agrid" data-cols="6"><div class="card acard"><button class="open" data-act="appleOpen"/, 'the albums library draws square cards');
 browseAct('appleOpen', el(/data-act="appleOpen" data-ai="(a\d+)"/.exec(html)[1]));
 assert.equal(router.route.name, 'appleList');
 const id = lastId('albumTracks');
 assert.deepEqual(router.route.ref, ref('album', 'a7', 'library'));
 page(id, 'albumTracks', [songRow(21, { pos: 0, ms: 200000 }), songRow(22, { pos: 1, ms: 0 })], { detail: ref('album', 'a7', 'library') });
 const det = view();
 assert.match(det, /<div class="kind">Album<\/div><h1>/);
 assert.match(det, /<div class="chips"><span class="chip">2 songs shown<\/span><span class="chip">Apple Music<\/span><\/div>/, 'the loaded count stays neutral without duration or totals');
 assert.doesNotMatch(det, /class="albfoot"/);
 back();
 assert.equal(router.route.name, 'library');
 assert.equal(router.route.source, 'apple');
 assert.equal(router.route.section, 'albums');
});
