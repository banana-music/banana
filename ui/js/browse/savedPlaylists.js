// Match saved playlist metadata to cards that belong to the current account.

import {cleanSavedApplePlaylists, resolveSavedCard, savedAppleRows, savedCatalogId, savedMetaMatches} from '../logic/appleLibrary.js';
import {cleanGenre, cleanRef, genreFromSubtitle, isCatalogId, sameRef} from '../logic/appleWire.js';
import {APPLE_SAVED_KEY, save, store} from '../state.js';
import {AB, cardOrigin, sideItems} from './collections.js';

/* ---------- Saved catalog playlists ----------
   The page keeps a bounded Banana-owned list of catalog playlist metadata for this Apple account session, joined to the
   sidebar by live cards in this run. No host reference is stored on disk: references can be reused for another playlist
   after a restart, so savedRefs remembers one only in memory while this run issued it and a live card confirms the supplied
   title/subtitle. The sidebar rows are the live library rows when the same reference is already there, else the saved
   records with a matched live cover and any reference issued in this run. */
export const savedRefs = new Map();
export const isCatalogPlaylist = ref => !!ref && ref.namespace === 'catalog' && ref.kind === 'playlist';
export function savedRecords() {
 const raw = Array.isArray(store.appleSaved) ? store.appleSaved : [];
 const clean = cleanSavedApplePlaylists(raw);
 if (JSON.stringify(clean) !== JSON.stringify(raw)) { store.appleSaved = clean; save(); }
 const keep = new Set(clean.map(r => r.id));
 for (const id of [...savedRefs.keys()]) if (!keep.has(id)) savedRefs.delete(id);
 return clean;
}
export function appleSavedRecords() { return savedRecords().slice(); }
export function clearSavedSession() {
 savedRefs.clear();
 if (store.appleSaved.length) store.appleSaved = [];
 // Remove the session key directly: write() saves localStorage first, so a full localStorage could keep the old list.
 try { if (typeof sessionStorage !== 'undefined') sessionStorage.removeItem(APPLE_SAVED_KEY); } catch { /* blocked storage */ }
}
export function livePlaylistCards() {
 const cards = [];
 for (const entry of AB.cols.values()) {
  for (const it of entry.items) {
   if (it.kind === 'card' && it.ref && it.ref.kind === 'playlist') cards.push(it);
   else if (it.kind === 'shelf') for (const x of it.items) if (x.kind === 'card' && x.ref && x.ref.kind === 'playlist') cards.push(x);
  }
 }
 return cards;
}
export function relinkSaved() {
 const records = savedRecords();
 if (!records.length) return false;
 const cards = livePlaylistCards();
 let changed = false;
 for (const rec of records) {
  const bound = savedRefs.get(rec.id) || null;
  const match = resolveSavedCard(rec, bound, cards);
  if (!match) continue;
  const ref = cleanRef(match.ref || (match.card && match.card.ref));
  if (ref && (!bound || !sameRef(bound, ref))) savedRefs.set(rec.id, ref);
  if (!isCatalogId(rec.catalogId) && match.card && isCatalogId(match.card.catalogId)) { rec.catalogId = match.card.catalogId; changed = true; }
  if (!rec.genre) { const genre = cleanGenre(match.card.genre) || genreFromSubtitle(match.card.subtitle); if (genre) { rec.genre = genre; changed = true; } }
  if (rec.trackCount == null && Number.isInteger(match.card.trackCount) && match.card.trackCount > 0) { rec.trackCount = match.card.trackCount; changed = true; }
 }
 if (changed) { store.appleSaved = cleanSavedApplePlaylists(records); save(); }
 return changed;
}
function catalogIdForRef(ref) {
 const clean = cleanRef(ref);
 if (!isCatalogPlaylist(clean)) return null;
 for (const card of livePlaylistCards()) {
  if (sameRef(cleanRef(card.ref), clean) && isCatalogId(card.catalogId)) return card.catalogId;
 }
 for (const rec of savedRecords()) {
  const stable = savedCatalogId(rec);
  if (stable && sameRef(cleanRef(savedRefs.get(rec.id) || null), clean)) return stable;
 }
 return null;
}
export function playlistSaveInfo(x) {
 if (!x) return null;
 if (x.collection) {
  const ref = cleanRef(x.collection);
  if (!isCatalogPlaylist(ref)) return null;
  return {ref, title: typeof x.title === 'string' ? x.title : '', subtitle: typeof x.sub === 'string' ? x.sub : null, genre: x.genre, trackCount: x.trackCount ?? null, catalogId: catalogIdForRef(ref)};
 }
 const it = x.item;
 if (!it || it.kind !== 'card' || !it.ref || it.ref.kind !== 'playlist') return null;
 const ref = cleanRef(it.ref);
 if (!isCatalogPlaylist(ref)) return null;
 return {ref, title: it.title, subtitle: it.subtitle || null, genre: it.genre, trackCount: Number.isInteger(it.trackCount) ? it.trackCount : null, catalogId: isCatalogId(it.catalogId) ? it.catalogId : null};
}

export function savedRowsFor(entry) {
 const records = savedRecords();
 if (!records.length) return [];
 const cards = livePlaylistCards();
 const liveLibCards = entry && entry.state === 'done' ? sideItems(entry) : [];
 const rows = savedAppleRows(records, savedRefs, cards, AB.played);
 return rows.filter(row => {
  const rec = records.find(r => r.id === row.id);
  // Only the same live library card hides a saved row; a same-named unrelated card never does.
  return !liveLibCards.some(card => row.ref && sameRef(row.ref, card.ref) && savedMetaMatches(rec, card));
 });
}
/* The live card object and owning entry for a resolved card: keep the real item so cardOrigin names the feed that owns
   it (stale recovery refreshes that feed), falling back to a ref scan if identity was lost. */
function cardOwner(card, ref) {
 for (const entry of AB.cols.values()) {
  for (const it of entry.items) {
   if (it === card) return {entry, card: it};
   if (it.kind === 'shelf') for (const x of it.items) if (x === card) return {entry, card: x};
  }
 }
 if (!isCatalogPlaylist(ref)) return null;
 for (const entry of AB.cols.values()) {
  for (const it of entry.items) {
   if (it.kind === 'card' && sameRef(cleanRef(it.ref), ref)) return {entry, card: it};
   if (it.kind === 'shelf') for (const x of it.items) if (x.kind === 'card' && sameRef(cleanRef(x.ref), ref)) return {entry, card: x};
  }
 }
 return null;
}
export function savedPlaylistTarget(id) {
 if (!savedRecords().some(r => r.id === id)) return null;
 relinkSaved();
 const rec = savedRecords().find(r => r.id === id);
 if (!rec) return null;
 const cards = livePlaylistCards();
 const match = resolveSavedCard(rec, savedRefs.get(id) || null, cards);
 let origin = null, item = null, ref = null;
 if (match) {
  const owner = cardOwner(match.card, match.ref);
  const live = owner ? owner.card : match.card;
  ref = cleanRef(match.ref || (live && live.ref));
  item = live;
  if (owner) origin = cardOrigin(owner.entry, live);
 } else {
  const runRef = cleanRef(savedRefs.get(id) || null);
  // If a live card still uses this reference but did not match the saved record, the handle no longer belongs to it.
  const conflict = isCatalogPlaylist(runRef) && cards.some(card => sameRef(cleanRef(card.ref), runRef));
  if (isCatalogPlaylist(runRef) && !conflict) { ref = runRef; item = {...rec, ref}; }
 }
 return {rec, ref, item, origin};
}
