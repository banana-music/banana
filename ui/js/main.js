import {closeNewApplePlaylist, confirmApplePrompt, createApplePlaylist, followOnApple, setFollow} from './appleLibraryWrites.js';
import {unblock} from './dontRecommend.js';
import {moreSpotifyLikes, retrySpotifyLikes, setSpotifyLibrary} from './spotifyLikes.js';
import {retrySpotifyPlaylists} from './spotifyPlaylists.js';
import {isSpotifyId} from './logic/spotify.js';
import {updateAction} from './updates.js';
import {likeCurrentShortcut, newPlaylist, toggleLike} from './actions.js';
import {bindSoloistDialogs, soloistAction} from './soloist.js';
import {addonSignIn, addonSignOut, cancelUninstallAddon, checkAddonUpdates, confirmUninstallAddon, installAddon, lastfmSwitch, openAddonMore, openAddonSignIn, requestProviderArtist, requestProviderArtistTracks, requestProviderCollection, toggleAddon} from './addons.js';
import {batchKeys, initBatch} from './batch.js';
import {initDragDrop, transferRow} from './dragdrop.js';
import {initReorder} from './reorder.js';
import {appleRetry, appleSignIn, appleSignOut} from './apple.js';
import {retryAppleArtist} from './appleArtist.js';
import {setArtistLook} from './artistLook.js';
import {AB, browseAct, browseRowPlay, followScroll, syncShelfNav} from './appleBrowse.js';
import {installHiRes} from './appleHiRes.js';
import {loadWholeCover} from './ui/art.js';
import {installArtRegistry} from './ui/artRegistry.js';
import {genreAction, installGenreTiles} from './views/genreTiles.js';
import {openPlaylistGenre} from './ui/playlistGenre.js';
import {applySettings, initShellZoom, mqDark} from './appearance.js';
import {lookForThemes, openThemesFolder, tellRefusedTheme} from './themes.js';
import {clearArtCache} from './artCache.js';
import {installTheme, openGallery, removeTheme, toggleGallery} from './themeGallery.js';
import {DEMO} from './demo.js';
import {A, L, Sim, connectHost, hasOp, live, persistResume, requestLibrary, requestSettings, send, servesLibrary} from './host.js';
import {homeEditAction, homeEditKeys, initHomeEdit} from './homeEdit.js';
import {initHover} from './hover.js';
import {cleanLibSource, likedRoute, libRoute} from './logic/appleLibrary.js';
import {sortStateOf} from './logic/listTools.js';
import {serviceName} from './logic/playlists.js';
import {initMotion} from './motion.js';
import {tickProgress} from './player/bar.js';
import {autoPlaylistCoverInEditor, cancelPlaylistEditor, confirmDeletePlaylist, movePlaylistTrack, openPlaylistEditor, removePlaylistTrack, savePlaylistEditor, selectPlaylistCoverKind, togglePlaylistFolder, updatePlaylistCoverPreview} from './playlistEditing.js';
import {initSliders} from './player/sliders.js';
import {initShellResize} from './shellResizeApp.js';
import {keyboardFocus} from './player/cover.js';
import {followLyrics} from './player/lyrics.js';
import {lyricSeekMs} from './player/lyricsOffset.js';
import {installNowPlayingExtras} from './player/nowPlayingExtras.js';
import {closeFullscreen, fsOpen, fullscreenKeys, openFullscreen, runNowPlayingAction, toggleFsQueue, toggleFullscreen} from './player/fullscreen.js';
import {enterMini, exitMini, miniActive, miniKeys, miniPinned, setMiniPinned} from './player/mini.js';
import {initListRows} from './listRows.js';
import {rowElement, rowEntry, tableRows} from './logic/rowWindow.js';
import {listFilterKey, listToolsAction, onListFilterEvent, rowTypeAheadKey} from './listActions.js';
import {focusHideOnQueueClear, mountSonicBrand, npNarrow, npShown, onPlayerChange, setPanelOver, toggleCoverInSidebar, toggleNPLyrics, unmountGtaBrand, unmountSonicBrand} from './player/nowplaying.js';
import {P, beginProviderAction, pauseSyncRetries, resumeSyncRetries} from './providers.js';
import {initRadio} from './radio.js';
import {back, focusView, fwd, go, route} from './router.js';
import {isNativeContextTarget, openArtistContextMenu, openContextMenuFor, openLocalPlaylistContextMenu, openScCollectionContextMenu, openSpotifyAlbumMenu} from './rowMenus.js';
import {LIST_KEYS, LIST_PAGE, bindShortcutSheet, closeShortcutSheet, isMacPlatform, isTypingTarget, listTargetIndex, openShortcutSheet, resolveShortcut, shortcutContext} from './shortcuts.js';
import {initSlingshot} from './slingshot.js';
import {moreOf, retryScPlaylists} from './scLibrary.js';
import {playHomeRow, playPage, playPageFrom, queuePage} from './scPlay.js';
import {retrySpotifyPage} from './views/spotify.js';
import {retrySpotifyHome} from './views/spotifyHome.js';
import {addLink, looksLikeSoundCloud, scUserLink} from './soundcloud.js';
import {closeSongInfo, copySongField, openSongInfo, shareSong} from './songInfo.js';
import {openList} from './browse/collections.js';
import {H, Lib, S, album, albumTitle, clearRecent, flushSave, isLocal, loadLibrary, save, song, store, upTotal} from './state.js';
import {$, $$} from './ui/dom.js';
import {icon} from './ui/icons.js';
import {backInMenu, closeMenu, menuReturn, menuStep, openMenu, openSubMenu} from './ui/menu.js';
import {toast, watchDialogs} from './ui/toast.js';
import {initScrollbars} from './ui/scrollbars.js';
import {initAutoTip} from './ui/autoMark.js';
import {initTitleAlign} from './ui/titleAlign.js';
import {hideScHomeOffer, retryScHome, setScHome} from './views/scHome.js';
import {beginViewComposition, endViewComposition, keepingPlaylistName, measureShelves, renderView, watchScale} from './views/index.js';
import {closeSuggest, onSearchInput, renderSourcePill, searchAction, searchKeys, searchOutside, suggestFocus} from './views/search.js';
import {bandEnd, bindSettingsDialog, closeSettings, isSettingsShortcut, nudgeZoom, openSettings, openSettingsAt, rangeSetting, refreshSettings, renderSettings, setSetting, setSettingsTab, settingControl} from './views/settings.js';
import {lineOrderMenu, setDiscordPreviewMode} from './views/integrations.js';
import {ctxFromEl} from './views/shared.js';
import {PLS, applyPlaylistMenuChoice, initPlaylistMotion, playlistMenuItems, renderDemoNote, renderPlSearch, renderPlaylists, watchListEdges} from './views/sidebar.js';
import {answerAppleEqualizer} from './appleEqualizer.js';
// A Settings control that opened a menu is drawn anew when its choice redraws Settings: find the new one by what it is.
function settingsOpenerSel(b) {
 if (!b || !b.closest || !b.closest('#settings')) return null;
 const d = b.dataset;
 return d.drop ? '#settings [data-drop="' + CSS.escape(d.drop) + '"]' : d.act ? '#settings [data-act="' + CSS.escape(d.act) + '"]' + (d.addon ? '[data-addon="' + CSS.escape(d.addon) + '"]' : '') : null;
}
// A choice that opened a question (Disconnect) has put focus on its word, and it stays there.
const pickMovedFocus = () => !!document.activeElement?.closest('#settings .sbody *');

