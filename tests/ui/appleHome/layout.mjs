import { componentStyles } from '../componentStyles.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  env, onBridge, Lib, song, browse, browseAct, homeShelves, back, renderView, shared, viewHome, BAD,
  ESCAPED, read, view, browses, lastId, ref, track, row, card, shelf, page, act, connect, REC
} from './fixture.mjs';

// ---------- escaping, artwork, motion, keyboard and layout ----------

test('hostile text is escaped everywhere and Apple artwork is always Banana\'s own cover', () => {
  const { rec, recent } = connect();
  page(recent, 'recent', [row(1, { track: track(1, { title: BAD, artist: BAD, album: BAD }) }), card('b1', BAD, { subtitle: BAD })]);
  page(rec, 'recommendations', [shelf('g1', BAD, [card('b2', BAD)]), shelf('g2', BAD + '2', [card('b3', 'x')])]);
  const html = viewHome();
  assert.doesNotMatch(html, /<img src=x/);
  assert.ok(html.includes(ESCAPED));
  assert.doesNotMatch(html, /<img\b/, 'no image element for Apple items without a cover from the host: no remote art, no broken image');
  assert.match(html, /<span class="art "><svg viewBox="0 0 100 100"[^>]*aria-hidden="true">/);
});

test('controls work without hover and motion follows the reduce setting', () => {
  const css = componentStyles, motion = read('ui/styles/motion.css');
  assert.match(css, /@media \(hover:none\)\{\.card \.hoverplay,\.cardmore,\.tt \.lk \.iconbtn\{opacity:1;transform:none\}\}/);
  assert.match(css, /\.card:hover \.cardmore,\.card:focus-within \.cardmore/);
  assert.match(motion, /\.reduce-motion \*,\.reduce-motion \*::before,\.reduce-motion \*::after\{animation:none!important;transition:none!important\}/);
  assert.doesNotMatch(css.slice(css.indexOf('/* Apple Music on Home')), /@keyframes|animation:/, 'placeholders are static');
});

test('headings come before their actions, every control is a named native button, and menus are menus', () => {
  const { rec, recent } = connect();
  page(recent, 'recent', Array.from({ length: 8 }, (_, n) => row(n)));
  page(rec, 'recommendations', REC());
  const html = view();
  for (const m of html.matchAll(/<div class="sechead">(<h3[^>]*>[^<]*<\/h3>)(.*?)<\/div>/g)) assert.ok(m[1].startsWith('<h3'), 'heading first');
  for (const m of html.matchAll(/<(\w+) [^>]*data-act="apple(?:Play|Open|More|SeeAll)"[^>]*>/g)) {
    assert.equal(m[1], 'button', m[0]);
    assert.match(m[0], /aria-label="[^"]+"/, m[0]);
  }
  assert.match(html, /data-act="appleMore"[^>]*aria-haspopup="menu" aria-expanded="false"/);
  assert.doesNotMatch(html, /\bstyle=|\son[a-z]+=/);
});

