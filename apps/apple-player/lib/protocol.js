'use strict';
// Host <-> helper protocol. Pure: no Electron, no I/O. Everything that crosses a trust boundary goes through here.
//
// Wire format, one JSON object per line (NDJSON), same envelope style as banana-ipc:
//   host -> helper   { "v":1, "id":<u32>, "op":"<command>", "payload":{...} }
//   helper -> host   { "v":1, "op":"<event>", "payload":{...}, "replyTo":<u32>? }
// Unknown envelope keys, unknown ops and unknown payload keys are rejected, never ignored.

const V = 1;
const MAX_COMMAND_BYTES = 16 * 1024;
const MAX_EVENT_BYTES = 256 * 1024;
const MAX_IDS = 300;
const MAX_QUEUE_ITEMS = 300;

const ID_RE = /^[A-Za-z0-9._-]{1,64}$/;
const TOKEN_RE = /^[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,}$/;
const APP_NAME_RE = /^[A-Za-z0-9 ._-]{1,64}$/;
const APP_BUILD_RE = /^[A-Za-z0-9._+-]{1,32}$/;
const API_PATH_RE = /^\/v1\/(?:catalog\/[a-z]{2}|me)(?:\/[A-Za-z0-9_.-]+)*$/;
const PARAM_KEY_RE = /^[A-Za-z0-9_.[\]-]{1,48}$/;
const STOREFRONT_RE = /^[a-z]{2}$/;
const LANGUAGE_RE = /^[a-z]{2,3}(?:-[A-Za-z0-9]{1,8})*$/;
const MAX_LANGUAGE_BYTES = 35;
const MAX_BROWSE_OFFSET = 1000000000;
const VERSION_RE = /^[0-9][0-9A-Za-z.+-]{0,31}$/;
// Strings that look like a credential: a JWT, or a long unbroken base64/base64url run.
const JWT_LIKE_RE = /eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\./;
const LONG_BLOB_RE = /[A-Za-z0-9+/=_-]{200,}/;
// eslint-disable-next-line no-control-regex
const CONTROL_RE = /[\u0000-\u001f\u007f-\u009f\u2028\u2029]/g;
// eslint-disable-next-line no-control-regex
const HAS_CONTROL_RE = /[\u0000-\u001f\u007f-\u009f\u2028\u2029]/;

const PLAYBACK_STATES = ['idle', 'loading', 'playing', 'paused', 'stopped', 'ended', 'seeking', 'waiting', 'stalled', 'completed'];
const AUTH_STATES = ['signedOut', 'authorizing', 'signedIn', 'failed'];
const AUTH_REASONS = ['cancelled', 'denied', 'unsupported', 'not-configured', 'unknown'];
const CDM_STATES = ['ready', 'unavailable'];
const CDM_REASONS = ['no-components-api', 'timeout', 'rejected'];
const MUSICKIT_STATES = ['loading', 'loaded', 'unavailable'];
const ERROR_CODES = [
  'bad-json', 'bad-envelope', 'bad-version', 'unknown-op', 'bad-payload', 'too-large', 'rate-limited',
  'cdm-unavailable', 'player-not-ready', 'musickit-unavailable', 'not-configured', 'already-configured',
  'configure-failed', 'auth-failed', 'playback-failed', 'api-failed', 'response-too-large', 'response-filtered',
  'request-blocked', 'csp-violation', 'player-load-failed', 'player-crashed', 'bad-event', 'busy', 'internal',
  'queue-not-loaded', 'no-token', 'token-rejected', 'equalizer-failed',
];
// Which developer token the player was configured with: Apple's web player's own, a token server's, or the one the host sent.
const TOKEN_SOURCES = ['web', 'server', 'stored'];
const WINDOW_STATES = ['open', 'closed'];
const MAX_TOKEN_LIFETIME_S = 366 * 86400;

class Reject extends Error {
  constructor(code) {
    super(code);
    this.code = code;
  }
}
const bad = () => {
  throw new Reject('bad-payload');
};