// Banana page entry: wires events and starts the page. Every other module only declares.
AB.onSidebar = renderPlaylists;  // the Apple Music browse layer keeps the sidebar's Apple Music playlist rows current
P.onChange = () => { renderPlaylists(); if (route.name === 'playlist' || route.name === 'liked' || route.name === 'library') renderView({keepFocus: true}); if ($('#settings').open) refreshSettings(); };
P.retryHook = service => { if (hasOp('providerAction')) send('providerAction', {service, action: 'retry', quiet: true}); };
function providerAccountAction(service, action, trusted) {
 if (P.active && P.fixture) { beginProviderAction(service, action); return; }
 if (service === 'apple') {
  if (action === 'disconnect') { appleSignOut(); return; }
  if (action === 'signIn' || action === 'connect') { appleSignIn(trusted); return; }
  if (action === 'retry') { appleRetry(); return; }
 }
 if (!hasOp('providerAction')) { toast((serviceName(service) || 'That service') + ' actions are coming in a later update.'); return; }
 if (!beginProviderAction(service, action)) return;
 send('providerAction', {service, action});
}
/* Clearing Up next is one host command with its own Undo notice; the dialog keeps a stray click from wiping the list. */
function askClearQ() {
 const d = $('#clearQ'), n = upTotal();
 if (!d || !n) return;
 d.innerHTML = '<div class="prompt"><h2 id="clearQTitle">Clear Up next?</h2><p>This removes ' + (n === 1 ? '1 song' : n + ' songs') + '. You can undo it right after.</p><div class="acts"><button class="btn primary" data-clear="cancel">Cancel</button><button class="btn ghost" data-clear="confirm">Clear Up next</button></div></div>';
 if (!d.open) d.showModal();
}
/* ---------- Events ---------- */
let plRename = null;
document.addEventListener('focusin', e => {
 const t = e.target;
 if (!t || t.id !== 'plTitle') return;
 const p = store.playlists.find(x => x.id === t.dataset.id);
 plRename = {id: t.dataset.id, title: p ? p.title : String(t.textContent || ''), cancelled: false};
});
/* Control+click is the right button on a Mac. The press opens the menu, but WebKit still sends a click on the release. That
   click ends here, before anything else can listen to it, so it does not close the menu or play, select or open what is under
   it. Two clicks with Control stay: one from the keyboard, which has no `detail`, and one on the menu, a choice made with the
   key still down. */
