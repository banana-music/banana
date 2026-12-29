import {LIMITS, cleanLibrary} from './logic/clean.js';
import {UPDATE, onUpdateStatus, renderUpdateNotice} from './updates.js';
import {cleanSettings} from './logic/settingsModel.js';
import {field, plural} from './logic/util.js';
import {renderVolume} from './player/bar.js';
import {onPlayerChange, resetNPKey} from './player/nowplaying.js';
import {onAudioLevels} from './player/fullscreenMotion.js';
import {lyricsSettingChanged, onLyrics} from './player/lyrics.js';
import {onLyricsOffset} from './player/lyricsOffset.js';
import {backStack, fwdStack, route, routeValid, setRoute} from './router.js';
import {SAVE_PROBLEMS, START_PROBLEMS} from './logic/listenerData.js';
import {SAVED} from './saved.js';
import {H, Lib, S, connectListenerSaver, loadLibrary, metaOf, recentChoiceUnsaved, save, songFromMeta, useHostPlaylistGenres} from './state.js';
import {$, esc} from './ui/dom.js';
import {onPlaylistGenre} from './ui/playlistGenre.js';
import {toast} from './ui/toast.js';
import {lookForThemes, onThemes} from './themes.js';
import {onThemeGallery} from './themeGallery.js';
import {renderView} from './views/index.js';
import {hostAnswers} from './views/search.js';
import {playlistHasMissingSongs} from './views/playlist.js';
import {eqDragging, holdRefresh, refreshSettings} from './views/settings.js';
import {askAppleEqualizer} from './appleEqualizer.js';
import {onDiscordPreview} from './views/integrations.js';
import {renderDemoNote, renderPlaylists} from './views/sidebar.js';
import {onAddons, onProviderArtist, onProviderArtistTracks, onProviderBrowseArt, onProviderCollection, onProviderSearchArt, onProviderSearchCatalog, onProviderSearchResults} from './addons.js';
import {askSoloist, onSoloist} from './soloist.js';
import {onProviderLibrary} from './scLibrary.js';
import {onScHome, scHomeMoved, scHomeSettingChanged} from './views/scHome.js';
import {onSpotifyLikes, spotifyLibrarySettingChanged} from './spotifyLikes.js';
import {onSpotifyPlaylists, syncSpotifyPlaylists} from './spotifyPlaylists.js';
import {onSpotifyLikesPage} from './spotifyRun.js';
import {onLinkError, onPlaylistResult} from './soundcloud.js';
import {onScLikeCover} from './scLikeCovers.js';
import {onRecentCoverArt} from './recentCovers.js';
import {onProviderLookup} from './keptSongs.js';
import {P, PROVIDER_ACCOUNTS_LIMITS, applyProviderAccounts} from './providers.js';
import {isMacPlatform} from './shortcuts.js';
import {appleOn, onAppleError, onAppleResults, onAppleSearchFailed, onAppleStatus} from './apple.js';
import {onAppleArtistFailed, onAppleArtistPage, onAppleTrackArtists} from './appleArtist.js';
import {onArtistMotion} from './appleArtistMotion.js';
import {lookSettingChanged, onArtistLook} from './artistLook.js';
import {onAppleMix, onAppleMixFailed, onProviderRelated, onRadioConnection, radioAddonsChanged} from './radio.js';
import {onAppleStation, onAppleStationFailed} from './appleStation.js';
import {onAppleFavorite, onAppleUnlike} from './appleFavorites.js';
import {onAppleLibraryWrite} from './appleLibraryWrites.js';
import {onApplePlaylistGenreKey} from './browse/responses.js';
import {onAppleBrowseFailed, onAppleBrowseMeta, onAppleBrowsePage, onAppleBrowseState} from './appleBrowse.js';
import {onAppleHiResArt} from './appleHiRes.js';
import {onArtBindings, onArtPage, onArtState} from './ui/artRegistry.js';
import {WIRE} from './logic/appleWire.js';
import {Sim, persistResume, played} from './host/preview.js';
import {L, entryOf, applyPosition, applySnapshot} from './host/snapshot.js';
import {QUEUE_CAP, Q, quiet, addingArtistSongs, onArtistPlay, PLAY, isBoundedSource, A, NOTICE, onNotice} from './host/commands.js';