// ---------- small validators ----------

function plainObject(value) {
  return value !== null && typeof value === 'object' && !Array.isArray(value) && Object.getPrototypeOf(value) === Object.prototype;
}
function exactKeys(obj, required, optional = []) {
  if (!plainObject(obj)) bad();
  const keys = Object.keys(obj);
  for (const k of keys) if (!required.includes(k) && !optional.includes(k)) bad();
  for (const k of required) if (!keys.includes(k)) bad();
}
function inRangeNumber(v, min, max) {
  if (typeof v !== 'number' || !Number.isFinite(v) || v < min || v > max) bad();
  return v;
}
function inRangeInt(v, min, max) {
  if (!Number.isInteger(v) || v < min || v > max) bad();
  return v;
}
function oneOf(v, list) {
  if (!list.includes(v)) bad();
  return v;
}
function boolean(v) {
  if (typeof v !== 'boolean') bad();
  return v;
}
function matching(v, re) {
  if (typeof v !== 'string' || !re.test(v)) bad();
  return v;
}

/** Strip control characters, collapse nothing else, cap by code points. */
function cleanText(value, maxChars) {
  if (typeof value !== 'string') bad();
  const stripped = value.replace(CONTROL_RE, ' ');
  const chars = Array.from(stripped);
  return chars.length > maxChars ? chars.slice(0, maxChars).join('') : stripped;
}

/** Remove anything credential-shaped from free text that is allowed to leave the helper. */
function scrub(text) {
  return String(text)
    .replace(CONTROL_RE, ' ')
    .replace(/eyJ[A-Za-z0-9_-]{8,}(?:\.[A-Za-z0-9_-]{4,}){0,2}/g, '[redacted]')
    .replace(/[A-Za-z0-9+/=_-]{120,}/g, '[redacted]');
}

// Apple's picture addresses can run past the blob limit (some artists' banners do), so their paths are left out of it.
const ARTWORK_PATH_RE = /https:\/\/[a-z0-9-]+\.mzstatic\.com\/[A-Za-z0-9+/=_.{}-]*/g;

// Lists of cards, where a missing item only hides a card. Never songs: a playlist read with one left out could later be
// written back without it.
const CARD_ROW_TYPES = ['library-albums', 'library-artists', 'library-playlists'];

function looksSecret(text) {
  return JWT_LIKE_RE.test(text) || LONG_BLOB_RE.test(String(text).replace(ARTWORK_PATH_RE, ''));
}

function artworkUrl(value) {
  if (value === null) return null;
  if (typeof value !== 'string' || value.length > 512) bad();
  let u;
  try {
    u = new URL(value);
  } catch (_) {
    return bad();
  }
  if (u.protocol !== 'https:' || u.username || u.password || u.port) bad();
  if (!/^(?:[a-z0-9-]+\.)*mzstatic\.com$/.test(u.hostname)) bad();
  return u.href;
}

// The song playing keeps its event when its picture address is refused: only the picture is dropped. A whole refused
// nowPlaying would leave a playing song reported as never started.
function pictureOrNone(value) {
  try {
    return artworkUrl(value);
  } catch (_) {
    return null;
  }
}