const macRightButton = e => e.ctrlKey && isMacPlatform();
let pressedRight = false; // The key may be let go before the button, so the press counts too.
// WebKit sends no pointerdown until the last release reaches the page. A mousedown always comes.
for (const type of ['pointerdown', 'mousedown']) addEventListener(type, e => { pressedRight = macRightButton(e); }, true);
// A native slider moves and a list opens on that press, before any click.
addEventListener('mousedown', e => { if (macRightButton(e) && TEXTLESS_FIELDS.includes(e.target.type)) e.preventDefault(); }, true);
addEventListener('click', e => {
 if (!(pressedRight || macRightButton(e)) || !e.detail) return;
 // The second of two quick clicks lands on the menu that the first one opened: that is no choice.
 if (e.target.closest('#menu') && e.detail < 2) return;
 e.preventDefault();
 e.stopImmediatePropagation();
}, true);
document.addEventListener('click', e => {
 searchOutside(e);
 const mi = e.target.closest('#menu [data-mi]');
 // A greyed-out item stays in the menu and does nothing.
 if (mi && ($('#menu')._items || []).some(it => it && it.id === mi.dataset.mi && it.disabled)) return;
 if (mi && menuStep(mi.dataset.mi)) return;
 if (mi) { const m = $('#menu'), pick = m._onPick; let backTo = menuReturn; const backSel = settingsOpenerSel(backTo); closeMenu(); if (pick) pick(mi.dataset.mi, e.isTrusted); if (backSel && pickMovedFocus()) return; if (backTo && !document.body.contains(backTo) && backSel) backTo = $(backSel); if (backTo && document.body.contains(backTo) && typeof backTo.focus === 'function' && !$('#plEdit').open && !$('#applePl').open && $('#menu').hidden) backTo.focus(); return; }
 if (!e.target.closest('#menu') && !$('#menu').hidden && !e.target.closest('[aria-expanded="true"]')) closeMenu();
 const keepBtn = e.target.closest('[data-keep]');
 if (keepBtn) { const pid = L.prompt; L.prompt = null; $('#keep').close(); if (pid != null) send('resolveKeepQueue', {prompt: pid, choice: keepBtn.dataset.keep}); return; }
 const eqBtn = e.target.closest('[data-apple-eq]');
 if (eqBtn) { answerAppleEqualizer(eqBtn.dataset.appleEq); return; }
 const clrBtn = e.target.closest('[data-clear]');
 if (clrBtn) { const d = $('#clearQ'); if (d && d.open) d.close(); if (clrBtn.dataset.clear === 'confirm') { focusHideOnQueueClear(); A.clear(); } return; }
 const b = e.target.closest('[data-act]'); if (!b || b.disabled) return;
 const act = b.dataset.act, id = b.dataset.id, service = b.dataset.service;
 if (searchAction(act, b)) return;
 if (soloistAction(act, e.isTrusted)) return;
 if (updateAction(act)) return;
 if (listToolsAction(act, b)) return;
 if (genreAction(act, b)) return;
 if (homeEditAction(act, b)) return;
 switch (act) {
  case 'go': { const r = {name: b.dataset.route}; if (id) r.id = id; leaveOverlay(b); go(r); break; }
  case 'appleAlbum': { const s = song(id); if (s && s.appleAlbum) { leaveOverlay(b); openList('albumTracks', s.appleAlbum, albumTitle(s)); } break; }
  // Library source and section controls and Liked songs filters. The sidebar's Apple Music playlist rows are browse
  // controls (appleSidebarOpen, appleSidebarRetry) and fall through to browseAct below.
  case 'libSource': go(libRoute(cleanLibSource(b.dataset.source))); break;
  case 'libSection': if (route.name === 'library' && ['apple', 'soundcloud'].includes(route.source)) go(libRoute(route.source, b.dataset.section)); break;
  case 'likedFilter': go(likedRoute(b.dataset.filter, store.likedAppleList)); break;
  case 'likedList': store.likedAppleList = b.dataset.show === 'library' ? 'library' : 'favorites'; save(); go(likedRoute('apple', store.likedAppleList), {focus: false}); $('#view [data-fk="liked:l:' + store.likedAppleList + '"]')?.focus({preventScroll: true}); break;
  case 'back': back(); break;
  case 'fwd': fwd(); break;
  case 'settings': openSettings(); break;
  case 'showCover': toggleCoverInSidebar(true, {focus: keyboardFocus()}); break;
  case 'hideCover': toggleCoverInSidebar(false, {focus: keyboardFocus()}); break;
  case 'closeSettings': closeSettings(); break;
  case 'unblock': if (unblock(b.dataset.id)) refreshSettings(); break;
  case 'recentAsk':
   store.settings.keepRecent = b.dataset.val === 'yes';
   save();
   renderView({keepFocus: true});
   break;
  case 'clearRecent': {
   const undo = clearRecent();
   refreshSettings();
   toast('Recently played cleared', () => { undo(); refreshSettings(); });
   break;
  }
  // Playing or Paused only switches the Discord preview in Settings; it changes nothing else.
  case 'discordPreview': setDiscordPreviewMode(b.dataset.val); refreshSettings(); break;
  // Line order opens the app's menu under its button, with the current choice checked.
  case 'lineOrderMenu': if (b.getAttribute('aria-expanded') === 'true') { closeMenu(true); break; } lineOrderMenu(b); break;
  case 'shortcutHelp': openShortcutSheet(); break;
  case 'closeShortcuts': closeShortcutSheet(); break;
  case 'setTab': setSettingsTab(b.dataset.tab); renderSettings(true); break;
  case 'zoomOut': if (nudgeZoom(-1)) refreshSettings(); break;
  case 'zoomIn': if (nudgeZoom(1)) refreshSettings(); break;
  case 'like': toggleLike(id); break;
  case 'playSong': A.playSong(id); break;
  case 'playRow': { const tr = b.closest('tr'); A.playSong(tr.dataset.song, ctxFromEl(b), +tr.dataset.i); break; }
  case 'playTop': A.playSong(id, ctxFromEl(b)); break;
  case 'playCtx': case 'shuffleCtx': { const c = ctxFromEl(b); if (c) A.playList(act === 'playCtx' ? (c.playIds || c.ids) : c.ids, 0, c.src, act === 'shuffleCtx'); break; }
  case 'playAlbum': { const a = album(id); if (a) A.playList(a.songIds, 0, {kind: 'album', id, title: a.title}); break; }
  case 'playPlaylist': { const p = Lib.playlists.get(id); if (p) A.playList(p.songIds, 0, {kind: 'playlist', id, title: p.title}); break; }
  case 'follow': { const on = !store.follows.has(id); setFollow(id, on); followOnApple(id, b.dataset.name, on); break; }
  case 'libToggle': {
   if (isLocal()) break;
   const ids = route.name === 'album' ? album(route.id).songIds : Lib.playlists.get(route.id).songIds;
   const all = ids.every(x => store.library.has(x)), before = new Set(store.library);
   ids.forEach(x => all ? store.library.delete(x) : store.library.add(x)); save();
   toast(all ? 'Removed from your library' : 'Added to your library', () => { store.library = before; save(); renderView({keepFocus: true}); });
   renderView({keepFocus: true}); const nb = $('[data-act="libToggle"]'); if (nb) nb.focus(); break;
  }
  case 'rowMore': {
   if (b.getAttribute('aria-expanded') === 'true') { closeMenu(true); break; }
   openContextMenuFor(b, null, {btn: b, returnTo: b});
   break;
  }
  case 'more': {
   if (b.getAttribute('aria-expanded') === 'true') { closeMenu(); break; }
   const kind = b.dataset.kind;
   if (kind === 'album') { const a = album(id); openMenu(b, [{id: 'next', label: 'Play next', icon: icon('next')}, {id: 'artist', label: 'Go to artist', icon: icon('artist')}], {align: 'right', onPick: mi => { if (mi === 'next') A.queueNext(a.songIds); else go({name: 'artist', id: a.artistId}); }}); }
   else openLocalPlaylistContextMenu(id, null, {btn: b, page: true});
   break;
  }
  case 'removeFromPlaylist': {
   const tr = b.closest ? b.closest('tr') : null;
   const playlistId = b.dataset.playlist || (route.name === 'playlist' ? route.id : '');
   const idx = b.dataset.index != null ? +b.dataset.index : (tr ? +tr.dataset.i : -1);
   removePlaylistTrack(playlistId, Number.isInteger(idx) ? idx : -1, id);
   break;
  }
  case 'plEditOpen': if (id) openPlaylistEditor(id); break;
  case 'plEditSave': savePlaylistEditor(); break;
  case 'plEditCancel': cancelPlaylistEditor(); break;
  case 'plDeleteOk': confirmDeletePlaylist(id); break;
  case 'applePlCreate': createApplePlaylist(); break;
  case 'applePlOk': confirmApplePrompt(); break;
  case 'applePlCancel': closeNewApplePlaylist(); break;
  case 'plCoverKind': selectPlaylistCoverKind(b.dataset.kind); break;
  case 'plCoverAuto': autoPlaylistCoverInEditor(); break;
  case 'plToggleFolder': togglePlaylistFolder(b.dataset.folderId); break;
  case 'playlistGenre': openPlaylistGenre(b); break;
  case 'plSearch': PLS.open = !PLS.open; if (!PLS.open) PLS.filter = ''; renderPlSearch(); renderPlaylists(); if (PLS.open) $('#plq').focus(); break;
  case 'plSearchClose': PLS.open = false; PLS.filter = ''; renderPlSearch(); renderPlaylists(); $('#plSearchBtn').focus(); break;
  case 'plSort': if (b.getAttribute('aria-expanded') === 'true') { closeMenu(); break; } openMenu(b, playlistMenuItems(), {align: 'side', onPick: v => { if (applyPlaylistMenuChoice(v) && route.name === 'home') renderView({keepFocus: true}); }}); break;
  case 'plClearService': store.plService = 'all'; save(); renderPlaylists(); if (route.name === 'home') renderView({keepFocus: true}); { const back = $('#plSortBtn'); if (back) back.focus(); } break;
  case 'plToggleGroup': { const group = b.dataset.group; if (!['apple', 'spotify', 'soundcloud', 'banana', 'mixed'].includes(group)) break; store.plCollapsed = {...store.plCollapsed, [group]: !store.plCollapsed[group]}; save(); renderPlaylists(); const again = $('#pllist [data-act="plToggleGroup"][data-group="' + group + '"]'); if (again) again.focus(); break; }
  case 'plConnect': setSettingsTab('accounts'); openSettings(); break;
  case 'plNew': newPlaylist(); break;
  case 'accountDisconnect': providerAccountAction(service, 'disconnect', e.isTrusted); break;
  case 'accountSignIn': providerAccountAction(service, 'signIn', e.isTrusted); break;
  case 'accountRetry': providerAccountAction(service, 'retry', e.isTrusted); break;
  case 'accountConnect': providerAccountAction(service, 'connect', e.isTrusted); break;
  case 'turnOnAddon': if (b?.dataset?.addon) toggleAddon(b.dataset.addon, true); break;
  case 'addonMore': if (b?.dataset?.addon) openAddonMore(b, b.dataset.addon); break;
  case 'checkAddonUpdates': checkAddonUpdates(); break;
  case 'installAddon': if (b?.dataset?.addon) installAddon(b.dataset.addon); break;
  case 'confirmUninstallAddon': if (b?.dataset?.addon) confirmUninstallAddon(b.dataset.addon); break;
  case 'cancelUninstallAddon': cancelUninstallAddon(); break;
  case 'addonSignIn': if (b?.dataset?.addon) addonSignIn(b.dataset.addon, e.isTrusted); break;
  case 'addonSignOut': if (b?.dataset?.addon) addonSignOut(b.dataset.addon); break;
  case 'addonOpenSignIn': if (b?.dataset?.addon) openAddonSignIn(b.dataset.addon, e.isTrusted); break;
  case 'lastfmSwitch': lastfmSwitch(e.isTrusted); break;
  case 'toggle': A.toggle(); break;
  case 'next': A.next(); break;
  case 'prev': A.prev(); break;
  case 'shuffle': A.shuffle(); break;
  case 'repeat': A.repeat(); break;
  case 'mute': toggleMute(); break;
  case 'toggleNP': showPanel(!npShown()); break;
  // Full-screen Now playing and the mini player (player/fullscreen.js, player/mini.js).
  case 'openFS': openFullscreen({from: b}); break;
  case 'closeFS': closeFullscreen(); break;
  case 'fsQueue': toggleFsQueue(); break;
  case 'fsAction': runNowPlayingAction(id, b); break;
  case 'openMini': enterMini(); break;
  case 'closeMini': exitMini(); break;
  case 'miniPin': setMiniPinned(!miniPinned()); break;
  case 'songInfo': openSongInfo(id || (S.cur && S.cur.song)); break;
  case 'closeInfo': closeSongInfo(); break;
  case 'copyInfo': case 'copyTitle': case 'copyArtistTitle': case 'copyPath': copySongField(id || (S.cur && S.cur.song), act); break;
  case 'share': shareSong(id || (S.cur && S.cur.song)); break;
  case 'lyrics': toggleNPLyrics(); break;
  // A clicked line moves the song to where it starts, as moved by the song's lyrics timing.
  case 'lyricSeek': if (S.cur) { A.seek(lyricSeekMs(+b.dataset.ms)); followLyrics(); } break;
  case 'jump': A.jump(+b.dataset.key); break;
  case 'removeQ': A.remove(+b.dataset.key); break;
  case 'clearQ': askClearQ(); break;
  case 'skipU': A.skipUnavailable(+b.dataset.key); break;
  case 'retryU': A.retry(+b.dataset.key); break;
  case 'skipCur': if (S.cur && S.cur.unavailable && S.canNext) A.next(); break;
  case 'addFolder': if (hasOp('addFolder')) send('addFolder'); break;
  case 'openThemesFolder': openThemesFolder(); break;
  case 'themeGallery': toggleGallery(); break;
  case 'retryThemeGallery': openGallery(); break;
  case 'installTheme': installTheme(b.dataset.gid); break;
  case 'removeTheme': removeTheme(b.dataset.gid); break;
  // The question names the folder by its path too: when the list changed while it was open, nothing is removed.
  case 'removeFolder': { const i = +b.dataset.index; if (hasOp('removeFolder') && Number.isInteger(i) && i >= 0 && i < 16 && H.settings?.folders?.[i] === b.dataset.path) send('removeFolder', {index: i}); break; }
  case 'rescan': if (hasOp('rescan')) send('rescan'); break;
  case 'clearArtCache': clearArtCache(); break;
  case 'scAdd': addLink($('#q').value); break;
  // Sign in is sent only for a click the user made: e.isTrusted is false for any script-made event.
  case 'appleRetry': appleRetry(); break;
  case 'appleArtistRetry': retryAppleArtist(id); if (route.name === 'appleArtist') renderView({keepFocus: true}); break;
  case 'scArtistRetry': if (id) { requestProviderArtist('soundcloud', id, true); if (route.name === 'scArtist') renderView({keepFocus: true}); } break;
  case 'scArtistSongs': if (id && requestProviderArtistTracks('soundcloud', id)) renderView({keepFocus: true}); break;
  case 'scLibMore': if (moreOf(b.dataset.list)) renderView({keepFocus: true}); break;
  case 'scSidebarRetry': retryScPlaylists(); break;
  case 'spSidebarRetry': retrySpotifyPlaylists(); break;
  case 'spotifyPlaylistSongs': if (isSpotifyId(id) && requestProviderArtistTracks('spotify', 'spotify:playlist:' + id)) renderView({keepFocus: true}); break;
  case 'scCollectionRetry': if (id) { requestProviderCollection('soundcloud', id, true); if (route.name === 'scCollection') renderView({keepFocus: true}); } break;
  case 'scArtistMore': {
   const ref = scUserLink(id);
   if (ref) openArtistContextMenu({kind: 'artist', source: 'soundcloud', name: b.dataset.name || 'SoundCloud artist', ref, anchor: b}, null, {btn: b});
   break;
  }
  case 'scCollectionMore': openScCollectionContextMenu(b, id, b.dataset.artistRef || ''); break;
  case 'spotifyRetry': retrySpotifyPage(b.dataset.kind, id); renderView({keepFocus: true}); break;
  case 'spotifyAlbumMore': openSpotifyAlbumMenu(b, id); break;
  case 'scBrowsePlay': playPageFrom(b.dataset.kind, id, b.dataset.link, b.dataset.top === '1', +b.dataset.place || 0); break;
  case 'scHomePlay': playHomeRow(b.dataset.row, b.dataset.link); break;
  case 'scRun': playPage(b.dataset.kind, id, b.dataset.shuffle === '1'); break;
  case 'scBrowseQueue': queuePage(id); break;
  case 'appleSettings': setSettingsTab('accounts'); openSettings(); break;
  case 'librarySettings': openSettingsAt('library'); break;
  case 'focusSearch': focusSearchBox(); break;
  case 'spotifyLikesMore': if (moreSpotifyLikes()) renderView({keepFocus: true}); break;
  case 'spotifyLikesRetry': if (retrySpotifyLikes()) renderView({keepFocus: true}); break;
  case 'showSpotifyLibrary': setSpotifyLibrary(true); break;
  // The question goes with the answer, so the keyboard moves on to the page's heading.
  case 'artistLookYes': case 'artistLookNo': setArtistLook(act === 'artistLookYes'); focusView(); break;
  case 'scHomeShow': setScHome(true); break;
  case 'scHomeHide': hideScHomeOffer(); break;
  case 'scHomeRetry': retryScHome(); break;
  case 'spotifyHomeRetry': retrySpotifyHome(); break;
  case 'toastUndo': { const t = $('#toast'); const u = t._undo; t.hidden = true; if (u) u(); break; }
  // Apple Music Home and list controls (appleBrowse.js).
  default: browseAct(act, b);
 }
});
document.addEventListener('click', e => {
 const setEl = e.target.closest('[data-set]');
 if (!setEl || e.target.closest('[data-act]')) return;
 settingControl(setEl);
 if (setEl.dataset.set === 'autoplay') onPlayerChange({repaintOnly: true});
 // Merged search results change which version they play and the order of their logos at once.
 if (setEl.dataset.set === 'playFrom' && route.name === 'search') renderView({keepFocus: true});
});
/* A name link in the mini player or Song info covers the page it opens, so that cover goes first. */
function leaveOverlay(el) {
 if (el.closest?.('#mini')) exitMini();
 else if (el.closest?.('#songInfo')) closeSongInfo();
}
document.addEventListener('dblclick', e => {
 if (e.ctrlKey || e.metaKey || e.shiftKey) return;
 const tr = e.target.closest('.tt tbody tr'); if (!tr || tr.dataset.unavailable === 'true' || e.target.closest('button')) return;
 if (browseRowPlay(tr)) return;
 A.playSong(tr.dataset.song, ctxFromEl(tr), +tr.dataset.i);
});
/* Control+Return is the menu key of a Mac. macOS turns it into a contextmenu event at the bottom left corner of what has focus,
   and a row with round corners is not under that point. With that shortcut off in System Settings, the key itself comes here. */
