/* Development and test fixtures for the multi-service playlist UI. Nothing here is a network client:
   each account is a local state used to exercise the view model until real service adapters land. */
import {SERVICES} from './logic/playlists.js';

const ARTISTS = [
 {id: 'ar.frank-ocean', name: 'Frank Ocean', avatar: ['#2C4A60', '#C7D6E2', '#142330']},
 {id: 'ar.tv-girl', name: 'TV Girl', avatar: ['#8C1C24', '#EFA79F', '#3E0B10']},
 {id: 'ar.cocteau-twins', name: 'Cocteau Twins', avatar: ['#7B4B7C', '#E9D7A8', '#4A2C55']},
 {id: 'ar.mitski', name: 'Mitski', avatar: ['#B5472F', '#6E2418', '#F2D1A5']},
 {id: 'ar.radiohead', name: 'Radiohead', avatar: ['#4A4438', '#E8C547', '#1C1B18']},
 {id: 'ar.deftones', name: 'Deftones', avatar: ['#1A1A1C', '#D8D0C4', '#6B6660']}
];

const ALBUMS = [
 {id: 'al.blonde', title: 'Blonde', artistId: 'ar.frank-ocean', released: '2016-08-20', genre: 'R&B', added: '2026-12-15', cover: ['bands', '#35566B', '#E7DCC8', '#9AB0BF', '#22384A']},
 {id: 'al.french-exit', title: 'French Exit', artistId: 'ar.tv-girl', released: '2014-06-05', genre: 'Indie pop', added: '2026-12-14', cover: ['sunset', '#8C1C24', '#EFA79F', '#3E0B10']},
 {id: 'al.heaven', title: 'Heaven or Las Vegas', artistId: 'ar.cocteau-twins', released: '1990-09-17', genre: 'Dream pop', added: '2026-12-13', cover: ['sunset', '#7B4B7C', '#E9D7A8', '#4A2C55']},
 {id: 'al.cowboy', title: 'Be the Cowboy', artistId: 'ar.mitski', released: '2018-08-17', genre: 'Art pop', added: '2026-12-12', cover: ['orb', '#B5472F', '#6E2418', '#F2D1A5']},
 {id: 'al.in-rainbows', title: 'In Rainbows', artistId: 'ar.radiohead', released: '2007-10-10', genre: 'Alternative', added: '2026-12-11', cover: ['bands', '#1C1B18', '#E8C547', '#F2E8D5', '#B33A2B']},
 {id: 'al.white-pony', title: 'White Pony', artistId: 'ar.deftones', released: '2000-06-20', genre: 'Alternative metal', added: '2026-12-10', cover: ['arch', '#1A1A1C', '#D8D0C4', '#6B6660']}
];

const TRACKS = [
 {key: 'ivy', title: 'Ivy', artistId: 'ar.frank-ocean', albumId: 'al.blonde', sec: 249},
 {key: 'korea', title: 'Korea', artistId: 'ar.deftones', albumId: 'al.white-pony', sec: 203},
 {key: 'lovers-rock', title: 'Lovers Rock', artistId: 'ar.tv-girl', albumId: 'al.french-exit', sec: 213},
 {key: 'two-slow-dancers', title: 'Two Slow Dancers', artistId: 'ar.mitski', albumId: 'al.cowboy', sec: 239},
 {key: 'elite', title: 'Elite', artistId: 'ar.deftones', albumId: 'al.white-pony', sec: 241},
 {key: 'heaven', title: 'Heaven or Las Vegas', artistId: 'ar.cocteau-twins', albumId: 'al.heaven', sec: 297},
 {key: '15-step', title: '15 Step', artistId: 'ar.radiohead', albumId: 'al.in-rainbows', sec: 238},
 {key: 'futura-free', title: 'Futura Free', artistId: 'ar.frank-ocean', albumId: 'al.blonde', sec: 564},
 {key: 'nobody', title: 'Nobody', artistId: 'ar.mitski', albumId: 'al.cowboy', sec: 193},
 {key: 'weird-fishes', title: 'Weird Fishes/Arpeggi', artistId: 'ar.radiohead', albumId: 'al.in-rainbows', sec: 318},
 {key: 'white-ferrari', title: 'White Ferrari', artistId: 'ar.frank-ocean', albumId: 'al.blonde', sec: 248},
 {key: 'cherry-funk', title: 'Cherry-Coloured Funk', artistId: 'ar.cocteau-twins', albumId: 'al.heaven', sec: 192},
 {key: 'louise', title: 'Louise', artistId: 'ar.tv-girl', albumId: 'al.french-exit', sec: 194}
];
const LETTER = {apple: 'a', spotify: 'p', soundcloud: 's'};
const copy = (service, key) => 'fx.' + LETTER[service] + '.' + key;
const fill = (service, count, offset = 0) => Array.from({length: count}, (_, i) => copy(service, TRACKS[(i + offset) % TRACKS.length].key));