export {Sim, persistResume, played};
export {L, entryOf, applyPosition, applySnapshot};
export {QUEUE_CAP, Q, quiet, addingArtistSongs, PLAY, isBoundedSource, A, NOTICE, onNotice};

// Only this module talks to the desktop bridge. It also handles library transfers and settings.
export const live = typeof window.banana === 'object' && window.banana !== null && typeof window.banana.onMessage === 'function';
// A host that serves a library sends it itself, the demo one included.
export const servesLibrary = live && typeof window.banana.requestLibrary === 'function';

/* How many times the listener has asked to start a song, from this page. A request that waits for another (a SoundCloud
   link read one at a time) compares it to tell whether the listener chose something else while it waited. Only the
   commands that start a song count, the same ones the host counts. */
const SONG_STARTS = new Set(['playNow', 'startCollection', 'startList', 'jump', 'next', 'previous']);
// `chosen` leaves out moving about the queue (a jump, Next, Previous): it counts only a new song or list.
const NEW_CHOICES = new Set(['playNow', 'startCollection', 'startList']);
export const songStarts = {n: 0, chosen: 0};
export function send(op, payload) {
 const instead = op === 'resolveKeepQueue' && payload && payload.choice === 'startInstead';
 if (SONG_STARTS.has(op) || instead) songStarts.n++;
 if (NEW_CHOICES.has(op) || instead) songStarts.chosen++;
 try { const f = window.banana[op]; if (typeof f !== 'function') return null; return payload === undefined ? f.call(window.banana) : f.call(window.banana, payload); }
 catch { console.warn('banana bridge: ' + op + ' failed'); return null; }
}

export function onPrompt(p) {
 if (!p || p.id === undefined) return;
 if (L.prompt) send('resolveKeepQueue', {prompt: L.prompt, choice: 'cancel'});
 L.prompt = p.id;
 const src = p.source || {}, total = +p.total || 0, already = +field(p, 'alreadyQueued', 'already_queued') || 0, picks = +field(p, 'survivingPicks', 'surviving_picks') || 0;
 const d = $('#keep');
 d.innerHTML = '<div class="prompt"><h2 id="keepTitle">Keep your queue?</h2><p>' + esc(src.title || 'This playlist') + ': ' + already + ' of ' + total + ' songs are already playing or queued. Start instead keeps ' + plural(picks, 'song', 'songs') + ' you picked and replaces the rest.</p><div class="acts"><button class="btn primary" data-keep="startInstead">Start instead</button><button class="btn ghost" data-keep="addAll">Add all</button><button class="btn ghost" data-keep="addOnlyNew"' + (field(p, 'onlyNewEnabled', 'only_new_enabled') === false ? ' disabled' : '') + '>Add only new</button><button class="btn ghost" data-keep="cancel">Cancel</button></div></div>';
 if (!d.open) d.showModal();
}
/* The host answers every text typed twice, with songs and with lyrics. Mostly the library shows the songs already and no lyrics
   hold the text, so the page is drawn again only when it shows something else than before. */