test('shelves keep the 176px card rule at every window: 6, 3 and 2 columns, never wider than the pane', () => {
  const { rec } = connect();
  page(rec, 'recommendations', [shelf('g1', 'Mix', Array.from({ length: 10 }, (_, n) => card('m' + n)))]);
  const v = env.el('#view');
  // Main pane widths: 1920 with Now playing (1340), 1366 with the 300px pane (826), 960 and 720 with the pane collapsed.
  // Top picks cards are larger, so a wide window shows five of them where the square cards show six.
  for (const [width, cols] of [[1340, 5], [1680, 5], [826, 3], [720, 3], [480, 2]]) {
    v.clientWidth = width;
    renderView({ keepFocus: true });
    const html = view();
    assert.match(html, new RegExp('<div class="shelf hs" data-cols="' + cols + '" data-sk="tp">'), 'width ' + width);
    // The row is `cols` wide and the other cards wait off to the side, so each shelf scrolls sideways with arrows.
    assert.equal((html.match(/<div class="card acard pick">/g) || []).length, 10, 'all ten cards are in the scrolling row at ' + width);
    assert.equal((html.match(/data-act="shelfScroll"/g) || []).length, 2, 'back and forward arrows at ' + width);
    assert.match(html, /aria-label="See all Top picks for you"/, 'more items than fit gives See all at ' + width);
  }
  v.clientWidth = 1340;
  const css = componentStyles;
  assert.match(css, /\.shelf\{display:grid;grid-template-columns:repeat\(var\(--cols,6\),minmax\(0,1fr\)\);gap:20px\}/);
  assert.equal(shared.SHELF_MAX, 6);
  // A Home shelf keeps the grid's column width and scrolls sideways past it, with no visible bar.
  assert.match(css, /\.shelf\.hs\{grid-template-columns:none;grid-auto-flow:column;grid-auto-columns:calc\(\(100% - \(var\(--cols,6\) - 1\) \* 20px\) \/ var\(--cols,6\)\);overflow-x:auto;/);
  assert.match(css, /\.shelf\.hs\{[^}]*scrollbar-width:none/);
  // The row clips on every side, so it is padded for focus rings, the hover lift and shadows, and the padding is cancelled.
  assert.match(css, /\.shelf\.hs\{[^}]*padding:8px 8px 20px;margin:-8px -8px -20px;scroll-padding-inline:8px\}/);
  assert.match(css, /\.shelfnav \.iconbtn\[aria-disabled="true"\]\{opacity:\.35;cursor:default\}/);
});

test('Home shelves: groups beyond the first two load on their own, scroll sideways, and cap at 12 extra groups and 20 list cards', () => {
  const real = globalThis.setTimeout;
  const waits = [];
  const capture = fn => {
    globalThis.setTimeout = (f, ms, ...a) => {
      if (ms !== browse.BROWSE_FOLLOW_MS) return real(f, ms, ...a);
      const t = { unref() {} };
      waits.push([t, f]);
      return t;
    };
    try { return fn(); } finally { globalThis.setTimeout = real; }
  };
  const { rec } = connect();
  const group = n => shelf('gr' + n, 'Group ' + n, Array.from({ length: 25 }, (_, i) => card('q' + n + '_' + i)));
  capture(() => page(rec, 'recommendations', [group(0), group(1)], { next_cursor: 'c2' }));
  assert.equal(waits.length, 1, 'the first page of groups schedules one quiet follow');
  let pageNo = 1;
  while (waits.length && pageNo < 10) {
    const [, fire] = waits.shift();
    capture(() => fire());
    const sent = browses().slice(-1)[0];
    assert.deepEqual(sent, { view: 'recommendations', cursor: 'c' + (pageNo + 1), refresh: false }, 'asked with the host\'s verified cursor');
    const col = { collection: { provider: 'appleMusic', key: 'k' + rec, revision: 0 } };
    capture(() => page(lastId('recommendations'), 'recommendations', [group(pageNo * 2), group(pageNo * 2 + 1)], { ...col, next_cursor: 'c' + (pageNo + 2), more: true }));
    pageNo++;
  }
  const entry = browse.colOf('recommendations');
  assert.equal(entry.items.length, browse.HOME_GROUP_TARGET, 'following stops once fourteen groups are loaded');
  assert.equal(waits.length, 0, 'no further page is read on its own');
  assert.equal(pageNo, 7, 'seven pages of two groups');
  const shelves = homeShelves();
  assert.equal(shelves.length, 1 + 12, 'Top picks plus at most twelve more groups');
  const html = view();
  assert.equal((html.match(/<div class="shelf hs"/g) || []).length, 13);
  assert.equal(shelves[0].items.length, 12, 'the wire keeps twelve items of a group');
  const top = /<section class="sec" aria-labelledby="ash0">.*?<\/section>/.exec(html)[0];
  assert.equal((top.match(/<div class="card acard pick">/g) || []).length, 12, 'all twelve are in the scrolling row, not only the first row');
  // Recently played is a plain list rather than a group: its row of cards stops at twenty, and See all has the rest.
  page(lastId('recent'), 'recent', Array.from({ length: 25 }, (_, n) => row(200 + n)));
  const recent = /<section class="sec" aria-labelledby="ash1">.*?<\/section>/.exec(view())[0];
  assert.equal((recent.match(/<div class="card acard">/g) || []).length, 20, 'a list shelf draws at most twenty cards');
  assert.match(recent, /aria-label="See all recently played"/);
  assert.match(top, /aria-label="See all Top picks for you"/, 'See all still opens the whole group');
  assert.match(top, /<span class="shelfnav" role="group" aria-label="Scroll Top picks for you"><button class="iconbtn" data-act="shelfScroll" data-dir="-1" data-fk="sh:tp:p" aria-disabled="true" aria-label="Scroll Top picks for you back">/);
  assert.match(top, /data-dir="1" data-fk="sh:tp:n" aria-label="Scroll Top picks for you forward">/);
  assert.doesNotMatch(top, /data-dir="1"[^>]*aria-disabled/, 'forward starts enabled');
});