const GOLDEN = ['ivy', 'lovers-rock', 'heaven', 'nobody', 'weird-fishes', 'white-ferrari', 'cherry-funk', 'louise', 'two-slow-dancers'];
const EVERYTHING = [
 ['apple', 'ivy'], ['apple', 'korea'], ['apple', 'lovers-rock'], ['spotify', 'two-slow-dancers'],
 ['soundcloud', 'elite'], ['apple', 'heaven'], ['spotify', '15-step'], ['soundcloud', 'futura-free']
];
const LATE_NIGHT = [
 ['spotify', 'futura-free'], ['spotify', 'two-slow-dancers'], ['spotify', '15-step'], ['spotify', 'white-ferrari'],
 ['soundcloud', 'elite'], ['soundcloud', 'cherry-funk'], ['soundcloud', 'louise']
];

const PLAYLISTS = [
 {id: 'pl.golden-hour', title: 'Golden Hour', source: 'apple', cover: ['sunset', '#E8875A', '#FEDD8A', '#3E2D55'], songIds: GOLDEN.map(k => copy('apple', k))},
 {id: 'pl.late-night-mix', title: 'Late night mix', source: 'banana', cover: ['orb', '#2A3A5A', '#0E1930', '#8FC3F0'], songIds: LATE_NIGHT.map(([s, k]) => copy(s, k))},
 {id: 'pl.car-singalongs', title: 'Car singalongs', source: 'spotify', cover: ['slope', '#F2C94C', '#3B2418', '#D9534F'], songIds: fill('spotify', 22, 1)},
 {id: 'pl.night-drive', title: 'Night Drive', source: 'spotify', cover: ['orb', '#2A2548', '#15112C', '#F2A38A'], songIds: fill('spotify', 7, 4)},
 {id: 'pl.everything-i-love', title: 'Everything I love', source: 'banana', cover: ['slope', '#4B263D', '#7E3A57', '#FFD23F'], songIds: EVERYTHING.map(([s, k]) => copy(s, k))},
 {id: 'pl.bedroom-demos', title: 'Bedroom demos', source: 'soundcloud', cover: ['slope', '#D8C8AB', '#3A2A22', '#A58C6B'], songIds: fill('soundcloud', 8, 2)},
 {id: 'pl.metalcore-essentials', title: 'Metalcore essentials', source: 'spotify', cover: ['arch', '#18191C', '#D6D0C6', '#5E5953'], songIds: fill('spotify', 30, 3)},
 {id: 'pl.heavy-rotation', title: 'Heavy rotation', source: 'apple', cover: ['bands', '#2F3D4F', '#C63D2F', '#D8DEE6', '#1A2330'], songIds: fill('apple', 6, 5)},
 {id: 'pl.shoegaze-haze', title: 'Shoegaze haze', source: 'spotify', cover: ['sunset', '#8A6BB0', '#E8C6F2', '#5C477E'], songIds: fill('spotify', 15, 6)},
 {id: 'pl.sunday-slow', title: 'Sunday slow', source: 'apple', cover: ['bands', '#42566B', '#CDBBA0', '#7E9DBE', '#2C3B4D'], songIds: fill('apple', 12, 7)},
 {id: 'pl.deep-focus', title: 'Deep focus', source: 'apple', cover: ['orb', '#1F3030', '#101C1C', '#7FD4D0'], songIds: fill('apple', 18, 8)},
 {id: 'pl.rainy-bus-rides', title: 'Rainy bus rides', source: 'spotify', cover: ['bands', '#2E4052', '#A7C0D2', '#5A7D97', '#1D2A37'], songIds: fill('spotify', 9, 9)},
 {id: 'pl.underground-finds', title: 'Underground finds', source: 'soundcloud', cover: ['arch', '#1F3B46', '#E68B50', '#1F3B46'], songIds: fill('soundcloud', 14, 10)},
 {id: 'pl.mixes-to-keep', title: 'Mixes to keep', source: 'soundcloud', cover: ['slope', '#3D5A73', '#724A68', '#F2C14E'], songIds: fill('soundcloud', 6, 11)},
 {id: 'pl.2016-throwback', title: '2016 throwback', source: 'spotify', cover: ['orb', '#3A2538', '#E07A7A', '#F6B8A5'], songIds: fill('spotify', 25, 12)}
];

