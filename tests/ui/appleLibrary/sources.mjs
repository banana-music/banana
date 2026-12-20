import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  env, loadLibrary, DEMO, multiService, resetProviderState, setRoute, renderView, viewLibrary,
  renderPlaylists, view, browses, status, bstate, connectApple
} from './fixture.mjs';

// ---------- before Apple Music is on, or before an account ----------

test('with Apple Music off Library and Liked songs keep their exact local markup and no Apple row appears', () => {
 resetProviderState();
 setRoute({ name: 'library' });
 loadLibrary(DEMO);
 status('notInstalled');
 env.take();
 renderView({ keepFocus: true });
 const lib = view();
 assert.doesNotMatch(lib, /srctabs|Apple Music|data-act="libSource"/);
 assert.match(lib, /^<div class="pagehead"><div><h1>Library<\/h1><div class="meta">/);
 assert.match(lib, /<table class="tt covers" data-ctx="library"/);
 assert.match(lib, /data-act="like"/, 'local rows keep their hearts');
 setRoute({ name: 'liked' });
 renderView({ keepFocus: true });
 const liked = view();
 assert.doesNotMatch(liked, /likedFilter|Apple Music Favorites|data-act="likedFilter"/);
 assert.match(liked, /^<div class="pagehead"><div><h1>Liked songs<\/h1><div class="meta">/);
 assert.match(liked, /data-act="playCtx" data-ctx="liked"/);
 renderPlaylists();
 assert.doesNotMatch(env.el('#pllist').innerHTML, /appleSidebar|plskel|Apple Music/);
 assert.equal(multiService(), false);
 assert.deepEqual(browses(), [], 'nothing about Apple Music is asked for');
});

test('signed out, Apple Music is a source that explains how to connect; connected without a browse state it waits', () => {
 connectApple();
 status('signedOut', { click: 4 });
 setRoute({ name: 'library', source: 'apple', section: 'songs' });
 env.take();
 renderView({ keepFocus: true });
 let html = view();
 assert.match(html, /<div class="titleline"><h1>Library<\/h1><div class="srctabs" role="group" aria-label="Library source"><button class="srctab" data-act="libSource" data-source="pc" data-fk="lib:src:pc" aria-pressed="false">On this PC<\/button><button class="srctab" data-act="libSource" data-source="apple" data-fk="lib:src:apple" aria-pressed="true">Apple Music<\/button><\/div><\/div>/);
 assert.equal((html.match(/data-act="libSection"/g) || []).length, 0, 'no section tabs while signed out');
 assert.ok(html.includes('<p>Connect Apple Music to see your recommendations and library.</p><button class="btn ghost" data-act="appleSettings" data-fk="set">Open Settings</button>'));
 assert.deepEqual(browses(), [], 'no request before an account is connected');
 // On this PC beside the signed-out Apple source stays the local table.
 renderView({ keepFocus: true });
 const pc = viewLibrary({ name: 'library', source: 'pc' });
 assert.match(pc, /data-ctx="library"/);
 assert.match(pc, /aria-pressed="true">On this PC<\/button>/);
 // Liked songs: All keeps the local likes first and gives the Apple heading the connect line.
 setRoute({ name: 'liked', filter: 'all' });
 renderView({ keepFocus: true });
 html = view();
 assert.match(html, /<h1>Liked songs<\/h1><div class="pilltabs" role="group" aria-label="Liked songs source">/);
 assert.ok(html.indexOf('id="like-pc"') < html.indexOf('id="like-apple"'), 'On this PC then Apple Music');
 assert.match(html, /<h2 id="like-apple">Apple Music<span class="srcsub">Favorites<\/span><\/h2>/);
 assert.ok(html.indexOf('Connect Apple Music to see your recommendations and library.') > html.indexOf('id="like-apple"'));
 assert.equal((html.match(/data-act="browseRetry"/g) || []).length, 0, 'signed out has no Retry');
 assert.deepEqual(browses(), []);
 // Connected, but the browse state has not arrived: the Apple library waits with static rows and asks nothing yet.
 status('connected');
 setRoute({ name: 'library', source: 'apple', section: 'songs' });
 renderView({ keepFocus: true });
 html = view();
 assert.match(html, /aria-busy="true"><div class="askrows"/);
 assert.deepEqual(browses(), []);
 // Without a browse state nothing is asked and no Apple row, shortcut or placeholder is drawn: the local rows stay.
 renderPlaylists();
 let side = env.el('#pllist').innerHTML;
 assert.doesNotMatch(side, /appleSidebar|plskel|Apple Music playlists/);
 assert.match(side, /data-id="pl\.golden-hour"/);
 // The browse state arrives: the library playlists read goes out once on its own, and its rows hold their place with
 // static loading rows below the local ones.
 bstate();
 const asked = browses();
 assert.deepEqual(asked.filter(b => b.view === 'libraryPlaylists'), [{ view: 'libraryPlaylists', refresh: false }], 'the sidebar reads the playlists without the Playlists section being opened');
 assert.deepEqual(asked.map(b => b.view).sort(), ['libraryPlaylists', 'librarySongs'], 'beside the Songs section on screen');
 renderPlaylists();
 side = env.el('#pllist').innerHTML;
 assert.match(side, /data-id="pl\.sunday-slow"[^]*<div class="plskelrows" aria-hidden="true">/, 'local rows first, then the loading rows');
 assert.doesNotMatch(side, /No playlists yet|Apple Music playlists/);
 renderView({ keepFocus: true });
 assert.equal(browses().length, 2, 'redraws never ask again');
 env.el('#announce').textContent = '';
});
