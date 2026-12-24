import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  env, browseAct, router, setRoute, renderView, view, sentLog, browses, lastId, ALL, GEN,
  advanceGeneration, status, bstate, ref, row, genreCard, page, failed, h3s
} from './fixture.mjs';

const DISCOVERY = { ...ALL, charts: true, genres: true, libraryPlaylists: false };
function connectDiscovery() {
 setRoute({ name: 'home' });
 status('unavailable');
 status('connected');
 advanceGeneration();
 env.take(); sentLog.length = 0;
 bstate(GEN, DISCOVERY);
 renderView({ keepFocus: true });
 return { rec: lastId('recommendations'), recent: lastId('recent'), charts: lastId('charts'), genres: lastId('genres') };
}

/* The id of the chart read for one genre: the tiles read two genres at once, so the last chart read is not always the one asked. */
function chartIdOf(genre) {
 for (let i = sentLog.length - 1; i >= 0; i--) {
  const [id, payload] = sentLog[i];
  if (payload.view === 'charts' && payload.detail && payload.detail.id === genre) return id;
 }
 return undefined;
}

test('Home shows the most-played chart shelf with See all and real genre tiles that open a genre chart', () => {
 const { rec, recent, charts, genres } = connectDiscovery();
 assert.ok(charts && genres, 'the chart and genre reads are asked once');
 assert.deepEqual(browses(), [{ view: 'recommendations', refresh: false }, { view: 'recent', refresh: false }, { view: 'charts', refresh: false }, { view: 'genres', refresh: false }]);
 let html = view();
 assert.match(html, /<h3 id="ashkcharts">Most played<\/h3>/, 'the chart shelf keeps its footprint while loading');
 assert.match(html, /aria-labelledby="appleGenreHeading" aria-busy="true"/);
 assert.equal((html.match(/class="gtile skel"/g) || []).length, 5, 'genre tiles have static loading placeholders');
 page(rec, 'recommendations', []);
 page(recent, 'recent', []);
 page(charts, 'charts', [row(1), row(2)], { next_cursor: 'k9' });
 html = view();
 assert.deepEqual(h3s(html), ['Most played']);
 assert.match(html, /aria-label="Play Song 1"/);
 assert.match(html, /data-act="appleSeeAll"[^>]*data-fk="see:charts"[^>]*aria-label="See all most played"/);
 page(genres, 'genres', [genreCard('g1', 'Pop'), genreCard('g2', 'Rock')]);
 html = view();
 assert.match(html, /data-act="appleGenreOpen" data-ai="a\d+" data-fk="genre:g1" aria-label="Pop"/);
 assert.match(html, /data-act="appleGenreOpen"[^>]*data-fk="genre:g2"[^>]*aria-label="Rock"/);
 // Choosing Pop opens an Apple music chart page for that genre reference and reads the genre chart.
 const ai = /data-act="appleGenreOpen" data-ai="(a\d+)" data-fk="genre:g1"/.exec(html)[1];
 browseAct('appleGenreOpen', { dataset: { ai } });
 assert.equal(router.route.name, 'appleList');
 assert.equal(router.route.view, 'charts');
 assert.equal(router.route.title, 'Pop');
 const chartId = chartIdOf('g1');
 assert.notEqual(chartId, charts);
 assert.deepEqual(sentLog.find(([id]) => id === chartId)[1], { view: 'charts', detail: ref('genre', 'g1'), refresh: false });
 renderView({ keepFocus: true });
 page(chartId, 'charts', [row(7)], { detail: ref('genre', 'g1') });
 html = view();
 assert.match(html, /class="eyebrow">Apple Music chart<\/div><h1>Pop<\/h1>/);
 assert.match(html, /Most played/);
 assert.match(html, /aria-label="Play Song 7"/);
});

function openPopGenre() {
 const { rec, recent, charts, genres } = connectDiscovery();
 page(rec, 'recommendations', []);
 page(recent, 'recent', []);
 page(charts, 'charts', [row(1)]);
 page(genres, 'genres', [genreCard('g1', 'Pop'), genreCard('g2', 'Rock')]);
 const html = view();
 const ai = /data-act="appleGenreOpen" data-ai="(a\d+)" data-fk="genre:g1"/.exec(html)[1];
 browseAct('appleGenreOpen', { dataset: { ai } });
 return chartIdOf('g1');
}

test('an expired genre handle refreshes the genre feed once and reopens the same named genre with its new handle', () => {
 const chartId = openPopGenre();
 env.take(); sentLog.length = 0;
 failed(chartId, 'charts', 'stale', { detail: ref('genre', 'g1') });
 assert.deepEqual(browses(), [{ view: 'genres', refresh: true }], 'the owning genre feed is refreshed before the retry');
 const refresh = lastId('genres');
 env.take(); sentLog.length = 0;
 page(refresh, 'genres', [genreCard('n7', 'Rock'), genreCard('n8', 'Pop')]);
 assert.deepEqual(browses(), [{ view: 'charts', detail: ref('genre', 'n8'), refresh: false }], 'the chart is read once with the fresh handle');
 assert.equal(router.route.name, 'appleList');
 assert.equal(router.route.ref.id, 'n8');
 assert.equal(router.route.title, 'Pop');
 assert.match(String(router.route.sub), /Most played/, 'the page keeps its subtitle');
 page(lastId('charts'), 'charts', [row(9)], { detail: ref('genre', 'n8') });
 assert.match(view(), /aria-label="Play Song 9"/);
});

test('an expired genre that the refreshed feed no longer lists ends on the honest line and never loops', () => {
 const chartId = openPopGenre();
 env.take(); sentLog.length = 0;
 failed(chartId, 'charts', 'notFound', { detail: ref('genre', 'g1') });
 const refresh = lastId('genres');
 env.take(); sentLog.length = 0;
 page(refresh, 'genres', [genreCard('n7', 'Rock')]);
 assert.deepEqual(browses().filter(b => b.detail && b.detail.id === 'g1'), [], 'no chart read is sent for a genre that is gone');
 assert.match(view(), /This Apple Music item is no longer available\./);
 assert.match(view(), /data-act="browseRetry"[^>]*>Try again</);
});

test('empty genre or chart lists are omitted instead of inventing shelves, and a genre failure stays scoped', () => {
 let { rec, recent, charts, genres } = connectDiscovery();
 page(rec, 'recommendations', []);
 page(recent, 'recent', []);
 page(charts, 'charts', []);
 page(genres, 'genres', []);
 let html = view();
 assert.doesNotMatch(html, /Most played|appleGenreOpen|appleGenreHeading/);
 assert.match(html, /No Apple Music recommendations yet\./);
 // A failed genre read keeps Retry in the genre section and does not blank the rest of Home.
 ({ rec, recent, charts, genres } = connectDiscovery());
 page(rec, 'recommendations', []);
 page(recent, 'recent', []);
 page(charts, 'charts', [row(3)]);
 failed(genres, 'genres', 'busy');
 html = view();
 assert.match(html, /aria-labelledby="appleGenreHeading"/);
 assert.match(html, /Couldn&#39;t load genres\./);
 assert.match(html, /data-act="browseRetry"/);
 assert.match(html, /aria-label="Play Song 3"/);
});