test('a redraw keeps each Home shelf scrolled where it was, by shelf key, with its arrows in step', () => {
  const { rec } = connect();
  const cards = id => shelf(id, 'Mix ' + id, Array.from({ length: 10 }, (_, n) => card(id + n)));
  page(rec, 'recommendations', [cards('g1')]);
  const keysBefore = [...view().matchAll(/data-fk="(sh:[^"]+)"/g)].map(m => m[1]);
  assert.deepEqual(keysBefore, ['sh:tp:p', 'sh:tp:n'], 'arrow focus keys are the shelf key, not its place on the page');
  // A shelf arriving above Top picks does not rename its arrows.
  page(lastId('recent'), 'recent', Array.from({ length: 10 }, (_, n) => row(300 + n)));
  assert.deepEqual([...view().matchAll(/data-fk="(sh:[^"]+)"/g)].map(m => m[1]), ['sh:tp:p', 'sh:tp:n', 'sh:rp:p', 'sh:rp:n']);
  // Fake rows: ten cards of 200px with 20px gaps; clientWidth is cols cards wide.
  const mk = (sk, cols, left) => {
    const flags = {}, btn = d => ({ setAttribute: (k, v) => { flags[d + k] = v; } }), prev = btn('p'), next = btn('n');
    const sec = { querySelector: s => s.includes('data-dir="-1"') ? prev : next };
    return { dataset: { sk, cols: String(cols) }, children: Array.from({ length: 10 }, (_, i) => ({ offsetLeft: i * 220, offsetWidth: 200 })), scrollLeft: left, scrollWidth: 2180, clientWidth: cols * 220 - 20, style: { setProperty() {} }, closest: () => sec, flags };
  };
  const v = env.el('#view');
  let current = [], html = '';
  Object.defineProperty(v, 'innerHTML', { configurable: true, enumerable: true, get: () => html, set: h => { html = h; current = fresh; } });
  v.querySelectorAll = sel => sel.includes('.shelf.hs') || sel === '[data-cols]' ? current : [];
  let fresh = [];
  const redraw = (before, after) => { current = before; fresh = after; renderView({ keepFocus: true }); return after; };
  try {
    // A cover arriving redraws the page: the rows come back where they were, and the arrows say where they are.
    redraw([], [mk('tp', 6, 0), mk('rp', 6, 0)]); // the first draw of Home for this account
    let [tp, rp] = redraw([mk('tp', 6, 720), mk('rp', 6, 880)], [mk('tp', 6, 0), mk('rp', 6, 0)]);
    assert.equal(tp.scrollLeft, 720); assert.equal(rp.scrollLeft, 880);
    assert.deepEqual([tp.flags['paria-disabled'], tp.flags['naria-disabled']], ['false', 'false'], 'mid row: both arrows live');
    assert.deepEqual([rp.flags['paria-disabled'], rp.flags['naria-disabled']], ['false', 'true'], 'at the end: forward is dim');
    // A shelf that was never scrolled stays at the start, and its back arrow is dim.
    [tp] = redraw([mk('tp', 6, 0)], [mk('tp', 6, 0)]);
    assert.equal(tp.scrollLeft, 0);
    assert.equal(tp.flags['paria-disabled'], 'true');
    // A column count change keeps the first card in view, not the pixel offset: 720px showed cards 3 to 8 of six columns.
    [tp] = redraw([mk('tp', 6, 720)], [mk('tp', 3, 0)]);
    assert.equal(tp.scrollLeft, 660, 'card 3 is first at three columns');
    assert.equal(tp.flags['paria-disabled'], 'false');
    // An arrow's glide that a redraw cuts short is finished afterwards, once, and not when it had already arrived.
    const glide = mk('tp', 6, 0), scrolls = [];
    glide.scrollBy = o => scrolls.push(o);
    const arrow = { dataset: { dir: '1' }, getAttribute: () => 'false', closest: () => ({ querySelector: () => glide }) };
    assert.equal(browseAct('shelfScroll', arrow), true);
    assert.deepEqual(scrolls, [{ left: 1170, behavior: 'smooth' }], 'the arrow still scrolls by most of the row');
    glide.scrollLeft = 500; // mid-glide
    const asked = [], resumed = mk('tp', 6, 0);
    resumed.scrollTo = o => asked.push(o);
    redraw([glide], [resumed]);
    assert.equal(resumed.scrollLeft, 500, 'the redraw puts the row where the glide had got to');
    assert.deepEqual(asked, [{ left: 880, behavior: 'smooth' }], 'and carries on to the end of the row, the farthest it could go');
    resumed.scrollLeft = 880;
    browse.syncShelfNav(resumed); // arrived
    const later = mk('tp', 6, 0);
    later.scrollTo = o => asked.push(o);
    redraw([resumed], [later]);
    assert.equal(later.scrollLeft, 880);
    assert.equal(asked.length, 1, 'an arrival leaves nothing to finish');
    // Leaving Home and coming back draws the row where it was left (a page without shelves keeps what was saved).
    redraw([mk('tp', 3, 660)], []);
    [tp] = redraw([], [mk('tp', 3, 0)]);
    assert.equal(tp.scrollLeft, 660);
    // Another account generation never inherits a position.
    fresh = []; // the sign-in redraws draw no Apple shelves until its pages arrive
    connect();
    [tp] = redraw([], [mk('tp', 6, 0)]);
    assert.equal(tp.scrollLeft, 0, 'a new account generation starts at the start');
    assert.equal(tp.flags['paria-disabled'], 'true');
  } finally {
    delete v.innerHTML;
    v.innerHTML = '';
    v.querySelectorAll = () => [];
  }
});

test('Home shelf arrows scroll by most of the row, dim at either end, and a short shelf has none', () => {
  const { rec } = connect();
  page(rec, 'recommendations', [shelf('g1', 'Mix', Array.from({ length: 12 }, (_, n) => card('m' + n))), shelf('g2', 'Few', [card('f1'), card('f2')])]);
  const html = view();
  assert.equal((html.match(/data-act="shelfScroll"/g) || []).length, 2, 'only the long shelf has arrows');
  assert.doesNotMatch(html, /Scroll Few/);
  const calls = [];
  const flags = {};
  const mkBtn = dir => {
    const b = { dataset: { dir }, getAttribute: k => flags[dir + k] ?? null, setAttribute: (k, v) => { flags[dir + k] = v; }, closest: () => sec };
    return b;
  };
  const prev = mkBtn('-1'), next = mkBtn('1');
  const shelfEl = { clientWidth: 1000, scrollWidth: 2500, scrollLeft: 0, scrollBy: o => calls.push(o), closest: () => sec };
  const sec = { querySelector: s => s === '.shelf.hs' ? shelfEl : s.includes('data-dir="-1"') ? prev : s.includes('data-dir="1"') ? next : null };
  assert.equal(browseAct('shelfScroll', next), true);
  assert.deepEqual(calls.pop(), { left: 900, behavior: 'smooth' }, 'forward moves 90% of the row');
  assert.equal(browseAct('shelfScroll', prev), true);
  assert.deepEqual(calls.pop(), { left: -900, behavior: 'smooth' });
  browse.syncShelfNav(shelfEl);
  assert.equal(flags['-1aria-disabled'], 'true', 'at the start back is dim');
  assert.equal(flags['1aria-disabled'], 'false');
  shelfEl.scrollLeft = 1500;
  browse.syncShelfNav(shelfEl);
  assert.equal(flags['-1aria-disabled'], 'false');
  assert.equal(flags['1aria-disabled'], 'true', 'at the end forward is dim');
  flags['1aria-disabled'] = 'true';
  assert.equal(browseAct('shelfScroll', next), true, 'a dim arrow is consumed and does nothing');
  assert.equal(calls.length, 0);
});

test('at 760px and below a list page header stacks and its actions wrap, so Shuffle never runs off the pane', () => {
  const css = read('ui/styles/responsive.css');
  const at = css.indexOf('@container main (max-width:760px){');
  assert.ok(at >= 0);
  const block = css.slice(at, css.indexOf('\n}', at));
  assert.match(block, /\n \.pagehead\{flex-direction:column;align-items:flex-start;gap:16px\}/);
  assert.match(block, /\n \.pagehead \.acts\{flex-wrap:wrap\}/);
  // Wider panes keep the side by side header.
  assert.match(read('ui/styles/collections.css'), /\.pagehead\{display:flex;align-items:flex-end;justify-content:space-between;gap:24px;/);
  // The album page puts both actions in that header, where the rule applies.
  const { rec } = connect();
  page(rec, 'recommendations', [shelf('g1', 'Mix', [card('w1', 'Wide album')])]);
  act('appleOpen', 'Open Wide album');
  page(lastId('albumTracks'), 'albumTracks', [row(801, { position: 0 }), row(802, { position: 1 })], { detail: ref('album', 'w1'), next_cursor: 'k2' });
  assert.match(view(), /^<div class="colhead"><span class="art cover">[^]*?<div class="kind">Album<\/div><h1>Wide album<\/h1><div class="madeby">Curator w1<\/div><div class="chips"><span class="chip">2 songs shown<\/span><span class="chip">Apple Music<\/span><\/div><div class="colacts"><button class="btn primary" data-act="appleListPlay"[^>]*>[^]*?Play<\/button><button class="btn ghost" data-act="appleListShuffle"[^>]*>[^]*?Shuffle<\/button>/);
  assert.match(block, /\n \.colhead\{flex-direction:column;align-items:flex-start\}/);
  assert.match(block, /\n \.colacts\{flex-wrap:wrap\}/);
  back();
});

test('Add music folders opens Settings at Library even when Settings has never been open', async () => {
  // This file never opens Settings before this test, so it is the first open of the session.
  assert.match(read('ui/js/main.js'), /case 'librarySettings': openSettingsAt\('library'\); break;/);
  const { openSettingsAt, closeSettings } = await import('../../../ui/js/views/settings.js');
  openSettingsAt('library');
  assert.match(env.el('#settings').innerHTML, /aria-labelledby="tab-library"/);
  closeSettings();
});

test('a browse song links its artist once the host names it, and a row that cannot play never does', async () => {
  const { artistLinkHtml } = await import('../../../ui/js/ui/links.js');
  const { recent } = connect();
  page(recent, 'recent', [row(801), row(802, { availability: 'unavailable' })], { next_cursor: 'k2' });
  act('appleSeeAll', 'See all recently played');
  const before = view();
  assert.match(before, /<div class="ar ellipsis">Artist 801<\/div>/, 'plain text until an artist is named: no dead button');
  assert.doesNotMatch(before, /data-route="appleArtist"/);
  onBridge({ op: 'appleTrackArtists', payload: { tracks: [{ id: 'c801', artist: '5001' }, { id: 'c802', artist: '5002' }] } });
  // The list page redraws on its own: the playable row's artist opens the Apple artist page.
  const after = view();
  assert.match(after, /<div class="ar ellipsis"><button class="textlink" data-act="go" data-route="appleArtist" data-id="5001">Artist 801<\/button><\/div>/);
  assert.match(after, /<div class="ar ellipsis">Artist 802<\/div>/, 'an unplayable row stays plain text');
  assert.doesNotMatch(after, /data-id="5002"/);
  // The same song in the player bar and Now playing uses the same link, so a played Home song opens its artist.
  const sid = [...Lib.byIdent.entries()].find(([k]) => k.includes('c801'))[1];
  assert.equal(artistLinkHtml(song(sid)), '<button class="textlink" data-act="go" data-route="appleArtist" data-id="5001">Artist 801</button>');
  back();
});