function takeAnswer(take) {
 const before = route.name === 'search' ? hostAnswers() : null;
 take();
 if (before !== null && hostAnswers() !== before) renderView({keepFocus: true});
}
export function onResults(p) {
 const qid = field(p, 'queryId', 'query_id');
 if (qid !== L.query) return;
 takeAnswer(() => { L.results = ((p && p.tracks) || []).map(songFromMeta); });
}
const LYRIC_ANSWERS_KEPT = 12;
export function onLyricsMatches(p) {
 const asked = L.lyricsAsked;
 if (!asked || field(p, 'queryId', 'query_id') !== asked.id || !Array.isArray(p.songs)) return;
 const hits = new Map(p.songs.filter(x => typeof x?.id === 'string' && typeof x.line === 'string').map(x => [x.id, x.line]));
 takeAnswer(() => {
  L.lyrics = {text: asked.text, hits, done: p.done !== false};
  const answers = L.lyricsAnswers || (L.lyricsAnswers = new Map());
  answers.delete(asked.text);
  answers.set(asked.text, L.lyrics);
  if (answers.size > LYRIC_ANSWERS_KEPT) answers.delete(answers.keys().next().value);
 });
}
/* A host library replaces the embedded demo. Queue entries keep their songs by identity,
   the current page stays if its album, artist or playlist still exists, otherwise Home. */
export function applyLibrary(data) {
 const entries = [S.cur].concat(S.up).filter(Boolean).map(e => [e, metaOf(e.song)]);
 loadLibrary(data);
 for (const [e, m] of entries) if (m) e.song = songFromMeta(m);
 const keep = x => routeValid(x.route);
 backStack.splice(0, backStack.length, ...backStack.filter(keep));
 fwdStack.splice(0, fwdStack.length, ...fwdStack.filter(keep));
 if (!routeValid(route)) setRoute({name: 'home'});
 renderDemoNote();
 resetNPKey();
 renderView({keepFocus: true}); renderPlaylists(); onPlayerChange();
 if ($('#settings').open) refreshSettings();
}
/* The desktop keeps its answers until the page has finished loading and then sends them all. The library and
   the settings are each asked for again when host messages arrive without them, and on two timers after the
   load, but at most PULL_TRIES times until an answer comes. An applied library refills the tries, so a later
   re-ask (a paging gap, an unknown generation, a finished scan) is bounded the same way. */
export const PULL_TRIES = 4, PULL_GAP_MS = 250;
export const pullState = op => ({op, got: false, left: PULL_TRIES, at: -Infinity});
export const LIB = pullState('requestLibrary'), SET = pullState('requestSettings');
export function pull(P) {
 if (!live || P.got || P.left <= 0 || typeof window.banana[P.op] !== 'function') return false;
 if (P === LIB && PG.gen !== null) return false;
 const now = performance.now();
 if (now - P.at < PULL_GAP_MS) return false;
 P.at = now; P.left--;
 send(P.op);
 return true;
}
export const requestLibrary = () => pull(LIB);
export const requestSettings = () => pull(SET);
export function libraryArrived() { LIB.got = true; LIB.left = PULL_TRIES; }
export function reaskLibrary() { LIB.got = false; if (!pull(LIB) && LIB.left > 0) setTimeout(requestLibrary, PULL_GAP_MS); }
/* The host also sends settings on its own, for example during a scan. Those carry no Apple status and nothing about a newer
   Banana, and what was sent before the page's first request is lost. So when either is missing after the first settings,
   they are asked for once more. */
/* An error reply soon after an unanswered request is the host saying it cannot serve it, not the user's doing. */
export const recentPull = () => { const now = performance.now(); return [LIB, SET].some(P => !P.got && now - P.at < 1500); };

/* Paged library: libraryBegin opens a generation, pages arrive with seq 0..n and the last one swaps
   the library in. A gap, an unknown generation or a stalled transfer drops the staging and asks again;
   pages of an older generation are ignored. */
