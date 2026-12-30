// Player controller: maps host commands onto a MusicKit instance and MusicKit events onto host events.
// UMD so the same file runs in the player page (classic script, global BananaController) and in node tests with a fake MusicKit.
//
// Secret rules, enforced by test/static.test.js:
//  - the developer token is read once, handed to MusicKit.configure, and never stored in this module;
//  - the music user token is never read, stored or sent. This file must not touch it.
(function (root, factory) {
  if (typeof module === 'object' && module.exports) module.exports = factory();
  else root.BananaController = factory();
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  // MusicKit.PlaybackStates numeric values. Verify against the live MusicKit in P1.
  var PLAYBACK = { 0: 'idle', 1: 'loading', 2: 'playing', 3: 'paused', 4: 'stopped', 5: 'ended', 6: 'seeking', 8: 'waiting', 9: 'stalled', 10: 'completed' };
  var TIME_EVENT_MS = 250;

  function num(v, fallback) {
    return typeof v === 'number' && isFinite(v) ? v : fallback;
  }

  function text(v) {
    return typeof v === 'string' ? v : '';
  }

  function mapItem(item) {
    var a = (item && item.attributes) || item || {};
    var art = a.artwork && typeof a.artwork.url === 'string' ? a.artwork.url : null;
    if (art) art = art.replace('{w}', '300').replace('{h}', '300').replace('{f}', 'jpg');
    return {
      id: text(item && item.id),
      title: text(a.name || a.title),
      artist: text(a.artistName),
      album: text(a.albumName),
      durationMs: Math.max(0, Math.round(num(a.durationInMillis, 0))),
      artworkUrl: art,
    };
  }

  function safeMessage(e) {
    // Keep the host's failure categories without forwarding arbitrary SDK text.
    var m = typeof e === 'string' ? e : e && typeof e.message === 'string' ? e.message : '';
    if (/subscription/i.test(m)) return 'subscription';
    if (/authoriz|unauthenticated|not signed in/i.test(m)) return 'authorization';
    if (/restrict|explicit|parental/i.test(m)) return 'restricted';
    if (/network|connection|offline|timed out|timeout/i.test(m)) return 'network';
    // Only a sentence about the listener's country: other errors speak of regions and storefronts too.
    if (/not available in (?:your|this|the) (?:country|region|storefront|territory)/i.test(m)) return 'storefront';
    var names = [
      'AbortError', 'NotAllowedError', 'NotSupportedError', 'SecurityError', 'InvalidStateError', 'TypeError', 'MediaError',
      'MKError', 'NetworkError', 'OperationError', 'QuotaExceededError', 'NotReadableError', 'EncodingError', 'UnknownError',
    ];
    var name = e && e.name;
    return names.includes(name) ? name : 'unknown';
  }

  // MusicKit's own reason code of an error (MKError.errorCode / reason, for example CONTENT_RESTRICTED), when it has one
  // of the closed upper-case form. Nothing else of the error object is read.
  function errorReason(e) {
    var r = e && (typeof e.errorCode === 'string' ? e.errorCode : typeof e.reason === 'string' ? e.reason : '');
    return typeof r === 'string' && /^[A-Z][A-Z0-9_]{1,47}$/.test(r) ? r : '';
  }

  // A playback failure for the host: MusicKit's reason first, so the host classifies the code rather than guessing from
  // free text, then the message. A CONTENT_RESTRICTED also says whether MusicKit's web restrictions flag is still on for
  // this sign in (restrictedEnabled). Only a boolean is read; no token or account data.
  function playbackMessage(e, music) {
    var reason = errorReason(e);
    var text = safeMessage(e);
    var out = reason && text.indexOf(reason) !== 0 ? reason + ': ' + text : text;
    if (reason === 'CONTENT_RESTRICTED' && music) {
      var flag = null;
      try {
        flag = music.restrictedEnabled;
      } catch (_) {
        flag = null;
      }
      var note = flag === true ? ' [web restrictions flag on]' : flag === false ? ' [web restrictions flag off]' : '';
      out = out.slice(0, 200 - note.length) + note;
    }
    return out.slice(0, 200);
  }

  // UTF-8 size of the event as the page sends it. A value that cannot be serialised counts as too large.
  function eventBytes(op, payload, replyTo) {
    var json;
    try {
      json = JSON.stringify({ op: op, payload: payload, replyTo: replyTo });
    } catch (_) {
      return Infinity;
    }
    if (typeof json !== 'string') return Infinity;
    return typeof TextEncoder === 'function' ? new TextEncoder().encode(json).length : json.length * 3;
  }

  // Closed Home/Library reads. This mirrors lib/protocol.js so the page refuses an unexpected shape even when a command
  // is passed in without the host-side parser. The helper itself builds the path and query from validated fields.
  var BROWSE_MAX_OFFSET = 1000000000;
  var BROWSE_SPECS = {
    recommendations: { keys: ['shape', 'limit', 'offset', 'language'], maxLimit: 2, defaultLimit: 2 },
    recommendationContents: { keys: ['shape', 'id', 'limit', 'offset', 'language'], id: true, maxLimit: 10, defaultLimit: 10 },
    recentPlayed: { keys: ['shape', 'limit', 'offset', 'language'], maxLimit: 10, defaultLimit: 10 },
    recentTracks: { keys: ['shape', 'limit', 'offset', 'language'], maxLimit: 30, defaultLimit: 10 },
    heavyRotation: { keys: ['shape', 'limit', 'offset', 'language'], maxLimit: 8, defaultLimit: 8 },
    recentlyAdded: { keys: ['shape', 'limit', 'offset', 'language'], maxLimit: 25, defaultLimit: 25 },
    librarySongs: { keys: ['shape', 'limit', 'offset', 'language'], maxLimit: 25, defaultLimit: 25 },
    libraryAlbums: { keys: ['shape', 'limit', 'offset', 'language'], maxLimit: 25, defaultLimit: 25 },
    libraryArtists: { keys: ['shape', 'limit', 'offset', 'language'], maxLimit: 25, defaultLimit: 25 },
    libraryPlaylists: { keys: ['shape', 'limit', 'offset', 'language'], maxLimit: 25, defaultLimit: 25 },
    libraryPlaylistTracks: { keys: ['shape', 'id', 'limit', 'offset', 'language'], id: true, maxLimit: 100, defaultLimit: 25 },
    libraryAlbumTracks: { keys: ['shape', 'id', 'limit', 'offset', 'language'], id: true, maxLimit: 100, defaultLimit: 25 },
    libraryArtistAlbums: { keys: ['shape', 'id', 'limit', 'offset', 'language'], id: true, maxLimit: 100, defaultLimit: 25 },
    catalogAlbumTracks: { keys: ['shape', 'storefront', 'id', 'limit', 'offset', 'language'], id: true, storefront: true, maxLimit: 100, defaultLimit: 25 },
    catalogArtistAlbums: { keys: ['shape', 'storefront', 'id', 'limit', 'offset', 'language'], id: true, storefront: true, maxLimit: 100, defaultLimit: 25 },
    catalogPlaylistTracks: { keys: ['shape', 'storefront', 'id', 'limit', 'offset', 'language'], id: true, storefront: true, maxLimit: 100, defaultLimit: 25 },
    favoriteTracks: { keys: ['shape', 'limit', 'offset', 'language'], maxLimit: 100, defaultLimit: 25 },
    genres: { keys: ['shape', 'storefront', 'limit', 'offset', 'language'], storefront: true, maxLimit: 20, defaultLimit: 20 },
    charts: { keys: ['shape', 'storefront', 'genre', 'limit', 'offset', 'language'], storefront: true, maxLimit: 200, defaultLimit: 10 },
  };

  function browseIdValid(v) {
    return typeof v === 'string' && v.length >= 1 && v.length <= 128 && v.indexOf('..') === -1 &&
      /^[A-Za-z0-9._-]+$/.test(v) && /[A-Za-z0-9]/.test(v);
  }

  function browseLanguageValid(v) {
    return typeof v === 'string' && v.length <= 35 && /^[a-z]{2,3}(?:-[A-Za-z0-9]{1,8})*$/.test(v);
  }

  function browseCall(p) {
    if (!p || typeof p !== 'object' || Array.isArray(p) || typeof p.shape !== 'string') return null;
    if (!Object.prototype.hasOwnProperty.call(BROWSE_SPECS, p.shape)) return null;
    var shape = p.shape;
    var spec = BROWSE_SPECS[shape];
    var keys = Object.keys(p);
    for (var i = 0; i < keys.length; i += 1) {
      if (spec.keys.indexOf(keys[i]) === -1) return null;
    }
    if (spec.id && !browseIdValid(p.id)) return null;
    if (spec.storefront && !(typeof p.storefront === 'string' && /^[a-z]{2}$/.test(p.storefront))) return null;
    if (shape === 'charts' && p.genre !== undefined && !browseIdValid(p.genre)) return null;
    var limit = p.limit === undefined ? spec.defaultLimit : p.limit;
    if (!Number.isInteger(limit) || limit < 1 || limit > spec.maxLimit) return null;
    var offset = p.offset === undefined ? 0 : p.offset;
    if (!Number.isInteger(offset) || offset < 0 || offset > BROWSE_MAX_OFFSET) return null;
    var language = null;
    if (p.language !== undefined) {
      if (!browseLanguageValid(p.language)) return null;
      language = p.language;
    }
    var path;
    var params = {};
    switch (shape) {
      case 'recommendations':
        path = '/v1/me/recommendations';
        break;
      case 'recommendationContents':
        path = '/v1/me/recommendations/' + p.id + '/contents';
        break;
      case 'recentPlayed':
        path = '/v1/me/recent/played';
        params.types = 'albums,library-albums,playlists,library-playlists';
        break;
      case 'recentTracks':
        path = '/v1/me/recent/played/tracks';
        params.types = 'songs,library-songs';
        break;
      case 'heavyRotation':
        path = '/v1/me/history/heavy-rotation';
        break;
      case 'recentlyAdded':
        path = '/v1/me/library/recently-added';
        break;
      case 'librarySongs':
        path = '/v1/me/library/songs';
        break;
      case 'libraryAlbums':
        path = '/v1/me/library/albums';
        break;
      case 'libraryArtists':
        path = '/v1/me/library/artists';
        params.include = 'catalog';
        break;
      case 'libraryPlaylists':
        path = '/v1/me/library/playlists';
        break;
      case 'favoriteTracks':
        // The path holds an id the helper has to look up first (see favoritesPlaylist).
        path = null;
        break;
      case 'libraryPlaylistTracks':
        path = '/v1/me/library/playlists/' + p.id + '/tracks';
        break;
      case 'libraryAlbumTracks':
        path = '/v1/me/library/albums/' + p.id + '/tracks';
        break;
      case 'libraryArtistAlbums':
        path = '/v1/me/library/artists/' + p.id + '/albums';
        break;
      case 'catalogArtistAlbums':
        path = '/v1/catalog/' + p.storefront + '/artists/' + p.id + '/albums';
        break;
      case 'catalogAlbumTracks':
        path = '/v1/catalog/' + p.storefront + '/albums/' + p.id + '/tracks';
        break;
      case 'catalogPlaylistTracks':
        path = '/v1/catalog/' + p.storefront + '/playlists/' + p.id + '/tracks';
        break;
      case 'genres':
        path = '/v1/catalog/' + p.storefront + '/genres';
        break;
      case 'charts':
        path = '/v1/catalog/' + p.storefront + '/charts';
        params.types = 'songs';
        params.chart = 'most-played';
        if (p.genre !== undefined) params.genre = p.genre;
        break;
      default:
        return null;
    }
    params.limit = limit;
    params.offset = offset;
    if (language !== null) params.l = language;
    return { path: path, params: params };
  }

  // Apple's artist logos, banners and motion videos. api.music.apple.com answers a read that asks for them with HTTP 400
  // whatever the token; the web player reads them from its own API host. Every other read stays on MusicKit's host.
  var EDITORIAL_HOST = 'https://amp-api.music.apple.com';
  function isEditorial(name) {
    return /^editorial[A-Za-z]+$/.test(name);
  }
  // Without the web player's token there is no editorial host, so those extensions are left out of the read: the page shows
  // the artist without logo, banner or video, and nothing is refused.
  function withoutEditorial(params) {
    if (!params || typeof params.extend !== 'string') return params;
    var kept = params.extend.split(',').filter(function (name) {
      return !isEditorial(name);
    });
    var out = Object.assign({}, params);
    if (kept.length) out.extend = kept.join(',');
    else delete out.extend;
    return out;
  }
  function readOptions(path, params) {
    var extend = params && typeof params.extend === 'string' ? params.extend.split(',') : [];
    var editorial = extend.some(isEditorial);
    return editorial && path.indexOf('/v1/catalog/') === 0 ? { url: EDITORIAL_HOST + path } : undefined;
  }

  // Apple's Favorite Songs playlist has a different name in every language. The web player tells it apart by the
  // "favorited" tag, which it only gets when it asks for tags, so the helper does the same.
  var FAVORITES_PAGE = 100;
  var FAVORITES_MAX_PAGES = 10;

  // The writes. Each one is a command of its own, and the method, path and query are made here from checked fields. This
  // mirrors lib/protocol.js, like the reads above.
  var FAVORITE_TYPES = ['songs', 'albums', 'playlists', 'artists'];
  function favoriteCall(method, p) {
    if (!p || typeof p !== 'object' || Array.isArray(p)) return null;
    var keys = Object.keys(p);
    if (keys.length !== 2 || keys.indexOf('type') === -1 || keys.indexOf('id') === -1) return null;
    if (FAVORITE_TYPES.indexOf(p.type) === -1 || !browseIdValid(p.id) || p.id.length > 64) return null;
    var params = {};
    params['ids[' + p.type + ']'] = p.id;
    return { method: method, path: '/v1/me/favorites', params: params };
  }

  var LIBRARY_TYPES = ['songs', 'albums'];
  var MAX_WRITE_ITEMS = 100;
  var MAX_PLAYLIST_NAME = 100;
  function writeIdsValid(list, min) {
    return Array.isArray(list) && list.length >= min && list.length <= MAX_WRITE_ITEMS && list.every(function (id) {
      return browseIdValid(id) && id.length <= 64;
    });
  }
  function onlyKeys(p, names) {
    return !!p && typeof p === 'object' && !Array.isArray(p) && Object.keys(p).length === names.length &&
      names.every(function (name) { return Object.prototype.hasOwnProperty.call(p, name); });
  }
  function trackData(songs) {
    return songs.map(function (id) { return { id: id, type: 'songs' }; });
  }
  // Apple puts the songs at the end of the playlist, in this order.
  function playlistAddCall(p) {
    if (!onlyKeys(p, ['id', 'songs']) || !browseIdValid(p.id) || !writeIdsValid(p.songs, 1)) return null;
    return { method: 'POST', path: '/v1/me/library/playlists/' + p.id + '/tracks', params: {}, body: { data: trackData(p.songs) } };
  }
  function playlistCreateCall(p) {
    if (!onlyKeys(p, ['name', 'songs']) || !writeIdsValid(p.songs, 0)) return null;
    if (typeof p.name !== 'string' || p.name === '' || p.name.trim() !== p.name || Array.from(p.name).length > MAX_PLAYLIST_NAME) return null;
    if (/[\u0000-\u001f\u007f-\u009f]/.test(p.name)) return null;
    var body = { attributes: { name: p.name } };
    if (p.songs.length) body.relationships = { tracks: { data: trackData(p.songs) } };
    return { method: 'POST', path: '/v1/me/library/playlists', params: {}, body: body };
  }
  // Apple documents none of these three; its own web player sends the same requests. `mode=all` takes out every copy.
  function playlistRemoveSongCall(p) {
    if (!onlyKeys(p, ['id', 'song']) || !browseIdValid(p.id) || !browseIdValid(p.song)) return null;
    return { method: 'DELETE', path: '/v1/me/library/playlists/' + p.id + '/tracks', params: { 'ids[library-songs]': p.song, mode: 'all' } };
  }
  function playlistNameValid(name) {
    return typeof name === 'string' && name !== '' && name.trim() === name && Array.from(name).length <= MAX_PLAYLIST_NAME && !/[\u0000-\u001f\u007f-\u009f]/.test(name);
  }
  // The description and visibility go along unchanged. One the host does not know is left out, never made up.
  function playlistRenameCall(p) {
    var names = ['id', 'name'];
    if (p && p.description !== undefined) names.push('description');
    if (p && p.isPublic !== undefined) names.push('isPublic');
    if (!onlyKeys(p, names) || !browseIdValid(p.id) || !playlistNameValid(p.name)) return null;
    var attributes = { name: p.name };
    if (p.description !== undefined) {
      if (typeof p.description !== 'string' || Array.from(p.description).length > 4000) return null;
      attributes.description = p.description;
    }
    if (p.isPublic !== undefined) {
      if (typeof p.isPublic !== 'boolean') return null;
      attributes.isPublic = p.isPublic;
    }
    return { method: 'PATCH', path: '/v1/me/library/playlists/' + p.id, params: p.isPublic === true ? { with: 'shared' } : {}, body: { attributes: attributes } };
  }
  function playlistDeleteCall(p) {
    if (!onlyKeys(p, ['id']) || !browseIdValid(p.id)) return null;
    return { method: 'DELETE', path: '/v1/me/library/playlists/' + p.id, params: {} };
  }
  // Apple replaces what the playlist holds with this list. The host has just read all of it and only moved an entry.
  function playlistReorderCall(p) {
    if (!onlyKeys(p, ['id', 'entries', 'videos']) || !browseIdValid(p.id)) return null;
    if (!Array.isArray(p.entries) || p.entries.length < 2 || p.entries.length > 500 || !p.entries.every(browseIdValid)) return null;
    var inOrder = Array.isArray(p.videos) && p.videos.every(function (at, i) {
      return Number.isInteger(at) && at >= 0 && at < p.entries.length && (i === 0 || at > p.videos[i - 1]);
    });
    if (!inOrder) return null;
    var data = p.entries.map(function (id, at) {
      return { id: id, type: p.videos.indexOf(at) === -1 ? 'library-songs' : 'library-music-videos' };
    });
    return { method: 'PUT', path: '/v1/me/library/playlists/' + p.id + '/tracks', params: {}, body: { data: data } };
  }
  function libraryAddCall(p) {
    if (!onlyKeys(p, ['type', 'ids']) || LIBRARY_TYPES.indexOf(p.type) === -1 || !writeIdsValid(p.ids, 1)) return null;
    var params = {};
    params['ids[' + p.type + ']'] = p.ids.join(',');
    return { method: 'POST', path: '/v1/me/library', params: params };
  }
  var WRITES = {
    favoriteAdd: function (p) { return favoriteCall('POST', p); },
    // Apple does not document this DELETE; its own web player sends the same request.
    favoriteRemove: function (p) { return favoriteCall('DELETE', p); },
    playlistAdd: playlistAddCall,
    playlistCreate: playlistCreateCall,
    playlistRemoveSong: playlistRemoveSongCall,
    playlistRename: playlistRenameCall,
    playlistDelete: playlistDeleteCall,
    playlistReorder: playlistReorderCall,
    libraryAdd: libraryAddCall,
  };

  // What the host reads of a station's song. The rest, such as Apple's addresses of the sound files, stays in the player.
  var STATION_TRACKS = 10;
  var STATION_SONG_FIELDS = ['name', 'artistName', 'albumName', 'durationInMillis', 'isrc', 'releaseDate', 'playParams'];
  function stationSong(item) {
    var from = (item && item.attributes) || {};
    var attributes = {};
    STATION_SONG_FIELDS.forEach(function (name) {
      if (from[name] !== undefined) attributes[name] = from[name];
    });
    if (from.artwork && from.artwork.url) attributes.artwork = { url: from.artwork.url };
    return { id: item && item.id, type: item && item.type, attributes: attributes };
  }

  // The HTTP status of a failed call. MusicKit keeps the response in the `data` of its error, not in a `status` of its own.
  function failedStatus(e) {
    var found = [e && e.status, e && e.data && e.data.status].filter(function (v) {
      return Number.isInteger(v) && v >= 100 && v <= 599;
    });
    return found.length ? found[0] : undefined;
  }

  function createController(deps) {
    var getMusicKit = deps.getMusicKit;
    var send = deps.send; // send(op, payload, replyTo)
    var equalizer = deps.equalizer || null; // web/equalizer.js
    var now = deps.now || Date.now;
    // A player command that never settles (MusicKit stuck mid-seek) must not hold back the ones behind it for ever.
    var commandTimeoutMs = typeof deps.commandTimeoutMs === 'number' ? deps.commandTimeoutMs : 15000;
    // A seek lands in about half a second. One that hangs (25 Dec: in the first seconds of a song, or a small step back) holds
    // the rest for only this long; the next seek or Play gets MusicKit going again.
    var seekTimeoutMs = Math.min(commandTimeoutMs, typeof deps.seekTimeoutMs === 'number' ? deps.seekTimeoutMs : 3000);
    // Below the host's 256 KiB event limit by a margin for the envelope the main process adds.
    var maxEventBytes = typeof deps.maxEventBytes === 'number' ? deps.maxEventBytes : 250 * 1024;
    var music = null;
    var editorialReads = true; // false with the token server's token
    var lastTimeSent = 0;
    var lastTimeValue = -1;
    // A queue load is stale from the moment it starts until the latest load confirms it. MusicKit keeps its previous
    // queue loaded while a new load is pending or after it fails, so play must never start it before a confirmation.
    var staleQueue = false;
    var queueSeq = 0;

    // MusicKit's own store of the sign-in, by the path Cider uses, or null.
    function storekit() {
      try {
        return music.services.apiManager.store.storekit || null;
      } catch (_) {
        return null;
      }
    }

    // MusicKit's explicit content flag (restrictedEnabled). While it is on, MusicKit removes every explicit song from a
    // queue before Apple is asked and fails an emptied queue with CONTENT_RESTRICTED. Cider forces the flag off: current
    // Cider sets MusicKit's storekit._restrictedEnabled = false after configure, and Cider 1 called
    // overrideRestrictEnabled(false). Banana does the same after configure, after authorization and before every setQueue,
    // so explicit songs are not filtered client-side and Apple's server decides; a server refusal is still reported
    // honestly as CONTENT_RESTRICTED. Nothing is read from or written to storage, and no token is touched.
    function forceRestrictionsOff() {
      if (!music) return;
      try {
        var kit = storekit();
        if (kit) kit._restrictedEnabled = false;
      } catch (_) {}
      try {
        // Public fallback for a MusicKit instance without the storekit path Cider uses.
        if (music.restrictedEnabled !== false) music.restrictedEnabled = false;
      } catch (_) {}
    }

    function authState(reason) {
      var authorized = !!(music && music.isAuthorized);
      var p = { configured: !!music, state: authorized ? 'signedIn' : 'signedOut' };
      if (reason) p.reason = reason;
      return p;
    }
    // replyTo names the authorize a final state answers, so the host can tell a late answer to an attempt it already ended.
    function sendAuth(state, reason, replyTo) {
      var p = authState();
      if (state) p.state = state;
      if (reason) p.reason = reason;
      send('authStatus', p, replyTo);
    }
    function currentIndex() {
      return music && typeof music.nowPlayingItemIndex === 'number' && music.nowPlayingItemIndex >= 0 ? music.nowPlayingItemIndex : -1;
    }
    function sendState() {
      if (!music) return;
      send('state', {
        playback: PLAYBACK[music.playbackState] || 'idle',
        volume: Math.min(1, Math.max(0, num(music.volume, 1))),
        index: Math.min(300, currentIndex()),
      });
    }
    function sendNowPlaying() {
      if (!music) return;
      var item = music.nowPlayingItem;
      if (!item) {
        send('nowPlaying', { id: null });
        return;
      }
      send('nowPlaying', mapItem(item));
    }
    function sendQueue() {
      if (!music) return;
      var items = (music.queue && music.queue.items) || [];
      var out = [];
      for (var i = 0; i < items.length && i < 300; i++) {
        var m = mapItem(items[i]);
        out.push({ id: m.id, title: m.title, artist: m.artist, durationMs: m.durationMs });
      }
      send('queue', { index: Math.min(300, currentIndex()), items: out });
    }
    // Where the song starts in the time of its element. A song that MusicKit runs into by itself goes on in the same element,
    // whose time counts on from the song before, and only MusicKit's own buffer knows where the new one began. Without that
    // private field the time below is MusicKit's whole second, as for any element that does not agree with it.
    function songStart() {
      var player = music._mediaItemPlayback && music._mediaItemPlayback._currentPlayer;
      var buffer = player && player._buffer;
      return Math.max(0, num(buffer && buffer.currentTimestampOffset, 0));
    }
    // MusicKit counts whole seconds. The element that plays the song has the time to the millisecond, which Listen together
    // needs to keep two players in step, and a crossfade to start the next song without a second of silence. It counts only
    // while it agrees with MusicKit's second, so an element that still holds another song's time is never taken.
    function playbackTime() {
      var whole = Math.max(0, num(music.currentPlaybackTime, 0));
      var media = typeof deps.findTimeMedia === 'function' ? deps.findTimeMedia() : null;
      var fine = media ? num(media.currentTime, -1) - songStart() : -1;
      return fine >= 0 && Math.abs(fine - whole) < 1.05 ? fine : whole;
    }
    function sendTime(force) {
      if (!music) return;
      var t = playbackTime();
      var t0 = now();
      if (!force && (t0 - lastTimeSent < TIME_EVENT_MS || Math.abs(t - lastTimeValue) < 0.2)) return;
      lastTimeSent = t0;
      lastTimeValue = t;
      var p = { s: Math.min(86400, t) };
      var d = num(music.currentPlaybackDuration, -1);
      if (d >= 0) p.durationS = Math.min(86400, d);
      send('time', p);
    }

    // The song the host wants behind the playing one: { id, given }. MusicKit loads it early and runs into it by itself, so
    // there is never more than this one, and the host takes it back when its queue changes.
    var wanted = null;
    var giving = false;
    function dropNext() {
      var queue = music.queue;
      if (queue && typeof queue.clearAfterCurrent === 'function') queue.clearAfterCurrent();
      // MusicKit may already hold the start of that song behind the end of this one.
      var player = music._mediaItemPlayback;
      if (player && typeof player.clearNextManifest === 'function') player.clearNextManifest();
    }
    // Not in line with the player commands: MusicKit asks Apple about the song first, and a pause must not wait for that.
    // `true` clears what follows the playing song, so MusicKit never has two. One that is no longer wanted when it arrives
    // is taken out again.
    async function giveNext() {
      if (giving) return;
      giving = true;
      try {
        while (wanted && !wanted.given) {
          var next = wanted;
          try {
            forceRestrictionsOff();
            await music.playNext({ songs: [next.id] }, true);
            if (next === wanted) next.given = true;
            else dropNext();
          } catch (_) {
            // Nothing is lost: the host loads the song when its turn comes, as it does without this.
            if (next === wanted) wanted = null;
          }
        }
      } finally {
        giving = false;
      }
    }

    function attach() {
      var on = function (name, fn) {
        music.addEventListener(name, fn);
      };
      on('playbackStateDidChange', function () {
        sendState();
        if (music.playbackState === 2) equalize();
        else if (equalizer && [0, 3, 4, 5, 10].indexOf(music.playbackState) !== -1) equalizer.idle();
      });
      on('playbackVolumeDidChange', sendState);
      on('nowPlayingItemDidChange', function () {
        sendNowPlaying();
        sendQueue();
        sendState();
      });
      on('queueItemsDidChange', sendQueue);
      on('playbackTimeDidChange', function () {
        sendTime(false);
      });
      on('authorizationStatusDidChange', function () {
        favoritesId = null;
        // Dropping a refused sign-in to make room for a new one is no sign-out.
        if (!droppingSignIn) sendAuth();
      });
      on('mediaPlaybackError', function (e) {
        if (['AUTHORIZATION_ERROR', 'TOKEN_EXPIRED', 'UNAUTHORIZED_ERROR'].indexOf(errorReason(e)) !== -1) signInRefused = true;
        send('error', { code: 'playback-failed', message: playbackMessage(e, music) });
      });
    }

    // One MusicKit sign-in window at a time. An authorize that comes while one is open waits for that window instead of
    // opening another; each command still gets its own final authStatus. One open longer than authorizeStaleMs counts as
    // abandoned (MusicKit never settled it), so a new authorize asks MusicKit again and sign in is never blocked for good.
    var authorizeStaleMs = typeof deps.authorizeStaleMs === 'number' ? deps.authorizeStaleMs : 10 * 60 * 1000;
    var openSignIn = null; // { promise, startedAt }
    // MusicKit hands a stored sign-in back without a window, also one that Apple refuses. So a refused one is dropped first.
    var signInRefused = false;
    var dropTimeoutMs = typeof deps.dropTimeoutMs === 'number' ? deps.dropTimeoutMs : 5000;
    var droppingSignIn = null; // the drop under way
    async function dropSignIn() {
      // MusicKit tells Apple first and forgets the sign-in only after the answer, however long that takes. Apple refuses this
      // sign-in already, so MusicKit's own switch leaves that request out.
      var kit = storekit();
      var before = kit && kit._disableLogoutURL;
      if (kit) kit._disableLogoutURL = true;
      try {
        await music.unauthorize();
      } catch (_) {
        // Whether it is gone shows in isAuthorized.
      } finally {
        if (kit) kit._disableLogoutURL = before;
        droppingSignIn = null;
      }
    }
    // Never goes on while a drop is under way: MusicKit would hand the refused sign-in back, and the late end of the drop
    // would take the new one away. The attempt fails instead, and the next one waits for the same drop.
    async function authorizeAfresh() {
      if (!droppingSignIn) droppingSignIn = Promise.resolve().then(dropSignIn); // set before MusicKit's event can fire
      var timer;
      await Promise.race([
        droppingSignIn,
        new Promise(function (resolve) {
          timer = setTimeout(resolve, dropTimeoutMs);
        }),
      ]);
      clearTimeout(timer);
      if (droppingSignIn || music.isAuthorized) throw new Error('the refused sign-in could not be cleared');
      return music.authorize();
    }
    // What Apple said to a read of the account: a refusal of the sign-in, or an answer that shows it still works.
    function noteAccountRead(path, status) {
      if (path.indexOf('/v1/me/') !== 0) return;
      if (status === 401 || status === 403) signInRefused = true;
      else if (status === 200) signInRefused = false;
    }
    function openAuthorize() {
      if (openSignIn && now() - openSignIn.startedAt < authorizeStaleMs) return openSignIn.promise;
      var entry = { promise: null, startedAt: now() };
      var clear = function () {
        if (openSignIn === entry) openSignIn = null;
      };
      // The returned user token is intentionally not bound to anything.
      entry.promise = Promise.resolve(signInRefused && music.isAuthorized ? authorizeAfresh() : music.authorize()).then(
        function () {
          clear();
          signInRefused = false;
        },
        function (e) {
          clear();
          throw e;
        }
      );
      openSignIn = entry;
      return entry.promise;
    }

    // MusicKit may bring a new media element with a song, so the equalizer looks again whenever one starts. When the
    // browser refuses it, the song plays on as it is and the host hears about it once.
    var equalizerFailed = false;
    function equalize(bands, id) {
      if (!equalizer) return;
      try {
        if (bands) equalizer.set(bands);
        else equalizer.follow();
        equalizerFailed = false;
      } catch (e) {
        if (!equalizerFailed) send('error', { code: 'equalizer-failed', message: safeMessage(e) }, id);
        equalizerFailed = true;
      }
    }

    // The higher of the two bitrates MusicKit has (MusicKit.PlaybackBitrate). By itself MusicKit chooses one of them from
    // the connection, once, when it is configured. That choice is read before it is replaced, and put back when the host
    // no longer asks for the highest. Until the host asks, nothing here touches it. A song MusicKit has loaded already
    // keeps what it was loaded with.
    var HIGHEST_BITRATE = 256;
    var wantsHighest = false;
    var hasHighest = false;
    var ownBitrate;
    function applyQuality() {
      if (!music || wantsHighest === hasHighest) return;
      if (wantsHighest) ownBitrate = music.bitrate;
      music.bitrate = wantsHighest ? HIGHEST_BITRATE : ownBitrate;
      hasHighest = wantsHighest;
    }

    function needMusic(id) {
      if (music) return true;
      send('error', { code: 'not-configured', message: 'configure first' }, id);
      return false;
    }

    // One MusicKit API read, shared by the legacy typed-limit apiRequest and the closed browseRequest list. Only the body
    // comes back; the request path, query and credentials never appear in an event.
    var favoritesId = null;

    async function playlistsWithTags(offset) {
      var path = '/v1/me/library/playlists';
      var params = { limit: FAVORITES_PAGE, offset: offset, 'extend[library-playlists]': 'tags' };
      if (editorialReads) {
        try {
          return await music.api.music(path, params, { url: EDITORIAL_HOST + path });
        } catch (e) {
          // Read it again from MusicKit's host.
        }
      }
      return music.api.music(path, params);
    }

    // The id of the account's Favorite Songs playlist, or null when no playlist carries the tag.
    async function favoritesPlaylist() {
      for (var page = 0; page < FAVORITES_MAX_PAGES; page += 1) {
        var res = await playlistsWithTags(page * FAVORITES_PAGE);
        var body = res && res.data;
        var list = body && Array.isArray(body.data) ? body.data : [];
        for (var i = 0; i < list.length; i += 1) {
          var tags = list[i] && list[i].attributes && list[i].attributes.tags;
          if (Array.isArray(tags) && tags.indexOf('favorited') !== -1 && browseIdValid(list[i].id)) return list[i].id;
        }
        if (!body || !body.next) break;
      }
      return null;
    }

    // Apple gives the same 404 for the songs of an empty playlist and of a deleted one. Only the playlist itself tells.
    async function playlistExists(playlist) {
      try {
        await music.api.music('/v1/me/library/playlists/' + playlist, {});
        return true;
      } catch (e) {
        if (failedStatus(e) === 404) return false;
        throw e;
      }
    }

    // A page of the favorite songs, in the order Apple keeps the playlist. The first page looks the playlist up again.
    async function sendFavoriteTracks(id, params) {
      try {
        var playlist = params.offset > 0 ? favoritesId : null;
        if (!playlist) playlist = await favoritesPlaylist();
        favoritesId = playlist;
        if (!playlist) {
          send('apiResult', { ok: false, code: 'api-failed', status: 404 }, id);
          return;
        }
      } catch (e) {
        var out = { ok: false, code: 'api-failed' };
        var status = failedStatus(e);
        if (status !== undefined) out.status = status;
        send('apiResult', out, id);
        return;
      }
      // Apple answers 404 for the songs of a playlist that has none, and for a page behind its last song.
      await sendApiRead(id, '/v1/me/library/playlists/' + favoritesId + '/tracks', params, undefined, function () { return true; });
    }

    // `optional` params add undocumented extras to a read. If Apple refuses them, the read is made again without them,
    // and they are not asked for again in this run. `isEmpty` is asked when Apple answers 404: true means the list is there
    // and has nothing in it.
    var optionalRefused = {};
    async function sendApiRead(id, path, params, optional, isEmpty) {
      try {
        if (!editorialReads) params = withoutEditorial(params);
        var options = readOptions(path, params);
        var read = function (query) {
          return options ? music.api.music(path, query, options) : music.api.music(path, query || {});
        };
        var res;
        var withExtra = false;
        var extra = optional ? Object.keys(optional)[0] : '';
        if (optional && !optionalRefused[extra]) {
          try {
            res = await read(Object.assign({}, params, optional));
            withExtra = true;
          } catch (e) {
            if ([400, 403].indexOf(failedStatus(e)) === -1) throw e;
            res = await read(params);
            optionalRefused[extra] = true;
          }
        } else {
          res = await read(params);
        }
        noteAccountRead(path, 200);
        var result = function () {
          return { ok: true, data: res && typeof res === 'object' && 'data' in res ? res.data : res };
        };
        var okResult = result();
        // The extra can be what makes an answer too large, so that read is made once more without it.
        if (withExtra && eventBytes('apiResult', okResult, id) > maxEventBytes) {
          res = await read(params);
          okResult = result();
        }
        // The host refuses an event over its size limit without reading which command it answers, so the size is checked
        // here, where the command id is known. An answer that is too large becomes a small refusal that carries the id.
        if (eventBytes('apiResult', okResult, id) > maxEventBytes) {
          send('error', { code: 'response-too-large', message: 'the answer is too large' }, id);
        } else {
          send('apiResult', okResult, id);
        }
      } catch (e) {
        if (isEmpty && failedStatus(e) === 404) {
          try {
            if (await isEmpty()) {
              send('apiResult', { ok: true, data: { data: [] } }, id);
              return;
            }
          } catch (other) {
            e = other;
          }
        }
        var status = failedStatus(e);
        noteAccountRead(path, status);
        var out = { ok: false, code: 'api-failed' };
        if (status !== undefined) out.status = status;
        send('apiResult', out, id);
      }
    }

    // The lyrics of one catalog song. Apple documents neither read; its web player makes them for a signed in listener. The
    // first one has a time for each word, the second for each line. Only the lyrics text goes to the host, or null when Apple
    // has none. Any other refusal ends it: a second request would only be refused again.
    async function sendSongLyrics(id, storefront, song) {
      var base = '/v1/catalog/' + storefront + '/songs/' + song + '/';
      var kinds = ['syllable-lyrics', 'lyrics'];
      var status;
      for (var i = 0; i < kinds.length; i += 1) {
        try {
          var path = base + kinds[i];
          var res = await music.api.music(path, {}, { url: EDITORIAL_HOST + path });
          var list = res && res.data && res.data.data;
          var ttml = Array.isArray(list) && list[0] && list[0].attributes && list[0].attributes.ttml;
          var found = { ok: true, data: { ttml: ttml } };
          // One with word times can be too large for an event where the one with line times is not.
          if (typeof ttml === 'string' && ttml !== '' && eventBytes('apiResult', found, id) <= maxEventBytes) {
            send('apiResult', found, id);
            return;
          }
        } catch (e) {
          status = failedStatus(e);
          if (status === 404) continue;
          var out = { ok: false, code: 'api-failed' };
          if (status !== undefined) out.status = status;
          send('apiResult', out, id);
          return;
        }
      }
      send('apiResult', { ok: true, data: { ttml: null } }, id);
    }

    // The next songs of a station, as Apple's own player asks for them. Apple counts them as handed out, so the request is
    // sent once: a second one would skip ten songs nobody heard. Apple does not document it.
    async function sendStationTracks(id, station) {
      try {
        var path = '/v1/me/stations/next-tracks/' + station;
        var res = await music.api.music(path, { limit: STATION_TRACKS }, { fetchOptions: { method: 'POST' } });
        var list = res && res.data && res.data.data;
        send('apiResult', { ok: true, data: { data: (Array.isArray(list) ? list : []).slice(0, STATION_TRACKS).map(stationSong) } }, id);
      } catch (e) {
        var out = { ok: false, code: 'api-failed' };
        var status = failedStatus(e);
        if (status !== undefined) out.status = status;
        send('apiResult', out, id);
      }
    }

    // One write. It is sent once and never again from here. Apple's answer body stays in the helper: the host learns only
    // that Apple took the write (an empty `data`), or the status it refused it with. A failure without a status means nobody
    // knows whether Apple took it.
    async function sendApiWrite(id, call) {
      try {
        var fetchOptions = { method: call.method };
        if (call.body) fetchOptions.body = JSON.stringify(call.body);
        await music.api.music(call.path, call.params, { fetchOptions: fetchOptions });
        send('apiResult', { ok: true, data: {} }, id);
      } catch (e) {
        var out = { ok: false, code: 'api-failed' };
        var status = failedStatus(e);
        if (status !== undefined) out.status = status;
        send('apiResult', out, id);
      }
    }

    // Commands that act on the playback queue or the transport run strictly one after another, in the order they arrive, so a
    // `play` never starts while the `seek` before it is still pending and a `pause` sent during a slow seek lands after it.
    // Everything else (sign-in, which waits for the user, API requests, state reads) stays independent so it cannot hold up playback.
    var SERIAL_OPS = { setQueue: 1, play: 1, pause: 1, next: 1, previous: 1, seek: 1, volume: 1 };
    var MAX_PENDING_SERIAL = 32;
    var chain = Promise.resolve();
    var pending = 0; // serial commands running or waiting

    function handleCommand(cmd) {
      if (!cmd || !SERIAL_OPS[cmd.op]) return dispatch(cmd);
      if (pending >= MAX_PENDING_SERIAL) {
        send('error', { code: 'busy', message: 'too many player commands are waiting' }, cmd.id);
        return Promise.resolve();
      }
      pending += 1;
      var result;
      // A slot ends when its command settles, fails, or has run for commandTimeoutMs since the slot began: the timer starts
      // when the command starts, not when it was queued, so a hung command cannot use up the time of the ones behind it.
      // dispatch reports its own errors to the host; a rejection here must still not break the chain.
      var slot = chain.then(function () {
        result = dispatch(cmd);
        return new Promise(function (resolve) {
          var timer = setTimeout(resolve, cmd.op === 'seek' ? seekTimeoutMs : commandTimeoutMs);
          var done = function () {
            clearTimeout(timer);
            resolve();
          };
          result.then(done, done);
        });
      });
      chain = slot;
      slot.then(function () {
        pending -= 1;
      });
      return slot.then(function () {
        return result;
      });
    }

    async function dispatch(cmd) {
      var id = cmd.id;
      var p = cmd.payload || {};
      try {
        switch (cmd.op) {
          case 'configure': {
            if (music) {
              send('error', { code: 'already-configured', message: 'restart the helper to change the developer token' }, id);
              return;
            }
            var MK = getMusicKit();
            if (!MK) {
              send('error', { code: 'musickit-unavailable', message: 'MusicKit is not loaded' }, id);
              return;
            }
            var instance;
            try {
              instance = await MK.configure({ developerToken: p.developerToken, app: { name: p.appName, build: p.appBuild } });
            } catch (e) {
              send('error', { code: 'configure-failed', message: safeMessage(e) }, id);
              return;
            }
            music = instance || MK.getInstance();
            applyQuality();
            editorialReads = p.editorial !== false;
            attach();
            forceRestrictionsOff();
            sendAuth();
            sendState();
            return;
          }
          case 'authorize':
            if (!needMusic(id)) return;
            sendAuth('authorizing');
            try {
              await openAuthorize();
              forceRestrictionsOff();
              sendAuth(undefined, undefined, id);
            } catch (e) {
              sendAuth('failed', 'unknown', id);
              send('error', { code: 'auth-failed', message: safeMessage(e) }, id);
            }
            return;
          case 'signOut':
            if (!needMusic(id)) return;
            // The answer names the command either way: still signed in means Apple's script refused.
            try {
              await music.unauthorize();
            } catch (e) {
              send('error', { code: 'auth-failed', message: safeMessage(e) }, id);
            }
            favoritesId = null;
            sendAuth(undefined, undefined, id);
            return;
          case 'setQueue': {
            if (!needMusic(id)) return;
            // Every load is its own sequence. Mark stale before awaiting, and let only the newest sequence clear it: a
            // load that hangs past the command timeout, fails late or succeeds late can neither open the guard early
            // nor close it for a newer queue that failed.
            var seq = ++queueSeq;
            staleQueue = true;
            wanted = null;
            // Force the flag off right before every load, even after a reset or a new stored answer.
            forceRestrictionsOff();
            await music.setQueue({ songs: p.ids, startWith: p.startIndex || 0, startPlaying: false });
            if (seq !== queueSeq) return;
            staleQueue = false;
            sendQueue();
            sendNowPlaying();
            sendState();
            return;
          }
          case 'play':
            if (!needMusic(id)) return;
            if (staleQueue) {
              // Not a page failure: player-load-failed would make the host load the page again and drop the
              // connection. The failed setQueue already said why with its own playback-failed.
              send('error', { code: 'queue-not-loaded', message: 'queue not loaded' }, id);
              return;
            }
            if (equalizer) equalizer.wake();
            await music.play();
            return;
          case 'prepareNext':
            if (!needMusic(id)) return;
            if (staleQueue) return;
            if (wanted) dropNext();
            wanted = p.id === null ? null : { id: p.id, given: false };
            await giveNext();
            sendQueue();
            return;
          case 'pause':
            if (!needMusic(id)) return;
            await music.pause();
            return;
          case 'next':
            if (!needMusic(id)) return;
            await music.skipToNextItem();
            return;
          case 'previous':
            if (!needMusic(id)) return;
            await music.skipToPreviousItem();
            return;
          case 'seek':
            if (!needMusic(id)) return;
            await music.seekToTime(p.s);
            sendTime(true);
            return;
          case 'volume':
            if (!needMusic(id)) return;
            music.volume = p.level;
            sendState();
            return;
          case 'equalizer':
            // It needs no song and no sign in: the curve waits for the first song that plays.
            equalize(p.bands, id);
            return;
          case 'quality':
            // Also before `configure`, which then applies it.
            wantsHighest = p.highest;
            applyQuality();
            return;
          case 'getState':
            if (!music) {
              send('authStatus', { configured: false, state: 'signedOut', reason: 'not-configured' }, id);
              return;
            }
            sendAuth(undefined, undefined, id);
            sendState();
            sendNowPlaying();
            sendQueue();
            sendTime(true);
            return;
          case 'apiRequest': {
            if (!needMusic(id)) return;
            var query = p.params || {}, lyricExtra;
            // The lyric line of a search hit is an undocumented extra: a refused one must not cost the search.
            if (typeof query.with === 'string' && query.with.indexOf('lyric') === 0) {
              lyricExtra = { with: query.with };
              query = Object.assign({}, query);
              delete query.with;
            }
            await sendApiRead(id, p.path, query, lyricExtra);
            return;
          }
          case 'browseRequest': {
            if (!needMusic(id)) return;
            var browse = browseCall(p);
            if (!browse) {
              send('error', { code: 'bad-payload', message: 'unsupported browse request' }, id);
              return;
            }
            if (browse.path === null) {
              await sendFavoriteTracks(id, browse.params);
              return;
            }
            // Apple's popular-song value (meta.popularity on each track), which its web player asks for on album pages.
            var extra = p.shape === 'catalogAlbumTracks' ? { 'meta[albums:tracks]': 'popularity' } : undefined;
            var isEmpty = p.shape === 'libraryPlaylistTracks' ? function () { return playlistExists(p.id); } : undefined;
            await sendApiRead(id, browse.path, browse.params, extra, isEmpty);
            return;
          }
          case 'songLyrics': {
            if (!needMusic(id)) return;
            if (!onlyKeys(p, ['storefront', 'id']) || !/^[a-z]{2}$/.test(p.storefront) || !browseIdValid(p.id) || p.id.length > 64) {
              send('error', { code: 'bad-payload', message: 'unsupported lyrics request' }, id);
              return;
            }
            if (!music.isAuthorized) {
              send('apiResult', { ok: false, code: 'api-failed', status: 401 }, id);
              return;
            }
            // Only the web player's token can read the host the lyrics are on.
            if (!editorialReads) {
              send('apiResult', { ok: true, data: { ttml: null } }, id);
              return;
            }
            await sendSongLyrics(id, p.storefront, p.id);
            return;
          }
          case 'stationTracks': {
            if (!needMusic(id)) return;
            if (!onlyKeys(p, ['id']) || !browseIdValid(p.id) || p.id.indexOf('ra.') !== 0) {
              send('error', { code: 'bad-payload', message: 'unsupported station request' }, id);
              return;
            }
            if (!music.isAuthorized) {
              send('apiResult', { ok: false, code: 'api-failed', status: 401 }, id);
              return;
            }
            await sendStationTracks(id, p.id);
            return;
          }
          case 'favoriteAdd':
          case 'favoriteRemove':
          case 'playlistAdd':
          case 'playlistCreate':
          case 'playlistRemoveSong':
          case 'playlistRename':
          case 'playlistDelete':
          case 'playlistReorder':
          case 'libraryAdd': {
            if (!needMusic(id)) return;
            var write = WRITES[cmd.op](p);
            if (!write) {
              send('error', { code: 'bad-payload', message: 'unsupported write' }, id);
              return;
            }
            if (!music.isAuthorized) {
              send('apiResult', { ok: false, code: 'api-failed', status: 401 }, id);
              return;
            }
            await sendApiWrite(id, write);
            return;
          }
          default:
            send('error', { code: 'unknown-op', message: 'unsupported command' }, id);
        }
      } catch (e) {
        send('error', { code: 'playback-failed', message: playbackMessage(e, music) }, id);
      }
    }

    function reportViolation(directive, blockedUri) {
      var what = typeof blockedUri === 'string' ? blockedUri : '';
      var host = ['inline', 'eval', 'wasm-eval', 'blob', 'data'].includes(what) ? what : 'unknown';
      try {
        var url = new URL(what);
        if (url.protocol === 'https:' || url.protocol === 'http:') host = url.hostname;
        else if (url.protocol === 'blob:' || url.protocol === 'data:') host = url.protocol.slice(0, -1);
      } catch (_) {
        // Never fall back to the raw URI.
      }
      var rule = typeof directive === 'string' ? directive.split(/\s/)[0] : '';
      if (!/^(?:[a-z]+-src(?:-elem|-attr)?|base-uri|form-action|frame-ancestors)$/.test(rule)) rule = 'unknown';
      send('error', { code: 'csp-violation', message: (rule + ' ' + host).slice(0, 200) });
    }

    return { handleCommand: handleCommand, reportViolation: reportViolation, mapItem: mapItem };
  }

  return { createController: createController, PLAYBACK: PLAYBACK };
});