// The closed Home/Library browse list. Every shape names one GET endpoint; the helper builds its path and query from
// these validated fields, so no path, URL, arbitrary query parameter or credential can cross the bridge.
const BROWSE_COMMON_OPTIONAL = ['limit', 'offset', 'language'];
const BROWSE_SPECS = {
  recommendations: { required: [], optional: [], maxLimit: 2, defaultLimit: 2 },
  recommendationContents: { required: ['id'], optional: [], maxLimit: 10, defaultLimit: 10 },
  recentPlayed: { required: [], optional: [], maxLimit: 10, defaultLimit: 10 },
  recentTracks: { required: [], optional: [], maxLimit: 30, defaultLimit: 10 },
  heavyRotation: { required: [], optional: [], maxLimit: 8, defaultLimit: 8 },
  recentlyAdded: { required: [], optional: [], maxLimit: 25, defaultLimit: 25 },
  librarySongs: { required: [], optional: [], maxLimit: 25, defaultLimit: 25 },
  libraryAlbums: { required: [], optional: [], maxLimit: 25, defaultLimit: 25 },
  libraryArtists: { required: [], optional: [], maxLimit: 25, defaultLimit: 25 },
  libraryPlaylists: { required: [], optional: [], maxLimit: 25, defaultLimit: 25 },
  libraryPlaylistTracks: { required: ['id'], optional: [], maxLimit: 100, defaultLimit: 25 },
  libraryAlbumTracks: { required: ['id'], optional: [], maxLimit: 100, defaultLimit: 25 },
  libraryArtistAlbums: { required: ['id'], optional: [], maxLimit: 100, defaultLimit: 25 },
  catalogAlbumTracks: { required: ['storefront', 'id'], optional: [], maxLimit: 100, defaultLimit: 25 },
  catalogArtistAlbums: { required: ['storefront', 'id'], optional: [], maxLimit: 100, defaultLimit: 25 },
  catalogPlaylistTracks: { required: ['storefront', 'id'], optional: [], maxLimit: 100, defaultLimit: 25 },
  favoriteTracks: { required: [], optional: [], maxLimit: 100, defaultLimit: 25 },
  genres: { required: ['storefront'], optional: [], maxLimit: 20, defaultLimit: 20 },
  charts: { required: ['storefront'], optional: ['genre'], maxLimit: 200, defaultLimit: 10 },
};
const BROWSE_SHAPES = Object.keys(BROWSE_SPECS);

function browseId(value) {
  if (
    typeof value !== 'string' ||
    value.length < 1 ||
    value.length > 128 ||
    value.includes('..') ||
    !/^[A-Za-z0-9._-]+$/.test(value) ||
    !/[A-Za-z0-9]/.test(value)
  ) {
    bad();
  }
  return value;
}

// A station id. Every one starts with `ra.`.
function stationId(value) {
  if (!browseId(value).startsWith('ra.')) bad();
  return value;
}

// The closed list of what `favoriteAdd` and `favoriteRemove` can name in the listener's Apple Music favorites. One item per command.
const FAVORITE_TYPES = ['songs', 'albums', 'playlists', 'artists'];
// What `libraryAdd` can save, and the most items any write names.
const LIBRARY_TYPES = ['songs', 'albums'];
const MAX_WRITE_ITEMS = 100;
const MAX_PLAYLIST_NAME = 100;
const MAX_PLAYLIST_DESCRIPTION = 4000;
const MAX_PLAYLIST_ORDER = 500;

function favoriteItem(p) {
  exactKeys(p, ['type', 'id']);
  const type = oneOf(p.type, FAVORITE_TYPES);
  const id = browseId(p.id);
  if (id.length > 64) bad();
  return { type, id };
}
function writeIds(value, min) {
  if (!Array.isArray(value) || value.length < min || value.length > MAX_WRITE_ITEMS) bad();
  return value.map((id) => {
    if (browseId(id).length > 64) bad();
    return id;
  });
}
function playlistName(value) {
  if (typeof value !== 'string' || value.trim() !== value || value === '' || /[\u0000-\u001f\u007f-\u009f]/.test(value)) bad();
  if (Array.from(value).length > MAX_PLAYLIST_NAME) bad();
  return value;
}

// The playlist's own text, sent back unchanged with a new name. Line breaks and tabs are part of it.
function playlistDescription(value) {
  if (typeof value !== 'string' || /[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f-\u009f]/.test(value)) bad();
  if (Array.from(value).length > MAX_PLAYLIST_DESCRIPTION) bad();
  return value;
}

// ---------- commands (host -> helper) ----------

const EMPTY_OPS = ['authorize', 'signOut', 'play', 'pause', 'next', 'previous', 'getState', 'retryCdm'];