export const PG = {gen: null, demo: false, next: 0, parts: null, applied: null, timer: 0};
export const PAGE_STALL_MS = 3000;
export const libraryPending = () => !LIB.got || PG.gen !== null || !SET.got || H.settings?.scan?.state === 'scanning';
export const u32 = v => Number.isInteger(v) && v >= 0 && v <= 0xffffffff;
export function dropStaging() { clearTimeout(PG.timer); PG.gen = null; PG.parts = null; PG.next = 0; }
export function armStall() { clearTimeout(PG.timer); const gen = PG.gen; PG.timer = setTimeout(() => { if (PG.gen === gen) { dropStaging(); reaskLibrary(); } }, PAGE_STALL_MS); }
export function onLibraryBegin(p) {
 if (!p || !u32(p.gen)) return;
 if (LIB.got && PG.applied !== null && p.gen <= PG.applied) return;
 dropStaging();
 PG.gen = p.gen; PG.demo = p.demo === true; PG.parts = {artists: [], albums: [], songs: [], playlists: []};
 armStall();
}
export function onLibraryPage(p) {
 if (!p || !u32(p.gen)) return;
 if (PG.gen === null || p.gen !== PG.gen) {
  if (PG.gen === null ? PG.applied !== null && p.gen <= PG.applied : p.gen < PG.gen) return;
  dropStaging(); reaskLibrary(); return;
 }
 if (p.seq !== PG.next) { dropStaging(); reaskLibrary(); return; }
 for (const k of ['artists', 'albums', 'songs', 'playlists']) {
  const add = p[k]; if (add === undefined) continue;
  if (!Array.isArray(add) || PG.parts[k].length + add.length > LIMITS[k]) { dropStaging(); return; }
  const to = PG.parts[k]; for (let i = 0; i < add.length; i++) to.push(add[i]);
 }
 PG.next++;
 if (p.last !== true) { armStall(); return; }
 const raw = {demo: PG.demo, local: !PG.demo, ...PG.parts, related: {}}, gen = PG.gen;
 dropStaging(); PG.applied = gen;
 libraryArrived(); applyLibrary(cleanLibrary(raw));
}

export function onSettings(p) {
 const s = cleanSettings(p); if (!s) return;
 const prev = H.settings; H.settings = s; SET.got = true;
 if (prev && prev.onlineLyrics !== s.onlineLyrics) lyricsSettingChanged();
 if (!prev || prev.spotifyLibrary !== s.spotifyLibrary) { spotifyLibrarySettingChanged(); syncSpotifyPlaylists(); }
 if (!prev || prev.appleArtistLook !== s.appleArtistLook) lookSettingChanged();
 if (!prev || prev.soundcloudHome !== s.soundcloudHome || prev.soundcloudHomeHidden !== s.soundcloudHomeHidden) scHomeSettingChanged();
 // Settings replies can arrive after a newer slider or mute action.
 if (!S.volumeEdited) { S.volume = s.volume; S.muted = s.muted; }
 renderVolume();
 renderUpdateNotice();
 // A switch between the demo and local music, or a scan that changed the library, means a new one: ask for it. A host
 // that sends no libraryRev is asked after every scan.
 const scanEnded = !!prev && prev.scan?.state === 'scanning' && s.scan?.state !== 'scanning';
 if (prev && (prev.mode !== s.mode || (scanEnded && (s.libraryRev === undefined || s.libraryRev !== prev.libraryRev)))) { LIB.left = Math.max(LIB.left, 1); reaskLibrary(); }
 // A playlist says which songs are missing only once a scan has ended, also one that changed nothing.
 else if (scanEnded && route.name === 'playlist' && playlistHasMissingSongs(route.id)) renderView({keepFocus: true});
 // A held equalizer band is not redrawn under the pointer; the window follows the host when it is let go.
 if ($('#settings').open) { if (eqDragging()) holdRefresh(); else refreshSettings(); }
 askAppleEqualizer();
}

let listenerSaver = null;
const tellListener = text => { if (text) toast(text, undefined, undefined, undefined, 12000); };
/* What was wrong with Banana's files at this start. More than one can come at once, and then they share the message. */
const startNews = [];
const tellAtStart = text => { if (text) { startNews.push(text); tellListener(startNews.join(' ')); } };
/* The host refused while the first library was still awaited: say so instead of loading for ever. A library that does
   arrive later replaces this like the loading state. */
