import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  wire, libLogic, browse, ALL, ref, card
} from './fixture.mjs';

// ---------- pure rules and the page wire ----------

test('library views, sections and references are cleaned and gated; Favorites states are explicit', () => {
 assert.deepEqual(wire.BROWSE_VIEWS, ['recommendations', 'recent', 'librarySongs', 'libraryAlbums', 'libraryArtists', 'favorites', 'libraryPlaylists', 'playlistTracks', 'albumTracks', 'artistAlbums', 'artistSingles', 'artistAppearsOn', 'search', 'genres', 'charts']);
 assert.ok(wire.REF_KINDS.includes('artist'), 'artist cards can carry a typed reference');
 assert.deepEqual(wire.browsePayload('librarySongs'), { view: 'librarySongs', refresh: false });
 assert.deepEqual(wire.browsePayload('libraryPlaylists', null, 'k2'), { view: 'libraryPlaylists', cursor: 'k2', refresh: false });
 assert.equal(wire.browsePayload('libraryAlbums', ref('album', 'a1')), null, 'album/artist lists are plain pages, never named details');
 assert.deepEqual(wire.browsePayload('artistAlbums', ref('artist', 'lib1', 'library'), null, true), { view: 'artistAlbums', detail: ref('artist', 'lib1', 'library'), refresh: true });
 assert.equal(wire.browsePayload('artistAlbums'), null, 'artist albums requires the library artist reference');
 assert.deepEqual(Object.keys(wire.cleanBrowseState({ provider: 'appleMusic', generation: 1, enabled: ALL }).enabled).sort(), Object.keys(ALL).sort());
 // Meta pages may carry Apple's own total; metadata events carry one real playlist count.
 const pageBase = { id: 5, provider: 'appleMusic', generation: 1, view: 'librarySongs', collection: { provider: 'appleMusic', key: 'c1', revision: 2 }, items: [] };
 assert.equal(wire.cleanBrowsePage({ ...pageBase, total: 1245 }).total, 1245);
 assert.equal(wire.cleanBrowsePage({ ...pageBase, total: 'many' }).total, undefined);
 const metaBase = { provider: 'appleMusic', generation: 1, collection: { provider: 'appleMusic', key: 'c1', revision: 2 }, resource_id: 'r1', track_count: 12 };
 assert.deepEqual(wire.cleanBrowseMeta(metaBase), { generation: 1, collection: { key: 'c1', revision: 2 }, resourceId: 'r1', trackCount: 12 });
 assert.equal(wire.cleanBrowseMeta({ ...metaBase, provider: 'fixture' }), null);
 assert.equal(wire.cleanBrowseMeta({ ...metaBase, extra: 1 }), null);
 assert.equal(wire.cleanBrowseMeta({ ...metaBase, track_count: -1 }), null);
 assert.equal(libLogic.cleanLibSource('nope'), 'pc');
 assert.equal(libLogic.cleanLibSection('nope'), 'songs');
 assert.equal(libLogic.cleanLikedFilter('nope'), 'all');
 assert.deepEqual(libLogic.libRoute('pc', 'playlists'), { name: 'library', source: 'pc' });
 assert.deepEqual(libLogic.libRoute('apple', 'playlists'), { name: 'library', source: 'apple', section: 'playlists' });
 assert.deepEqual(libLogic.libState({ name: 'library' }), { source: 'pc', section: null });
 assert.deepEqual(libLogic.libState({ name: 'library', source: 'apple', section: 'playlists' }), { source: 'apple', section: 'playlists' });
 assert.deepEqual(libLogic.likedState({ name: 'liked' }), { filter: 'all' });
 assert.deepEqual(libLogic.likedState({ name: 'liked', filter: 'apple' }), { filter: 'apple' });
 // Songs and Playlists are the confirmed reads; Albums and Artists appear only when flagged on.
 assert.deepEqual(libLogic.sectionsFor(null), []);
 assert.deepEqual(libLogic.sectionsFor({ ...ALL, favorites: true }), ['songs', 'playlists']);
 assert.deepEqual(libLogic.sectionsFor({ ...ALL, libraryAlbums: true, libraryArtists: true }), ['songs', 'albums', 'artists', 'playlists']);
 assert.equal(libLogic.activeSection('artists', ['songs', 'playlists']), 'songs');
 assert.equal(libLogic.activeSection('playlists', ['songs', 'playlists']), 'playlists');
 // Favorites states: off, signed out, waiting, withheld, loading, failed, empty, done.
 assert.equal(libLogic.favoritesState({ appleOn: false }), 'off');
 assert.equal(libLogic.favoritesState({ appleOn: true, connected: false }), 'signedOut');
 assert.equal(libLogic.favoritesState({ appleOn: true, connected: true, enabled: null, entry: null }), 'loading');
 assert.equal(libLogic.favoritesState({ appleOn: true, connected: true, enabled: null, entry: null, supported: false }), 'unavailable');
 assert.equal(libLogic.favoritesState({ appleOn: true, connected: true, enabled: { ...ALL, favorites: false }, entry: null }), 'unavailable');
 assert.equal(libLogic.favoritesState({ appleOn: true, connected: true, enabled: { ...ALL, favorites: true }, entry: null }), 'loading');
 assert.equal(libLogic.favoritesState({ appleOn: true, connected: true, enabled: { ...ALL, favorites: true }, entry: { state: 'failed', error: 'favoritesUnavailable' } }), 'unavailable');
 assert.equal(libLogic.favoritesState({ appleOn: true, connected: true, enabled: { ...ALL, favorites: true }, entry: { state: 'failed', error: 'offline' } }), 'failed');
 assert.equal(libLogic.favoritesState({ appleOn: true, connected: true, enabled: { ...ALL, favorites: true }, entry: { state: 'done', items: [] } }), 'empty');
 assert.equal(libLogic.favoritesState({ appleOn: true, connected: true, enabled: { ...ALL, favorites: true }, entry: { state: 'done', items: [{}] } }), 'done');
 // Detail header and section counts stay bounded on every page: the wire cannot distinguish exhaustion from trimming.
 const r = { ref: ref('playlist', 'p1', 'library'), title: 'Mix', sub: 'Curator' };
 let m = libLogic.detailMeta(r, { state: 'done', cursor: 'k2', items: [{ kind: 'song', track: { durationMs: 200000 } }, { kind: 'song', track: { durationMs: 240000 } }] });
 assert.deepEqual(m.chips, ['2 songs shown']);
 assert.equal(m.footer, '');
 assert.equal(m.kind, 'Playlist');
 m = libLogic.detailMeta(r, { state: 'done', cursor: null, items: [{ kind: 'song', track: { durationMs: 200000 } }, { kind: 'song', track: { durationMs: 240000 } }] });
 assert.deepEqual(m.chips, ['2 songs shown'], 'a null cursor never proves completeness');
 assert.equal(m.footer, '', 'and never gives a total');
 const pair = {state: 'done', cursor: null, total: 2, items: [{kind: 'song', track: {}}, {kind: 'song', track: {}}]};
 assert.deepEqual(libLogic.detailMeta(r, pair).chips, ['2 songs']);
 assert.deepEqual(libLogic.detailMeta(r, {...pair, total: 3}).chips, ['2 songs shown']);
 m = libLogic.detailMeta(r, { state: 'done', cursor: null, items: [{ kind: 'song', track: { durationMs: 200000 } }, { kind: 'song', track: { durationMs: 0 } }] });
 assert.deepEqual(m.chips, ['2 songs shown'], 'loaded counts stay neutral with unknown durations too');
 assert.equal(m.footer, '');

 assert.equal(libLogic.detailMeta(r, { state: 'done', cursor: null, items: [{ kind: 'song', track: { durationMs: 200000 } }, { kind: 'song', track: { durationMs: 0 } }] }).chips.join(), '2 songs shown');
 // A supplied `Apple Music: rock` curator line becomes a title-cased genre chip, never a raw byline; real bylines stay.
 const doneSongs = { state: 'done', items: [{ kind: 'song', track: { durationMs: 200000 } }, { kind: 'song', track: { durationMs: 240000 } }] };
 const rockMeta = libLogic.detailMeta({ ...r, sub: 'Apple Music: rock' }, doneSongs);
 assert.deepEqual(rockMeta.chips, ['2 songs shown', 'Rock']);
 assert.equal(rockMeta.byline, '');
 assert.equal(rockMeta.genre, 'Rock');
 assert.equal(wire.genreFromSubtitle('Apple Music: rock'), 'Rock');
 assert.equal(wire.genreFromSubtitle('  apple music :  hip-hop  '), 'Hip-Hop');
 assert.equal(wire.genreFromSubtitle('Curated by Sam'), undefined);
 assert.equal(wire.genreFromSubtitle('Apple Music:'), undefined);
 let bylineMeta = libLogic.detailMeta({ ...r, sub: 'Curated by Sam' }, doneSongs);
 assert.equal(bylineMeta.byline, 'Curated by Sam');
 assert.equal(bylineMeta.genre, '');
 assert.deepEqual(bylineMeta.chips, ['2 songs shown']);
 bylineMeta = libLogic.detailMeta({ ...r, sub: 'Curated by Sam', genre: 'Rock' }, doneSongs);
 assert.equal(bylineMeta.byline, 'Curated by Sam');
 assert.equal(bylineMeta.genre, 'Rock');
 assert.deepEqual(bylineMeta.chips, ['2 songs shown', 'Rock']);
 const noMeta = libLogic.detailMeta({ ...r, sub: null }, doneSongs);
 assert.equal(noMeta.byline, '');
 assert.equal(noMeta.genre, '');
 assert.deepEqual(noMeta.chips, ['2 songs shown']);
 const [rockCard] = wire.cleanBrowseItems([card('playlist', 'g1', 'Rock: hits de 2025', 'Apple Music: rock', { ns: 'catalog' })]);
 assert.equal(rockCard.subtitle, 'Apple Music: rock', 'the supplied subtitle stays for relinking');
 assert.equal(rockCard.genre, 'Rock');
 assert.equal(wire.cleanBrowseItems([card('playlist', 'g2', 'Road Trip', 'Curated by Sam')])[0].genre, undefined);
 const [catalogCard] = wire.cleanBrowseItems([card('playlist', 'c9', 'Mix', null, { catalogId: 'pl.9' })]);
 assert.equal(catalogCard.catalogId, 'pl.9', 'a catalog playlist card keeps its stable catalog id as metadata');
 assert.equal(wire.cleanBrowseItems([card('playlist', 'c10', 'Mix', null, { catalogId: 'bad/../id' })])[0].catalogId, undefined, 'an unsafe catalog id is dropped');
 assert.equal(wire.cleanBrowseItems([card('playlist', 'l9', 'My list', null, { ns: 'library', catalogId: 'pl.9' })])[0].catalogId, undefined, 'library playlists never carry a catalog id');
 // Saved catalog playlists keep metadata only, never host references; library playlists and old library refs are refused.
 const legacy = { id: 'appleSaved:1', ref: ref('playlist', 'old', 'catalog'), title: 'Rock: hits de 2025', subtitle: 'Apple Music: rock', trackCount: 25, savedAt: 10 };
 const saved = libLogic.cleanSavedApplePlaylists([
  legacy,
  { id: 'bad', ref: ref('playlist', 'x'), title: 'Bad id' },
  { id: 'appleSaved:2', ref: ref('playlist', 'lib', 'library'), title: 'Library list' },
  { id: 'appleSaved:3', ref: ref('album', 'x', 'catalog'), title: 'Not a playlist' },
  { id: 'appleSaved:4', ref: ref('playlist', 'x', 'catalog'), title: '' },
  { id: 'appleSaved:1', catalog: true, title: 'Duplicate id' },
  { id: 'appleSaved:5', title: 'No catalog marker' },
  { id: 'appleSaved:6', catalog: true, title: 'Plain metadata', subtitle: null, savedAt: 2 },
  null
 ]);
 assert.equal(saved.length, 2);
 assert.deepEqual(saved[0], { id: 'appleSaved:1', title: 'Rock: hits de 2025', subtitle: 'Apple Music: rock', trackCount: 25, savedAt: 10, catalog: true, genre: 'Rock' });
 assert.equal('ref' in saved[0], false, 'the legacy host reference is dropped, never stored');
 assert.equal('ref' in saved[1], false);
 // Matching: an exact reference issued in this run wins only with matching title/subtitle; metadata needs one live card.
 const exactRef = ref('playlist', 'exact', 'catalog');
 const exactCard = { kind: 'card', ref: exactRef, title: 'Rock: hits de 2025', subtitle: 'Apple Music: rock', trackCount: 31, genre: 'Rock', art: '/art/' + 'b'.repeat(32) + '.jpg' };
 const sameMetaOther = { kind: 'card', ref: ref('playlist', 'other', 'catalog'), title: 'Rock: hits de 2025', subtitle: 'Apple Music: rock', trackCount: 26 };
 assert.deepEqual(libLogic.resolveSavedCard(saved[0], exactRef, [sameMetaOther, exactCard]).card.ref, exactRef, 'exact match outranks an earlier card with identical metadata');
 assert.equal(libLogic.resolveSavedCard(saved[0], exactRef, [sameMetaOther, exactCard]).exact, true);
 const wrongRef = ref('playlist', 'wrong-match', 'catalog');
 assert.equal(libLogic.resolveSavedCard(saved[0], wrongRef, [{ kind: 'card', ref: wrongRef, title: 'Different playlist', subtitle: 'Someone' }]), null, 'a reference whose title differs matches nothing');
 assert.equal(libLogic.resolveSavedCard(saved[0], null, [sameMetaOther, exactCard]), null, 'two cards with the same metadata are ambiguous');
 assert.equal(libLogic.resolveSavedCard(saved[0], null, [exactCard]), null, 'a record without a stable id never binds by metadata alone');
 // A stable catalog playlist id is kept as metadata, binds across a refresh and keeps same-named playlists apart.
 const stable = libLogic.cleanSavedApplePlaylists([{ id: 'appleSaved:7', catalog: true, catalogId: 'pl.rock', title: 'Rock: hits de 2025', subtitle: 'Apple Music: rock', trackCount: 25, savedAt: 12 }])[0];
 assert.equal(stable.catalogId, 'pl.rock');
 assert.equal('ref' in stable, false, 'the catalog id is metadata, not a host reference');
 assert.equal(libLogic.cleanSavedApplePlaylists([{ id: 'appleSaved:8', catalog: true, catalogId: '../bad', title: 'Bad id' }])[0].catalogId, undefined, 'an unsafe catalog id is dropped');
 const stableOther = { ...sameMetaOther, catalogId: 'pl.other' };
 const stableExact = { ...exactCard, catalogId: 'pl.rock' };
 assert.deepEqual(libLogic.resolveSavedCard(stable, null, [stableOther, stableExact]).card.ref, exactRef, 'stable catalog id binds the matching live card');
 assert.equal(libLogic.resolveSavedCard(stable, null, [stableOther]), null, 'a different catalog id with identical metadata never binds');
 assert.equal(libLogic.resolveSavedCard(stable, null, [{ ...stableExact, title: 'Changed title' }]), null, 'stable id and metadata must both match');
 const runRefs = new Map([['appleSaved:1', exactRef]]);
 const savedRow = libLogic.savedAppleRows(saved, runRefs, [sameMetaOther, exactCard], null)[0];
 assert.deepEqual([savedRow.id, savedRow.title, savedRow.source, savedRow.ref.id, savedRow.trackCount, savedRow.genre, savedRow.art], ['appleSaved:1', 'Rock: hits de 2025', 'apple', 'exact', 31, 'Rock', exactCard.art]);
 const ambiguousRow = libLogic.savedAppleRows(saved, new Map(), [sameMetaOther, exactCard], null)[0];
 assert.equal('ref' in ambiguousRow, false, 'ambiguous metadata leaves the saved row without a reference until one card is clear');
 const itemInfo = { ref: sameMetaOther.ref, title: sameMetaOther.title, subtitle: sameMetaOther.subtitle };
 assert.equal(libLogic.savedPlaylistFor(saved, itemInfo, runRefs, [sameMetaOther, exactCard]), null, 'a same-named different card is not conflated with the exact saved card');
 assert.equal(libLogic.savedPlaylistFor(saved, { ...itemInfo, ref: exactRef }, runRefs, [sameMetaOther, exactCard]), saved[0]);
 assert.equal(libLogic.savedPlaylistFor(saved, itemInfo, new Map(), [sameMetaOther]), null, 'an unbound metadata-only record is not guessed from its name');
 assert.equal(libLogic.savedPlaylistFor([stable], { ref: stableExact.ref, title: stable.title, subtitle: stable.subtitle, catalogId: 'pl.rock' }, new Map(), [stableOther, stableExact]), stable, 'a stable catalog id names the saved record');
 assert.equal(libLogic.savedPlaylistFor([stable], { ref: stableOther.ref, title: stable.title, subtitle: stable.subtitle, catalogId: 'pl.other' }, new Map(), [stableOther, stableExact]), null, 'another catalog id with the same name is not the saved record');
 assert.equal(libLogic.savedPlaylistFor(saved, { ...itemInfo, ref: ref('playlist', 'lib', 'library') }, runRefs, [sameMetaOther, exactCard]), null, 'library playlists are never save/remove targets');
 assert.equal(saved[0].ref, undefined, 'rows carry the live reference without mutating the record');

 assert.equal(libLogic.sectionMeta('songs', { state: 'done', cursor: null, items: [{ kind: 'song' }] }), '1 song loaded');
 assert.equal(libLogic.sectionMeta('songs', { state: 'done', cursor: 'n2', total: 1245, items: [{ kind: 'song' }] }), '1,245 songs', 'Apple total wins when the host received one');
 assert.equal(libLogic.sectionMeta('songs', { state: 'done', cursor: null, total: 1245, items: Array.from({ length: 10 }, () => ({ kind: 'song' })) }), '10 of 1,245 songs loaded', 'a list stopped before Apple\'s total says how many are loaded');
 assert.equal(libLogic.sectionMeta('songs', { state: 'done', cursor: null, total: 10, items: Array.from({ length: 10 }, () => ({ kind: 'song' })) }), '10 songs', 'the full total is not capped wording');
 assert.equal(libLogic.sectionMeta('songs', { state: 'done', cursor: null, total: 6200, items: Array.from({ length: browse.MAX_LIST_ITEMS }, () => ({ kind: 'song' })) }), '200 of 6,200 songs loaded', 'a capped list says how many of the real total are loaded');
 assert.equal(libLogic.sectionMeta('songs', { state: 'done', cursor: 'n2', items: Array.from({ length: 100 }, () => ({ kind: 'song' })) }), '100+ songs', 'a verified cursor is a lower bound without a total');
 assert.equal(libLogic.sectionMeta('albums', { state: 'done', cursor: null, total: 25, items: [] }), '', 'no loaded rows draws no meta');
 // Sidebar rows: one per library playlist card, in Apple's order, never a shortcut; only Apple's own count is kept.
 assert.equal('sidebarAppleRow' in libLogic, false, 'the single shortcut row is gone');
 assert.equal('APPLE_PLAYLISTS_ROW' in libLogic, false);
 const cards = wire.cleanBrowseItems([
  card('playlist', 'r1', 'Road Trip', 'Curated by Sam', { ns: 'library', trackCount: 12 }),
  card('playlist', 'r2', 'Quiet Mix', null, { ns: 'library' }),
  card('album', 'a1', 'An Album', 'Artist', { ns: 'library' }),
  card('playlist', 'r1', 'Road Trip again', 'x', { ns: 'library' })
 ]);
 cards[1].art = '/art/' + 'a'.repeat(32) + '.jpg';
 const played = new Map([['library.playlist.r2', { at: 5, twin: 'Quiet Mix\u0000\u00001' }]]);
 const rows = libLogic.sidebarAppleRows(cards, played);
 assert.deepEqual(rows.map(r => [r.id, r.title, r.sub, r.source, r.trackCount, r.order, r.played]), [
  ['apple:library.playlist.r1', 'Road Trip', 'Curated by Sam', 'apple', 12, 0, 0],
  ['apple:library.playlist.r2', 'Quiet Mix', '', 'apple', null, 1, 5]
 ], 'albums and a repeated reference are left out; an unknown count stays unknown');
 assert.equal(rows[1].art, cards[1].art, 'a cover the host sent is drawn');
 assert.equal(rows[0].art, undefined);
 assert.deepEqual(rows[0].cover, libLogic.detailCover({ title: 'Road Trip', sub: 'Curated by Sam' }).cover, 'the placeholder matches the card and the detail header');
 assert.ok(rows.every(r => !('songIds' in r)), 'an Apple row is no library playlist');
 assert.deepEqual(libLogic.sidebarAppleRows(null), []);
 assert.equal(libLogic.appleRowOpen({ name: 'appleList', view: 'playlistTracks', ref: ref('playlist', 'r1', 'library') }, rows[0]), true);
 assert.equal(libLogic.appleRowOpen({ name: 'appleList', view: 'playlistTracks', ref: ref('playlist', 'r2', 'library') }, rows[0]), false);
 assert.equal(libLogic.appleRowOpen({ name: 'library', source: 'apple', section: 'playlists' }, rows[0]), false, 'Library is not the playlist page');
});