const COMMAND_VALIDATORS = {
  configure(p) {
    // The host's own token is the fallback for the web player's (lib/webtoken.js), so it may be missing.
    exactKeys(p, [], ['developerToken', 'appName', 'appBuild']);
    const out = {};
    if (p.developerToken !== undefined) {
      if (typeof p.developerToken !== 'string' || p.developerToken.length > 4096) bad();
      out.developerToken = matching(p.developerToken, TOKEN_RE);
    }
    out.appName = p.appName === undefined ? 'Banana' : matching(p.appName, APP_NAME_RE);
    out.appBuild = p.appBuild === undefined ? '0' : matching(p.appBuild, APP_BUILD_RE);
    return out;
  },
  setQueue(p) {
    exactKeys(p, ['ids'], ['startIndex']);
    if (!Array.isArray(p.ids) || p.ids.length < 1 || p.ids.length > MAX_IDS) bad();
    const ids = p.ids.map((id) => matching(id, ID_RE));
    const out = { ids };
    if (p.startIndex !== undefined) out.startIndex = inRangeInt(p.startIndex, 0, ids.length - 1);
    return out;
  },
  // The song that follows the playing one by itself, or null to take it back.
  prepareNext(p) {
    exactKeys(p, ['id']);
    return { id: p.id === null ? null : matching(p.id, ID_RE) };
  },
  seek(p) {
    exactKeys(p, ['s']);
    return { s: inRangeNumber(p.s, 0, 86400) };
  },
  volume(p) {
    exactKeys(p, ['level']);
    return { level: inRangeNumber(p.level, 0, 1) };
  },
  // The output device: null follows the Windows default, else the device's Windows name and its place among namesakes.
  output(p) {
    exactKeys(p, ['seq', 'device']);
    const out = { seq: inRangeInt(p.seq, 0, 0xffffffff), device: null };
    if (p.device !== null) {
      exactKeys(p.device, ['name', 'nth', 'of']);
      const name = p.device.name;
      if (typeof name !== 'string' || !name || Buffer.byteLength(name, 'utf8') > 480 || HAS_CONTROL_RE.test(name)) bad();
      const of = inRangeInt(p.device.of, 1, 32);
      out.device = { name, nth: inRangeInt(p.device.nth, 0, of - 1), of };
    }
    return out;
  },
  // Ten gains in dB, one for each band of web/equalizer.js. All zero is flat.
  equalizer(p) {
    exactKeys(p, ['bands']);
    if (!Array.isArray(p.bands) || p.bands.length !== 10) bad();
    return { bands: p.bands.map((db) => inRangeNumber(db, -12, 12)) };
  },
  // The two bitrates MusicKit has (MusicKit.PlaybackBitrate).
  quality(p) {
    exactKeys(p, ['kbps']);
    if (p.kbps !== 64 && p.kbps !== 256) bad();
    return { kbps: p.kbps };
  },
  apiRequest(p) {
    exactKeys(p, ['path'], ['params']);
    if (typeof p.path !== 'string' || p.path.length > 256 || p.path.includes('..')) bad();
    const out = { path: matching(p.path, API_PATH_RE) };
    if (p.params !== undefined) {
      if (!plainObject(p.params)) bad();
      const keys = Object.keys(p.params);
      if (keys.length > 16) bad();
      const params = {};
      for (const k of keys) {
        matching(k, PARAM_KEY_RE);
        const v = p.params[k];
        if (typeof v === 'string') {
          if (v.length > 256 || HAS_CONTROL_RE.test(v)) bad();
        } else if (typeof v === 'number') {
          inRangeNumber(v, -1e9, 1e9);
        } else if (typeof v !== 'boolean') {
          bad();
        }
        params[k] = v;
      }
      out.params = params;
    }
    return out;
  },
  browseRequest(p) {
    if (!plainObject(p) || typeof p.shape !== 'string' || !Object.prototype.hasOwnProperty.call(BROWSE_SPECS, p.shape)) bad();
    const spec = BROWSE_SPECS[p.shape];
    exactKeys(p, ['shape', ...spec.required], [...spec.optional, ...BROWSE_COMMON_OPTIONAL]);
    const out = { shape: p.shape, id: undefined, storefront: undefined, genre: undefined };
    if (spec.required.includes('id')) out.id = browseId(p.id);
    if (spec.required.includes('storefront')) out.storefront = matching(p.storefront, STOREFRONT_RE);
    if (spec.optional.includes('genre') && p.genre !== undefined) out.genre = browseId(p.genre);
    out.limit = p.limit === undefined ? spec.defaultLimit : inRangeInt(p.limit, 1, spec.maxLimit);
    out.offset = p.offset === undefined ? 0 : inRangeInt(p.offset, 0, MAX_BROWSE_OFFSET);
    if (p.language !== undefined) {
      if (typeof p.language !== 'string' || Buffer.byteLength(p.language, 'utf8') > MAX_LANGUAGE_BYTES) bad();
      out.language = matching(p.language, LANGUAGE_RE);
    }
    // Normalised key order: shape, id?, storefront?, genre?, limit, offset, language?.
    const clean = { shape: out.shape };
    if (out.id !== undefined) clean.id = out.id;
    if (out.storefront !== undefined) clean.storefront = out.storefront;
    if (out.genre !== undefined) clean.genre = out.genre;
    clean.limit = out.limit;
    clean.offset = out.offset;
    if (out.language !== undefined) clean.language = out.language;
    return clean;
  },
  songLyrics(p) {
    exactKeys(p, ['storefront', 'id']);
    const id = browseId(p.id);
    if (id.length > 64) bad();
    return { storefront: matching(p.storefront, STOREFRONT_RE), id };
  },
  stationTracks(p) {
    exactKeys(p, ['id']);
    return { id: stationId(p.id) };
  },
  favoriteAdd: favoriteItem,
  favoriteRemove: favoriteItem,
  playlistAdd(p) {
    exactKeys(p, ['id', 'songs']);
    return { id: browseId(p.id), songs: writeIds(p.songs, 1) };
  },
  playlistCreate(p) {
    exactKeys(p, ['name', 'songs']);
    return { name: playlistName(p.name), songs: writeIds(p.songs, 0) };
  },
  playlistRemoveSong(p) {
    exactKeys(p, ['id', 'song']);
    return { id: browseId(p.id), song: browseId(p.song) };
  },
  playlistRename(p) {
    exactKeys(p, ['id', 'name'], ['description', 'isPublic']);
    const out = { id: browseId(p.id), name: playlistName(p.name) };
    if (p.description !== undefined) out.description = playlistDescription(p.description);
    if (p.isPublic !== undefined) out.isPublic = boolean(p.isPublic);
    return out;
  },
  playlistDelete(p) {
    exactKeys(p, ['id']);
    return { id: browseId(p.id) };
  },
  // The whole playlist in its new order. `videos` are the places of the music videos in it, in rising order.
  playlistReorder(p) {
    exactKeys(p, ['id', 'entries', 'videos']);
    if (!Array.isArray(p.entries) || p.entries.length < 2 || p.entries.length > MAX_PLAYLIST_ORDER) bad();
    if (!Array.isArray(p.videos) || p.videos.length > p.entries.length) bad();
    const videos = p.videos.map((at, i) => inRangeInt(at, i ? p.videos[i - 1] + 1 : 0, p.entries.length - 1));
    return { id: browseId(p.id), entries: p.entries.map(browseId), videos };
  },
  libraryAdd(p) {
    exactKeys(p, ['type', 'ids']);
    return { type: oneOf(p.type, LIBRARY_TYPES), ids: writeIds(p.ids, 1) };
  },
};
for (const op of EMPTY_OPS) {
  COMMAND_VALIDATORS[op] = (p) => {
    exactKeys(p, []);
    return {};
  };
}
const COMMAND_OPS = Object.keys(COMMAND_VALIDATORS);