const ORDER = [
 'pl.golden-hour', 'pl.late-night-mix', 'pl.car-singalongs', 'pl.night-drive', 'pl.everything-i-love',
 'pl.bedroom-demos', 'pl.metalcore-essentials', 'pl.heavy-rotation', 'pl.shoegaze-haze', 'pl.sunday-slow',
 'pl.deep-focus', 'pl.rainy-bus-rides', 'pl.underground-finds', 'pl.mixes-to-keep', 'pl.2016-throwback'
];

function buildLibrary() {
 const songs = [];
 const albums = ALBUMS.map(a => ({...a, songIds: TRACKS.filter(t => t.albumId === a.id).map(t => copy('apple', t.key))}));
 for (const service of SERVICES) {
  for (const track of TRACKS) {
   const id = copy(service, track.key);
   songs.push({
    id, title: track.title, artistId: track.artistId, albumId: track.albumId, durationMs: track.sec * 1000,
    identity: service === 'apple' ? {catalog: id} : {[service]: id}, service, serviceId: service + ':' + track.key
   });
  }
 }
 const syncedAt = new Date().toISOString();
 const playlists = PLAYLISTS.map(p => ({
  ...p, cover: p.cover.slice(), songIds: p.songIds.slice(),
  ...(p.source === 'banana' ? {} : {syncedAt})
 }));
 const played = {};
 ORDER.forEach((id, i) => { played[id] = 1000 - i; });
 const recent = ['ivy', 'lovers-rock', 'heaven', 'nobody', 'two-slow-dancers', '15-step'].map(k => copy('apple', k));
 return {library: {demo: false, local: false, artists: ARTISTS.map(a => ({...a, avatar: a.avatar.slice()})), albums, songs, playlists, related: {}}, played, recent};
}

function allAccounts() {
 return {
  apple: {status: 'connected', account: 'alex', likedIds: ['fx.a.ivy', 'fx.a.lovers-rock', 'fx.a.heaven']},
  spotify: {status: 'connected', account: 'alex', likedIds: ['fx.p.two-slow-dancers', 'fx.p.15-step']},
  soundcloud: {status: 'connected', account: 'sam', likedIds: ['fx.s.elite', 'fx.s.futura-free']}
 };
}
const cloneAccounts = accounts => Object.fromEntries(Object.entries(accounts).map(([id, a]) => [id, {...a, likedIds: (a.likedIds || []).slice()}]));

/* Named scenarios used by tests and local visual checks. They are never shown as a switch in the sidebar. */
export const FIXTURES = ['all', 'grouped', 'grouped-collapsed', 'filtered', 'spotify-failed', 'spotify-failed-grouped', 'nothing', 'single'];

export function fixtureByName(name) {
 if (!FIXTURES.includes(name)) throw new Error('unknown playlist fixture: ' + name);
 const base = buildLibrary();
 const accounts = cloneAccounts(allAccounts());
 let prefs = {};
 if (name === 'grouped') prefs = {plGroup: true};
 else if (name === 'grouped-collapsed') prefs = {plGroup: true, plCollapsed: {apple: true, spotify: true}};
 else if (name === 'filtered') prefs = {plService: 'spotify'};
 else if (name === 'spotify-failed' || name === 'spotify-failed-grouped') {
  accounts.spotify.status = 'syncFailed';
  const stale = new Date(Date.now() - 26 * 60 * 60 * 1000).toISOString();
  for (const p of base.library.playlists) if (p.source === 'spotify') p.syncedAt = stale;
  if (name === 'spotify-failed-grouped') prefs = {plGroup: true};
 } else if (name === 'nothing') {
  for (const id of SERVICES) accounts[id].status = 'disconnected';
 } else if (name === 'single') {
  accounts.spotify.status = 'disconnected';
  accounts.soundcloud.status = 'disconnected';
  const byId = new Map(base.library.songs.map(s => [s.id, s]));
  base.library.playlists = base.library.playlists.filter(p => p.source === 'apple' || (p.source === 'banana' && p.songIds.some(id => byId.get(id) && byId.get(id).service === 'apple')));
 }
 return {name, accounts, prefs, ...base};
}