const macMenuKey = e => e.key === 'Enter' && macRightButton(e) && !e.metaKey && !e.altKey && !e.shiftKey;
function macMenuTarget(e) {
 const t = isMacPlatform() && document.activeElement, r = t?.getBoundingClientRect?.();
 return r && Math.abs(e.clientX - r.left) < 1 && Math.abs(e.clientY - r.bottom) <= 1 ? t : null;
}
const openMenuFromKey = t => {
 const r = typeof t.getBoundingClientRect === 'function' ? t.getBoundingClientRect() : {left: 0, bottom: 0};
 // On a Mac the menu stays in the window when what has focus was scrolled out of it.
 return openContextMenuFor(t, {x: r.left + 24, y: isMacPlatform() ? Math.max(8, Math.min(r.bottom, innerHeight)) : r.bottom}, {returnTo: t});
};
/* The browser's native menu stays where text is typed, for copy and paste. Anywhere else, sliders and lists too, it offers
   Reload on a Mac. */
const TEXTLESS_FIELDS = ['range', 'color', 'select-one'];
document.addEventListener('contextmenu', e => {
 const focused = macMenuTarget(e), t = focused || e.target;
 if (!isNativeContextTarget(t) || TEXTLESS_FIELDS.includes(t.type)) e.preventDefault();
 // A press on the menu with Control still down on a Mac is a choice, so the menu waits for its click. Its key held down is none.
 if ((focused || macRightButton(e)) && t.closest('#menu')) return;
 // Song and playlist rows open a working options menu at the pointer; an empty area just closes any custom menu.
 if (!(focused ? openMenuFromKey(t) : openContextMenuFor(t, {x: e.clientX, y: e.clientY}))) closeMenu();
});
document.addEventListener('input', e => {
 const t = e.target;
 if (t.dataset && typeof t.dataset.listFilter === 'string') { onListFilterEvent(e); return; }
 if (t.id === 'q') { onSearchInput(t.value); return; }
 if (t.id === 'plq') { PLS.filter = t.value; renderPlaylists(); return; }
 if (t.matches && t.matches('input[data-plcover-color]')) { updatePlaylistCoverPreview(); return; }
 if (t.matches('input[type=range][data-set]')) { rangeSetting(t); return; }
});
document.addEventListener('compositionstart', e => beginViewComposition(e.target));
document.addEventListener('compositionend', e => {
 const t = e.target;
 endViewComposition(t);
 if (t && t.dataset && typeof t.dataset.listFilter === 'string') onListFilterEvent(e);
});
document.addEventListener('change', e => {
 const t = e.target;
 if (t.matches('select[data-set]')) setSetting(t.dataset.set, t.value);
 // A band slider that is let go sends its last value and lets the window follow the host again.
 if (t.matches('input[type=range][data-band]')) bandEnd();
});
// A band slider that is dragged away and back fires no change event, and the pointer can be let go off the slider.
for (const type of ['pointerup', 'pointercancel']) document.addEventListener(type, () => bandEnd(), true);
document.addEventListener('focusout', e => {
 const t = e.target;
 if (t.id === 'plTitle' && !keepingPlaylistName()) {
  const p = store.playlists.find(x => x.id === t.dataset.id);
  if (plRename && plRename.id === t.dataset.id && plRename.cancelled) {
   // Escape cancelled the rename: restore the old title and never save the edited text.
   if (p) t.textContent = p.title;
   plRename = null;
  } else {
   const v = t.textContent.replace(/\s+/g, ' ').trim().slice(0, 100);
   if (p && v && v !== p.title) { p.title = v; save(); loadLibrary(Lib.data); renderPlaylists(); } else if (p) t.textContent = p.title;
   plRename = null;
  }
 }
});
function focusSearchBox() {
 const q = $('#q'); if (!q) return;
 q.focus(); if (typeof q.select === 'function') q.select();
}
function focusPlaylistFind() {
 if (!PLS.open) { PLS.open = true; renderPlSearch(); renderPlaylists(); }
 const q = $('#plq'); if (!q) return;
 q.focus(); if (typeof q.select === 'function') q.select();
}
function toggleMute() { A.volume(S.muted && !S.volume ? 70 : S.volume, !S.muted); }
/* The arrow, Alt+Shift+R and the way to Up next. A wide window saves the choice. A narrow one opens the panel over the page
   for now; opening it there also turns the panel on, and closing it leaves the saved choice alone. */