/**
 * Parse one NDJSON line from the host.
 * ok:   { ok:true, id, op, payload }
 * fail: { ok:false, code, id? }   (id is present when the envelope was readable)
 */
function parseCommand(line) {
  if (typeof line !== 'string') return { ok: false, code: 'bad-json' };
  if (Buffer.byteLength(line, 'utf8') > MAX_COMMAND_BYTES) return { ok: false, code: 'too-large' };
  let env;
  try {
    env = JSON.parse(line);
  } catch (_) {
    return { ok: false, code: 'bad-json' };
  }
  if (!plainObject(env)) return { ok: false, code: 'bad-envelope' };
  const idOk = Number.isInteger(env.id) && env.id >= 0 && env.id <= 0xffffffff;
  const id = idOk ? env.id : undefined;
  try {
    exactKeys(env, ['v', 'id', 'op', 'payload']);
  } catch (_) {
    return { ok: false, code: 'bad-envelope', id };
  }
  if (!idOk) return { ok: false, code: 'bad-envelope' };
  if (env.v !== V) return { ok: false, code: 'bad-version', id };
  if (typeof env.op !== 'string' || !Object.prototype.hasOwnProperty.call(COMMAND_VALIDATORS, env.op)) {
    return { ok: false, code: 'unknown-op', id };
  }
  try {
    return { ok: true, id, op: env.op, payload: COMMAND_VALIDATORS[env.op](env.payload) };
  } catch (e) {
    return { ok: false, code: e instanceof Reject ? e.code : 'bad-payload', id };
  }
}