function libraryFailed() {
 if (!Lib.data?.loading || LIB.got || PG.gen !== null) return;
 Lib.data.failed = true;
 renderView({keepFocus: true});
}

const FOLDER_REFUSED = {
 alreadyListed: 'That folder is already in your library.',
 containsListed: 'That folder contains one you already added. Remove that one first.',
 notAFolder: 'Couldn\'t add that folder. It may be a shortcut, or it has moved.',
 listFull: 'Your folder list is full. Remove a folder to add another.',
 badPath: 'Couldn\'t add that folder.'
};
const FOLDERS_RESET = 'Banana couldn\'t read the list of your music folders, so your songs are missing. Add the folders again in Settings, under Library.';
export function onBridge(m) {
 if (typeof m === 'string') { try { m = JSON.parse(m); } catch { return; } }
 if (!m || typeof m !== 'object') return;
 try {
  switch (m.op) {
   case 'snapshot': applySnapshot(m.payload); break;
   case 'position': applyPosition(m.payload); break;
   case 'notice': onNotice(m.payload); break;
   case 'prompt': onPrompt(m.payload); break;
   case 'searchResults': onResults(m.payload); break;
   case 'lyricsMatches': onLyricsMatches(m.payload); break;
   case 'library': if (m.payload && typeof m.payload === 'object' && Array.isArray(m.payload.songs)) { dropStaging(); libraryArrived(); applyLibrary(cleanLibrary(m.payload)); } break;
   case 'libraryBegin': onLibraryBegin(m.payload); break;
   case 'libraryPage': onLibraryPage(m.payload); break;
   case 'settings': onSettings(m.payload); break;
   case 'playlistGenre': onPlaylistGenre(m.payload); break;
   case 'themes': onThemes(m.payload); break;
   case 'themeGallery': onThemeGallery(m.payload); break;
   case 'discordPreview': onDiscordPreview(m.payload); break;
   // How loud the local song playing now is, for the full screen player's motion; null once none plays.
   case 'audioLevels': onAudioLevels(m.payload); break;
   case 'lyrics': onLyrics(m.payload); break;
   case 'lyricsOffset': onLyricsOffset(m.payload); break;
   case 'addons': onAddons(m.payload); radioAddonsChanged(); askSoloist(); break;
   case 'soloist': onSoloist(m.payload); break;
   case 'updateStatus': onUpdateStatus(m.payload); break;
   case 'providerSearchResults': onProviderSearchResults(m.payload); break;
   case 'providerLookup': onProviderLookup(m.payload); break;
   case 'providerSearchCatalog': onProviderSearchCatalog(m.payload); break;
   case 'providerSearchArt': onProviderSearchArt(m.payload); break;
   case 'providerArtist': onProviderArtist(m.payload); scHomeMoved(); break;
   case 'providerBrowseArt': if (!onRecentCoverArt(m.payload)) onProviderBrowseArt(m.payload); break;
   case 'providerCollection': onProviderCollection(m.payload); break;
   case 'providerArtistTracks': onProviderArtistTracks(m.payload); break;
   case 'providerRelated': onProviderRelated(m.payload); break;
   case 'providerLibrary':
    if (onSpotifyLikes(m.payload)) onSpotifyLikesPage();
    else if (!onSpotifyPlaylists(m.payload)) { onProviderLibrary(m.payload); scHomeMoved(); }
    break;
   case 'providerHome': onScHome(m.payload); break;
   // Future host contract (no host advertises this op yet):
   // {services:[{id:'apple'|'spotify'|'soundcloud', status:'connected'|'syncFailed'|'disconnected',
   //   account?: display name only, never an email or token (max 64 characters),
   //   likedIds?: [song id string, max 128 characters, at most 500]}]}
   // Bound the envelope here before cleaning: plain object with at most 8 service entries.
   case 'providerAccounts': {
    const payload = m.payload;
    const services = payload && typeof payload === 'object' && !Array.isArray(payload) ? payload.services : null;
    if (!Array.isArray(services) || services.length > PROVIDER_ACCOUNTS_LIMITS.services) break;
    const bound = s => s && typeof s === 'object' && !Array.isArray(s)
     && typeof s.id === 'string' && s.id.length <= PROVIDER_ACCOUNTS_LIMITS.serviceIdChars
     && (s.account === undefined || (typeof s.account === 'string' && s.account.length <= PROVIDER_ACCOUNTS_LIMITS.accountChars))
     && (s.likedIds === undefined || (Array.isArray(s.likedIds) && s.likedIds.length <= PROVIDER_ACCOUNTS_LIMITS.likedIds && s.likedIds.every(x => typeof x === 'string' && x.length <= PROVIDER_ACCOUNTS_LIMITS.likedIdChars)));
    if (!services.every(bound)) break;
    if (applyProviderAccounts({services})) {
     P.remoteActions = hasOp('providerAction');
     renderPlaylists();
     if (route.name === 'playlist' || route.name === 'liked') renderView({keepFocus: true});
     if ($('#settings').open) refreshSettings();
    }
    break;
   }
   // What became of the likes, playlists and page settings the page sent to be kept.
   case 'listenerSaved': listenerSaver?.answer(m.payload); break;
   // The host already applied the value for this run; only writing it to disk failed, so nothing reverts.
   case 'settingsSaveFailed': toast('Couldn\'t save settings.'); break;
   case 'settingsReset': tellAtStart('Your settings couldn\'t be read, so they were reset.'); break;
   case 'foldersReset': tellAtStart(FOLDERS_RESET); break;
   case 'folderRefused': { const why = m.payload && m.payload.reason; toast(Object.hasOwn(FOLDER_REFUSED, why) ? FOLDER_REFUSED[why] : FOLDER_REFUSED.badPath); break; }
   // A host without a library answers the request with an error; that is not the user's doing.
   case WIRE.out.status: onAppleStatus(m.payload); onRadioConnection(); break;
   case WIRE.out.results: onAppleResults(m.payload); break;
   case WIRE.out.searchFailed: onAppleSearchFailed(m.payload); break;
   case WIRE.out.artistPage: onAppleArtistPage(m.payload); break;
   case WIRE.out.artistFailed: onAppleArtistFailed(m.payload); break;
   case WIRE.out.artistPlay: onArtistPlay(m.payload); break;
   case 'artistLook': if (onArtistLook(m.payload)) renderView({keepFocus: true}); break;
   case 'artistLookMotion':
   case WIRE.out.artistMotion: if (onArtistMotion(m.payload)) renderView({keepFocus: true}); break;
   case WIRE.out.mix: onAppleMix(m.payload); break;
   case WIRE.out.mixFailed: onAppleMixFailed(m.payload); break;
   case WIRE.out.station: onAppleStation(m.payload); break;
   case WIRE.out.stationFailed: onAppleStationFailed(m.payload); break;
   case WIRE.out.favorite: onAppleFavorite(m.payload); break;
   case WIRE.out.libraryWrite: onAppleLibraryWrite(m.payload); onAppleUnlike(m.payload); break;
   case WIRE.out.trackArtists: onAppleTrackArtists(m.payload); break;
   case WIRE.out.browseState: onAppleBrowseState(m.payload); break;
   case WIRE.out.playlistGenreKey: onApplePlaylistGenreKey(m.payload); break;
   case WIRE.out.browsePage: onAppleBrowsePage(m.payload); break;
   case WIRE.out.browseFailed: onAppleBrowseFailed(m.payload); break;
   case WIRE.out.browseMeta: onAppleBrowseMeta(m.payload); break;
   case WIRE.out.hiResArt: onAppleHiResArt(m.payload); break;
   case WIRE.out.artBindings: onArtBindings(m.payload); break;
   case WIRE.out.artPage: onArtPage(m.payload); break;
   case WIRE.out.artState: onArtState(m.payload); break;
   case 'soundCloudPlaylist': onPlaylistResult(m.payload); break;
   case 'soundCloudCover': onScLikeCover(m.payload); break;
   case 'error': if (onLinkError(m.payload && m.payload.code)) break; if (onAppleError(m.payload && m.payload.code)) break; if (!Q && !recentPull()) toast('Banana could not do that. Try again.'); else if (recentPull()) libraryFailed(); break;
  }
 } catch { console.warn('banana bridge: message ' + m.op + ' ignored'); }
 // Any host message means delivery works now: ask again for what has not come yet.
 if (!['library', 'libraryBegin', 'libraryPage'].includes(m.op) && !LIB.got) requestLibrary();
 if (m.op !== 'settings' && !SET.got) requestSettings();
 if (m.op === 'settings' && !SET.checked) { SET.checked = true; setTimeout(() => { if (!appleOn() || UPDATE.state === 'idle') send('requestSettings'); }, PULL_GAP_MS); }
}