function showPanel(on) {
 if (!npNarrow()) { setSetting('showNowPlaying', on); return; }
 if (on && store.settings.showNowPlaying === false) setSetting('showNowPlaying', true);
 setPanelOver(on);
}
function runShortcut(action, target) {
 switch (action) {
  case 'search': focusSearchBox(); return true;
  case 'find':
   if (target && typeof target.closest === 'function' && target.closest('.side')) focusPlaylistFind(); else focusSearchBox();
   return true;
  case 'help': openShortcutSheet(); return true;
  case 'playPause': A.toggle(); return true;
  case 'next': A.next(); return true;
  case 'prev': A.prev(); return true;
  case 'mute': toggleMute(); return true;
  case 'shuffle': A.shuffle(); return true;
  case 'repeat': A.repeat(); return true;
  case 'like': likeCurrentShortcut(); return true;
  case 'fullscreen': toggleFullscreen({from: target}); return true;
  case 'back': back(); return true;
  case 'fwd': fwd(); return true;
  case 'togglePanel': showPanel(!npShown()); return true;
  case 'focusQueue': {
   if (!npShown()) showPanel(true);
   toggleNPLyrics(false);
   const first = $('#np .uprow .upbtn');
   // The panel may still be sliding in from past the window's edge: focus without scrolling the page sideways to it.
   if (npShown() && first) { first.focus({preventScroll: true}); return true; }
   $('#np .uplist')?.focus({preventScroll: true});
   return true;
  }
 }
 return false;
}
const BEHIND_ACTIONS = new Set(['search', 'find', 'back', 'fwd', 'togglePanel', 'focusQueue']);
function moveRowFocus(rows, current, key) {
 const n = listTargetIndex(rows.indexOf(current), rows.length, key, LIST_PAGE);
 if (n < 0) return false;
 const row = rowElement(rows[n]), target = row && typeof row.querySelector === 'function' ? row.querySelector('.upbtn') || row : row;
 if (target && typeof target.focus === 'function') target.focus();
 return true;
}
document.addEventListener('keydown', e => {
 if (searchKeys(e)) return;
 const t = e.target, settingsOpen = $('#settings').open, shortcutsOpen = $('#shortcuts').open;
 if (listFilterKey(e, t)) return;
 if (e.key === 'Escape') {
  if (shortcutsOpen) { e.preventDefault(); closeShortcutSheet(); return; }
  if (!$('#menu').hidden) { e.preventDefault(); if (!backInMenu()) closeMenu(true); return; }
  // A modal dialog (Song info, Settings, a prompt) owns Esc: it closes itself, the view behind it stays.
  if (!document.querySelector('dialog[open]') && (batchKeys(e) || fullscreenKeys(e) || miniKeys(e))) return;
  if (t.id === 'q' && t.value) { e.preventDefault(); t.value = ''; onSearchInput(''); return; }
  if (t.id === 'plq') { e.preventDefault(); PLS.open = false; PLS.filter = ''; renderPlSearch(); renderPlaylists(); $('#plSearchBtn').focus(); return; }
  if (t.id === 'plTitle') {
   e.preventDefault();
   const p = store.playlists.find(x => x.id === t.dataset.id);
   const oldTitle = plRename && plRename.id === t.dataset.id ? plRename.title : (p ? p.title : String(t.textContent || ''));
   if (!plRename) plRename = {id: t.dataset.id, title: oldTitle, cancelled: false};
   plRename.cancelled = true;
   t.textContent = p ? p.title : oldTitle;
   t.blur();
   return;
  }
  if (!document.querySelector('dialog[open]') && homeEditKeys(e)) return;
  // The panel lies over the page only in a narrow window, and Esc puts it away.
  if (!document.querySelector('dialog[open]') && npNarrow() && npShown()) { e.preventDefault(); showPanel(false); return; }
 }
 if (!$('#menu').hidden && ['ArrowDown', 'ArrowUp', 'Home', 'End', 'Tab'].includes(e.key)) {
  const items = $$('#menu [data-mi]'); const i = items.indexOf(document.activeElement);
  if (e.key === 'Tab') { closeMenu(true); return; }
  e.preventDefault(); const n = e.key === 'Home' ? 0 : e.key === 'End' ? items.length - 1 : (i + (e.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length; items[n].focus(); return;
 }
 if (!$('#menu').hidden && (e.key === 'ArrowRight' || e.key === 'ArrowLeft')) {
  const on = document.activeElement;
  if (e.key === 'ArrowLeft' ? backInMenu() : on && on.dataset && openSubMenu(on.dataset.mi)) e.preventDefault();
  return;
 }
 if (!$('#menu').hidden && (e.key === 'Enter' || e.key === ' ') && !macMenuKey(e)) {
  const cur = document.activeElement;
  if (cur && typeof cur.closest === 'function' && cur.closest('#menu [data-mi]')) { e.preventDefault(); if (typeof cur.click === 'function') cur.click(); return; }
 }
 if (!$('#menu').hidden) return;
 if (t.id === 'plTitle' && e.key === 'Enter') { e.preventDefault(); t.blur(); return; }
 if (t.id === 'q' && e.key === 'Enter' && looksLikeSoundCloud(t.value)) { e.preventDefault(); addLink(t.value); return; }
 const rg = t.closest && t.closest('[role=radiogroup],[role=tablist]');
 if (rg && ['ArrowDown', 'ArrowUp', 'ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(e.key)) {
  const items = $$('[role=radio]:not(:disabled),[role=tab]', rg); const i = items.indexOf(t); if (i < 0) return;
  e.preventDefault(); const dir = e.key === 'ArrowDown' || e.key === 'ArrowRight' ? 1 : -1;
  const n = e.key === 'Home' ? 0 : e.key === 'End' ? items.length - 1 : (i + dir + items.length) % items.length; items[n].focus(); items[n].click(); return;
 }
 if (shortcutsOpen) return;
 if (isSettingsShortcut(e)) { e.preventDefault(); settingsOpen ? closeSettings() : openSettings(); return; }
 if (settingsOpen || $('#keep').open || $('#songInfo').open || $('#clearQ').open || $('#plEdit').open || $('#applePl').open || $('#appleEq').open || $('#soloist').open || $('#soloistOff').open) return;
 if (batchKeys(e)) return;
 // Fallback for the local playlist Alt+Arrow move. In the page, reorder.js handles and stops these keys first (including
 // moving a multi-selection together); this keeps the direct document-level path working and never blocks provider rows.
 if (t.matches && t.matches('.tt tbody tr') && e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown') && route.name === 'playlist' && store.playlists.some(p => p.id === route.id) && !sortStateOf(store.listSort, 'playlist:' + route.id).key) {
  e.preventDefault();
  const raw = t.dataset && t.dataset.playlistIndex !== undefined ? t.dataset.playlistIndex : t.dataset.i;
  const idx = Number(raw);
  if (Number.isInteger(idx)) movePlaylistTrack(route.id, idx, idx + (e.key === 'ArrowUp' ? -1 : 1));
  return;
 }
 if (t.matches && t.matches('.tt tbody tr') && e.key === 'Enter' && !macMenuKey(e)) { if (t.dataset.unavailable === 'true') return; e.preventDefault(); if (!browseRowPlay(t)) A.playSong(t.dataset.song, ctxFromEl(t), +t.dataset.i); return; }
 if (t.matches && t.matches('.tt tbody tr') && LIST_KEYS.includes(e.key) && !e.ctrlKey && !e.metaKey && !e.altKey) {
  const rows = tableRows(t.closest('.tt'));
  if (moveRowFocus(rows, rowEntry(t), e.key)) { e.preventDefault(); return; }
 }
 const upRow = t.closest && t.closest('.uprow');
 if (upRow && LIST_KEYS.includes(e.key) && !e.ctrlKey && !e.metaKey && !e.altKey) {
  const rows = $$('.uprow', upRow.parentElement);
  if (moveRowFocus(rows, upRow, e.key)) { e.preventDefault(); return; }
 }
 if (e.key === 'ContextMenu' || (e.shiftKey && e.key === 'F10') || macMenuKey(e)) {
  if (!t || isNativeContextTarget(t)) return;
  if (openMenuFromKey(t)) { e.preventDefault(); return; }
 }
 if (isTypingTarget(t)) return;
 // Slider keys ([role=slider] for seek and volume) are left to player/sliders.js; shortcuts.js decides app chords.
 // Resolve those app-wide shortcuts (M, L, ?, / and chords) before track-row type-ahead so they work on a focused row;
 // ordinary printable keys still fall through to type-ahead when no shortcut claims them.
 const action = resolveShortcut(e, shortcutContext(t, {dialogOpen: !!document.querySelector('dialog[open]'), menuOpen: !$('#menu').hidden}));
 if (action) {
  // While full screen or the mini player is up, the page behind is inert or hidden: keys that would search, navigate or move focus there do nothing.
  if (BEHIND_ACTIONS.has(action) && (fsOpen() || miniActive())) { e.preventDefault(); return; }
  if (runShortcut(action, t)) e.preventDefault();
  return;
 }
 if (rowTypeAheadKey(t, e)) return;
});
document.addEventListener('mouseup', e => {
 if (e.button !== 3 && e.button !== 4) return;
 e.preventDefault();
 // Like Back and Forward on the keyboard, these leave the page alone while a dialog, full screen or the mini player covers it.
 if (document.querySelector('dialog[open]') || fsOpen() || miniActive()) return;
 if (e.button === 3) back(); else fwd();
});
bindSettingsDialog();
bindSoloistDialogs();
bindShortcutSheet();
initSliders();
watchDialogs();
$('#appleEq').addEventListener('close', () => answerAppleEqualizer('off'));
$('#keep').addEventListener('close', () => { if (L.prompt != null) { const pid = L.prompt; L.prompt = null; send('resolveKeepQueue', {prompt: pid, choice: 'cancel'}); } });
watchListEdges();
// Drag to reorder and Alt+Arrow on the playlist rows (Custom order). The Home page's feature playlist follows the order.
initPlaylistMotion(() => { if (route.name === 'home') renderView({keepFocus: true}); });
// The same for the places and rows in Edit mode on Home (homeEdit.js).
initHomeEdit();
// Multi-select and its count bar (batch.js), drag to reorder Up next and a local playlist's tracks (reorder.js), and dragging
// songs onto playlists and the queue (dragdrop.js).
// initReorder first: its click guard (no click after a real drag) must run before the selection's click handler.
initReorder(transferRow);
initBatch();
initDragDrop();
$('#main').addEventListener('scroll', followScroll, {passive: true});
$('#main').addEventListener('scroll', () => { $('#topbar').classList.toggle('stuck', $('#main').scrollTop > 8); closeMenu(); }, {passive: true});
// Scroll does not bubble: a capture listener keeps each Home shelf's arrows in step with where its row has been scrolled.
$('#main').addEventListener('scroll', e => { if (e.target.classList && e.target.classList.contains('hs')) syncShelfNav(e.target); }, {capture: true, passive: true});
new ResizeObserver(measureShelves).observe($('#main'));
watchScale();
mqDark.addEventListener('change', applySettings);
initMotion();
initTitleAlign($('#view'));
initSlingshot();
initHover();
initScrollbars();
initAutoTip();
initShellResize();
initShellZoom();
installHiRes(document);
installArtRegistry(document);
for (const press of ['pointerdown', 'keydown']) document.addEventListener(press, loadWholeCover, {capture: true, passive: true});
installGenreTiles(document);
// A reload or close inside the 150 ms save window would drop the last change: write it first.
addEventListener('pagehide', flushSave);
addEventListener('pagehide', pauseSyncRetries);
addEventListener('pagehide', unmountSonicBrand);
addEventListener('pagehide', unmountGtaBrand);
addEventListener('pageshow', e => { if (e.persisted) mountSonicBrand(); });
addEventListener('pageshow', resumeSyncRetries);
document.addEventListener('visibilitychange', () => { if (document.visibilityState === 'hidden') { flushSave(); pauseSyncRetries(); } else resumeSyncRetries(); });

/* ---------- Start ---------- */
try {
$('#plSearchBtn').innerHTML = icon('search'); $('#plSortBtn').innerHTML = '<span class="sorticon">' + icon('sort') + '</span>'; $('#plNewBtn').innerHTML = icon('plus');
$('#plSearchIcon').outerHTML = icon('search'); $('#plSearchClose').innerHTML = icon('x', 2);
$('#settingsBtn').innerHTML = icon('settings', 2);
$('#shortcutHelpBtn').innerHTML = icon('help', 2);
$('#back').innerHTML = icon('left', 2); $('#fwd').innerHTML = icon('right', 2);
$('#q').addEventListener('focus', () => { if (!$('#q').value && route.name !== 'search') onSearchInput(''); suggestFocus(); });
// A suggestion is picked with the pointer without taking the keyboard away from the field.
$('#qSuggest').addEventListener('mousedown', e => e.preventDefault());
$('#q').addEventListener('blur', e => { if (!e.relatedTarget || typeof e.relatedTarget.closest !== 'function' || !e.relatedTarget.closest('.search')) closeSuggest(); });
$('#searchIcon').outerHTML = icon('search');
renderSourcePill();
// A desktop host sends the library, demo or real, so the made-up one is only for a page that has no host to ask.
loadLibrary(servesLibrary ? {loading: true, local: true, artists: [], albums: [], songs: [], playlists: []} : DEMO);
renderDemoNote();
renderPlSearch();
if (!live && store.settings.resume && store.resume && song(store.resume.song)) {
 S.cur = Sim.entry(store.resume.song); S.posMs = Math.min(+store.resume.posMs || 0, song(store.resume.song).durationMs || 0); S.up = (store.resume.up || []).filter(id => song(id)).map(id => Sim.entry(id)); S.canNext = S.up.length > 0;
}
applySettings();
// Before the host is asked for anything, so that a problem with the listener's own data is said last and stays.
tellRefusedTheme();
initListRows();
if (live) connectHost();
renderView({keepFocus: true});
mountSonicBrand();
initRadio({repaint: () => onPlayerChange({repaintOnly: true})});
installNowPlayingExtras();
// A sleep timer that an earlier version left running is forgotten.
try { localStorage.removeItem('banana.sleepTimer.v1'); } catch { /* storage blocked */ }
onPlayerChange();
if (live) {
 // Hosts that serve a library answer with "library" or a paged library, and settings with "settings";
 // older hosts lack the ops, and the page keeps its embedded demo and locked settings.
 requestLibrary(); requestSettings();
 // The desktop answers once the page has loaded, so the page waits for that before it asks again.
 window.addEventListener?.('load', () => [500, 1500].forEach(ms => setTimeout(() => { requestLibrary(); requestSettings(); }, ms)));
 // The first list is from Banana's own start. A page that is built again later may have missed a change.
 setTimeout(lookForThemes, 1500);
}
setInterval(() => { if (S.playing) tickProgress(); }, 250);
setInterval(() => { if (!live && S.playing) persistResume(); }, 5000);
} finally {
 // The shell stays hidden until now (layout.css), so the first painted frame is the built page.
 document.documentElement.classList.add('ready');
}