const COMMAND_PREFIX_RE = /^\{"v":1,"id":(0|[1-9][0-9]{0,9}),"op":"/;

/**
 * The id of a command line, read without parsing it: only the fixed start the host writes (`{"v":1,"id":<n>,"op":"`) is looked
 * at, in at most the first 40 characters, so the cost does not depend on the line. For refusing a command that is not parsed at
 * all (rate limiting), so the refusal can still say which command it answers. Anything else gives undefined.
 */
function peekCommandId(line) {
  if (typeof line !== 'string') return undefined;
  const m = COMMAND_PREFIX_RE.exec(line.slice(0, 40));
  if (!m) return undefined;
  const id = Number(m[1]);
  return id <= 0xffffffff ? id : undefined;
}

// ---------- events (helper -> host) ----------

function itemShape(item, withAlbum) {
  exactKeys(item, withAlbum ? ['id', 'title', 'artist', 'album', 'durationMs', 'artworkUrl'] : ['id', 'title', 'artist', 'durationMs']);
  const out = {
    id: matching(item.id, ID_RE),
    title: cleanText(item.title, 300),
    artist: cleanText(item.artist, 200),
    durationMs: inRangeInt(item.durationMs, 0, 86400000),
  };
  if (withAlbum) {
    out.album = cleanText(item.album, 300);
    out.artworkUrl = pictureOrNone(item.artworkUrl);
  }
  return out;
}

// Order of keys in the output follows the schema, so lines are stable.
const EVENT_VALIDATORS = {
  ready(p) {
    exactKeys(p, ['cdm', 'helperVersion', 'electron', 'musickit'], ['reason', 'cdmVersion', 'musickitVersion']);
    const out = {
      cdm: oneOf(p.cdm, CDM_STATES),
      helperVersion: matching(p.helperVersion, VERSION_RE),
      electron: matching(p.electron, VERSION_RE),
      musickit: oneOf(p.musickit, MUSICKIT_STATES),
    };
    if (p.reason !== undefined) out.reason = oneOf(p.reason, CDM_REASONS);
    if (p.cdmVersion !== undefined) out.cdmVersion = matching(p.cdmVersion, VERSION_RE);
    if (p.musickitVersion !== undefined) out.musickitVersion = matching(p.musickitVersion, VERSION_RE);
    return out;
  },
  authStatus(p) {
    exactKeys(p, ['configured', 'state'], ['reason']);
    const out = { configured: boolean(p.configured), state: oneOf(p.state, AUTH_STATES) };
    if (p.reason !== undefined) out.reason = oneOf(p.reason, AUTH_REASONS);
    return out;
  },
  token(p) {
    exactKeys(p, ['source'], ['expiresInS']);
    const out = { source: oneOf(p.source, TOKEN_SOURCES) };
    if (p.expiresInS !== undefined) out.expiresInS = inRangeInt(p.expiresInS, 0, MAX_TOKEN_LIFETIME_S);
    return out;
  },
  signInWindow(p) {
    exactKeys(p, ['state']);
    return { state: oneOf(p.state, WINDOW_STATES) };
  },
  outputStatus(p) {
    exactKeys(p, ['seq', 'ok']);
    return { seq: inRangeInt(p.seq, 0, 0xffffffff), ok: boolean(p.ok) };
  },
  state(p) {
    exactKeys(p, ['playback', 'volume', 'index']);
    return {
      playback: oneOf(p.playback, PLAYBACK_STATES),
      volume: inRangeNumber(p.volume, 0, 1),
      index: inRangeInt(p.index, -1, MAX_QUEUE_ITEMS),
    };
  },
  nowPlaying(p) {
    if (plainObject(p) && p.id === null) {
      exactKeys(p, ['id']);
      return { id: null };
    }
    return itemShape(p, true);
  },
  time(p) {
    exactKeys(p, ['s'], ['durationS']);
    const out = { s: inRangeNumber(p.s, 0, 86400) };
    if (p.durationS !== undefined) out.durationS = inRangeNumber(p.durationS, 0, 86400);
    return out;
  },
  queue(p) {
    exactKeys(p, ['index', 'items']);
    if (!Array.isArray(p.items) || p.items.length > MAX_QUEUE_ITEMS) bad();
    return { index: inRangeInt(p.index, -1, MAX_QUEUE_ITEMS), items: p.items.map((it) => itemShape(it, false)) };
  },
  error(p) {
    exactKeys(p, ['code', 'message']);
    return { code: oneOf(p.code, ERROR_CODES), message: scrub(cleanText(p.message, 200)).slice(0, 200) };
  },
  apiResult(p) {
    exactKeys(p, ['ok'], ['status', 'data', 'code']);
    const out = { ok: boolean(p.ok) };
    if (p.status !== undefined) out.status = inRangeInt(p.status, 0, 999);
    if (p.code !== undefined) out.code = oneOf(p.code, ERROR_CODES);
    if (p.data !== undefined) {
      jsonSafe(p.data, 0);
      out.data = p.data;
    }
    return out;
  },
};
const EVENT_OPS = Object.keys(EVENT_VALIDATORS);
// Events the page may send. `ready`, `token` and `signInWindow` are composed by the main process. `musickit` is internal to the helper.
const PAGE_EVENT_OPS = ['authStatus', 'state', 'nowPlaying', 'time', 'queue', 'error', 'apiResult', 'musickit', 'outputStatus'];

function jsonSafe(value, depth) {
  if (depth > 24) bad();
  if (value === null || typeof value === 'boolean' || typeof value === 'string') return;
  if (typeof value === 'number') {
    if (!Number.isFinite(value)) bad();
    return;
  }
  if (Array.isArray(value)) {
    for (const v of value) jsonSafe(v, depth + 1);
    return;
  }
  if (plainObject(value)) {
    for (const k of Object.keys(value)) jsonSafe(value[k], depth + 1);
    return;
  }
  bad();
}

/**
 * Validate and encode one event for the host. Returns { ok:true, line } (no trailing newline)
 * or { ok:false, code }. Events that look like they carry a credential are never encoded.
 */
function encodeEvent(op, payload, replyTo) {
  if (!Object.prototype.hasOwnProperty.call(EVENT_VALIDATORS, op)) return { ok: false, code: 'bad-event' };
  let clean;
  try {
    clean = EVENT_VALIDATORS[op](payload);
  } catch (_) {
    return { ok: false, code: 'bad-event' };
  }
  const env = { v: V, op, payload: clean };
  if (replyTo !== undefined && replyTo !== null) {
    if (!Number.isInteger(replyTo) || replyTo < 0 || replyTo > 0xffffffff) return { ok: false, code: 'bad-event' };
    env.replyTo = replyTo;
  }
  let line;
  try {
    line = JSON.stringify(env);
  } catch (_) {
    return { ok: false, code: 'bad-event' };
  }
  if (Buffer.byteLength(line, 'utf8') > MAX_EVENT_BYTES) {
    return { ok: false, code: op === 'apiResult' ? 'response-too-large' : 'too-large' };
  }
  // A filtered apiResult gets its own code, so the host can tell filtering from a malformed event.
  if (!looksSecret(line)) return { ok: true, line };
  if (op !== 'apiResult') return { ok: false, code: 'bad-event' };
  // One refused item of a list is left out, so it does not take the rest of the page with it. What is sent is checked again.
  const rows = clean.data && clean.data.data;
  if (Array.isArray(rows)) {
    const kept = rows.filter((row) => !CARD_ROW_TYPES.includes(row && row.type) || !looksSecret(JSON.stringify(row)));
    if (kept.length > 0 && kept.length < rows.length) {
      line = JSON.stringify({ ...env, payload: { ...clean, data: { ...clean.data, data: kept } } });
      if (!looksSecret(line)) return { ok: true, line, withheld: rows.length - kept.length };
    }
  }
  return { ok: false, code: 'response-filtered' };
}

/** Validate an event from the page (already JSON.parsed): { op, payload, replyTo? }. */
function parsePageEvent(raw) {
  if (typeof raw !== 'string') return { ok: false, code: 'bad-event' };
  if (Buffer.byteLength(raw, 'utf8') > MAX_EVENT_BYTES) return { ok: false, code: 'too-large' };
  let ev;
  try {
    ev = JSON.parse(raw);
  } catch (_) {
    return { ok: false, code: 'bad-json' };
  }
  try {
    exactKeys(ev, ['op', 'payload'], ['replyTo']);
  } catch (_) {
    return { ok: false, code: 'bad-event' };
  }
  if (typeof ev.op !== 'string' || !PAGE_EVENT_OPS.includes(ev.op)) return { ok: false, code: 'bad-event' };
  const replyTo = ev.replyTo;
  if (replyTo !== undefined && !(Number.isInteger(replyTo) && replyTo >= 0 && replyTo <= 0xffffffff)) {
    return { ok: false, code: 'bad-event' };
  }
  if (ev.op === 'musickit') {
    try {
      exactKeys(ev.payload, ['state'], ['version']);
      const out = { state: oneOf(ev.payload.state, MUSICKIT_STATES) };
      if (ev.payload.version !== undefined) out.version = matching(ev.payload.version, VERSION_RE);
      return { ok: true, op: 'musickit', payload: out };
    } catch (_) {
      return { ok: false, code: 'bad-event' };
    }
  }
  return { ok: true, op: ev.op, payload: ev.payload, replyTo };
}

module.exports = {
  V, MAX_COMMAND_BYTES, MAX_EVENT_BYTES, MAX_IDS, MAX_QUEUE_ITEMS,
  COMMAND_OPS, EVENT_OPS, PAGE_EVENT_OPS, ERROR_CODES, PLAYBACK_STATES, BROWSE_SHAPES, FAVORITE_TYPES, LIBRARY_TYPES, MAX_WRITE_ITEMS, MAX_PLAYLIST_NAME,
  MAX_BROWSE_OFFSET, parseCommand, peekCommandId, encodeEvent, parsePageEvent, scrub, looksSecret, cleanText,
};