/* What Banana for Mac does not do yet. The bridge is the same on both systems and offers all of it there too, so on a Mac the
   page takes these for missing, and hides or locks whatever needs them. A name leaves the list when the Mac app can do it. */
const NOT_ON_MAC = new Set([
 // SoundCloud links
 'addSoundCloudLink', 'soundCloudCover',
 // Add-ons, and what they bring from Spotify and SoundCloud
 'setAddonEnabled', 'installAddon', 'uninstallAddon', 'addonAccount', 'openAddonSignIn', 'checkAddonUpdates', 'providerSearch',
 'providerSearchCatalog', 'providerArtist', 'providerCollection', 'providerArtistTracks', 'providerRelated', 'providerLibrary', 'providerHome',
 'providerLookup',
 // Apple Music's art on the pages of their artists
 'artistLook', 'artistLookMotion',
 // Soloist
 'soloistState', 'soloistPick', 'soloistKey', 'soloistPair', 'soloistCancel', 'soloistRemove', 'setUseSoloist', 'soloistGuideClosed', 'openSoloistPage',
 // The mini player's window, the update check and the theme gallery
 'windowMode', 'checkForUpdate', 'dismissUpdate', 'openReleasePage', 'installUpdate', 'requestThemeGallery', 'installTheme', 'removeTheme'
]);
/* A Mac app without the helper does not send an Apple Music status. */
const APPLE_OPS = new Set([
 'appleSignIn', 'appleSignOut', 'appleRetry', 'appleSearch', 'appleArtist', 'appleArtistPlay', 'appleArtistMotion', 'appleMix',
 'appleStation', 'appleFavorite', 'appleLibraryWrite', 'appleBrowse', 'appleHiResArt', 'appleArtDemand', 'appleArtMiss'
]);
const missingOnMac = op => NOT_ON_MAC.has(op) || (APPLE_OPS.has(op) && !appleOn());
export const hasOp = op => live && typeof window.banana[op] === 'function' && !(isMacPlatform() && missingOnMac(op));
// Host messages reach the page through here only.
export function connectHost() {
 if (hasOp('requestPlaylistGenre') && hasOp('setPlaylistGenre')) useHostPlaylistGenres();
 window.banana.onMessage(onBridge);
 window.addEventListener?.('focus', lookForThemes);
 if (!SAVED || !hasOp('saveListenerData')) return;
 listenerSaver = connectListenerSaver(part => send('saveListenerData', part), state => tellListener(SAVE_PROBLEMS[state]));
 if (recentChoiceUnsaved()) save();
 tellAtStart(START_PROBLEMS[SAVED.state]);
}
