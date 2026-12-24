/* ---------- Stations ----------
   A station card plays like any other list of Apple songs: the host asks Apple for the station's next songs, they start as one
   list, and while TOP_UP or fewer of them wait in Up next the station is asked for more, which join the same list. So gaps,
   lyrics, hearts, Next and Previous work as they do for an album. Apple counts every song it names as handed out, so a station
   is asked only for songs that will be queued: one question at a time, never while Repeat is on, and after a question that
   brought nothing only once another song plays. Songs under "Don't recommend" are left out; an answer of only such songs is
   asked again once, and after a second one the station is not asked any more. Everything here is in memory. After a restart of Banana the songs already
   queued play on, and no more are asked for. */

import {AB} from './browse/collections.js';
import {A, PLAY, send, songStarts} from './host.js';
import {BROWSE_LINES} from './logic/appleText.js';
import {WIRE, cleanMix, cleanMixFailed} from './logic/appleWire.js';
import {autoplayAfterStation, stationPicks} from './radio.js';
import {S, song} from './state.js';
import {toast} from './ui/toast.js';

export const TOP_UP = 3;
export const STATION_TIMEOUT_MS = 20000;

/* asked: the one question under way, {id, timer, gen, card, starts} for a click or {id, timer, gen, run} for more songs.
   wish: a card clicked meanwhile, with the count of starts at its click.
   run: the station that plays: {ref, src, list, gen, chosen, seen, ids, joining, triedAt}. */
export const STATION = {asked: null, wish: null, run: null};

const catalogOf = track => track?.identity?.catalog;
const idsWaiting = () => S.up.map(e => catalogOf(song(e.song)));

function ask(ref, more) {
 const id = send(WIRE.in.station, {station: {provider: 'appleMusic', namespace: ref.namespace, kind: ref.kind, id: ref.id}});
 if (!Number.isSafeInteger(id)) return false;
 STATION.asked = {id, gen: AB.gen, ...more, timer: setTimeout(() => settle(id, null, 'appleUnavailable'), STATION_TIMEOUT_MS)};
 return true;
}
function start(card, starts) {
 if (!ask(card.ref, {card, starts})) toast(BROWSE_LINES.stationFailed);
}
/* Play on a station card. */
export function playStation(card) {
 const starts = songStarts.chosen, asked = STATION.asked;
 if (!asked) { start(card, starts); return; }
 // The same card again before its songs are here is the same wish.
 if (asked.card && asked.card.ref.id === card.ref.id) { STATION.wish = null; asked.starts = starts; return; }
 STATION.wish = {card, starts, gen: AB.gen};
}

/* The station gives no more songs. What it gave plays on, and Autoplay may follow it like any other song. dry: this is its last
   song and the listener chose nothing else, so Autoplay starts now. */
function endRun(dry = false) {
 const run = STATION.run;
 STATION.run = null;
 if (!run || songStarts.chosen !== run.chosen || !A.playsFrom(run.src)) return;
 PLAY.bounded = false;
 if (!dry) return;
 toast(BROWSE_LINES.stationEnded);
 autoplayAfterStation();
}
export function cancelStation() { STATION.run = null; STATION.wish = null; }

/* Whether the songs of this question would still be queued. */
function stillWanted(asked) {
 const run = asked.run;
 return run ? STATION.run === run && songStarts.chosen === run.chosen && S.repeat === 'off' : songStarts.chosen === asked.starts;
}

/* The answer to the question with this id: its songs, or the code of what went wrong. */
function settle(id, tracks, code) {
 const asked = STATION.asked;
 if (!asked || asked.id !== id) return;
 clearTimeout(asked.timer);
 STATION.asked = null;
 const current = asked.gen === AB.gen, wish = STATION.wish;
 const picks = tracks && stationPicks(tracks);
 // Apple counts every song it names, so an answer of only blocked songs is asked again once and no more.
 if (tracks?.length && !picks.length && !asked.retried && current && !wish && stillWanted(asked)) {
  const {card, starts, run} = asked;
  if (ask((run || card).ref, {card, starts, run, retried: true})) return;
 }
 STATION.wish = null;
 // The host may show no new queue until the last song is over, so a question that brought nothing is settled here.
 if (current && asked.run) {
  if (asked.retried && !picks?.length) asked.run.done = true;
  more(asked.run, picks);
  if (!wish) stationPump();
 }
 // Something else was started meanwhile, or another station was clicked: the late songs never take over.
 else if (current && !wish && songStarts.chosen === asked.starts) {
  if (picks?.length) begin(asked.card, picks);
  else toast(code === 'empty' ? BROWSE_LINES.stationEmpty : BROWSE_LINES.stationFailed);
 }
 if (wish && wish.gen === AB.gen && songStarts.chosen === wish.starts) start(wish.card, wish.starts);
}
export function onAppleStation(payload) {
 const answer = cleanMix(payload);
 if (answer) settle(answer.request, answer.tracks, 'empty');
}
export function onAppleStationFailed(payload) {
 const answer = cleanMixFailed(payload);
 if (answer) settle(answer.request, null, answer.code);
}

function begin(card, tracks) {
 // Bounded: Autoplay adds nothing of its own while the station brings the next songs.
 const src = {kind: 'station', id: 'station:' + card.ref.id, title: card.title, bounded: true};
 const list = A.startTracks(tracks, src);
 STATION.run = {ref: card.ref, src, list, gen: AB.gen, chosen: songStarts.chosen, seen: false, done: false, ids: new Set(tracks.map(catalogOf)), joining: null, triedAt: null};
}
function more(run, tracks) {
 if (STATION.run !== run) return;
 const here = new Set([catalogOf(song(S.cur?.song)), ...idsWaiting()]);
 const fresh = (tracks || []).filter(track => !here.has(catalogOf(track)));
 if (!fresh.length) { run.triedAt = S.cur?.key ?? null; return; }
 for (const track of fresh) run.ids.add(catalogOf(track));
 run.joining = {id: catalogOf(fresh[0]), at: S.cur?.key};
 A.extendTracks(run.list, fresh);
}

/* Called with every queue the host shows. */
export function stationPump() {
 const run = STATION.run;
 if (!run) return;
 const here = A.playsFrom(run.src);
 // The listener started something else, cleared the queue or took this list back with Undo, or the account ended.
 if (songStarts.chosen !== run.chosen || run.gen !== AB.gen || (run.seen && !here)) { endRun(); return; }
 if (!here || !S.cur) return;
 run.seen = true;
 const waiting = idsWaiting();
 // Songs that were just added show in a later queue than the one they were asked with.
 if (run.joining && !waiting.includes(run.joining.id) && run.joining.at === S.cur.key) return;
 run.joining = null;
 // One message holds only so many songs: with more behind them, there is enough.
 if (S.upMore || S.repeat !== 'off' || STATION.asked) return;
 const left = waiting.filter(id => run.ids.has(id)).length;
 if (left > TOP_UP) return;
 // Autoplay adds nothing to a paused song, so the end waits until it plays again.
 if (run.done || run.triedAt === S.cur.key) { if (!left && (S.playing || S.playPending)) endRun(true); return; }
 if (!ask(run.ref, {run})) run.triedAt = S.cur.key;
}
