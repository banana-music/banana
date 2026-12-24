/* Sending the listener's own data (likes, playlists, play counts, page settings) to the host, which keeps it in a file.
   No page state lives here; state.js builds the document and host.js carries the messages. */

/* A page id made up for one run ("x1"). After a restart the same id names another song, so it is never saved. */
export const madeUpId = id => /^x\d+$/.test(id);
/* An id that comes from a connected account's own rows (`scl:` is the SoundCloud library's, `spl:` the Spotify one's). Those stay with the provider and out of the file. */
export const accountId = id => /^(?:apple|appleSaved|spotify|soundcloud|scl|spl):/.test(id);
export const keepKeys = (map, keep) => Object.fromEntries(Object.entries(map).filter(([k]) => keep(k)));

/* The host takes 65,536 bytes per message; the rest is room for the envelope. The host takes at most 512 parts. */
export const PART_BYTES = 64000;
/* The host's cap on the whole document. */
export const DOCUMENT_MAX = 8 * 1024 * 1024;
const encoder = new TextEncoder();
const wireBytes = text => encoder.encode(JSON.stringify(text)).length;
const highSurrogate = c => c >= 0xd800 && c <= 0xdbff;

/* Cuts text into parts that each fit one message once quoted. A pair of surrogates stays together. */
export function splitDocument(text, max = PART_BYTES) {
 const parts = [];
 let at = 0;
 while (at < text.length) {
  let size = Math.min(max, text.length - at), part = '';
  for (;;) {
   if (at + size < text.length && size > 1 && highSurrogate(text.charCodeAt(at + size - 1))) size--;
   part = text.slice(at, at + size);
   const bytes = wireBytes(part);
   if (bytes <= max || size <= 2) break;
   size = Math.max(2, Math.min(size - 1, Math.floor(size * max / bytes)));
  }
  parts.push(part);
  at += part.length;
 }
 return parts.length ? parts : [''];
}

const ANSWER_MS = 6000, RESEND_MS = 1000, RESENDS = 3;
/* A long document goes out at most this often; a short one with every change. */
const LONG_DOCUMENT = 512 * 1024, LONG_GAP_MS = 5000;

/* Sends the newest document and follows the host's answers. `send(part)` posts one part, `tell(state)` reports a
   problem once until a save works again. */
export function listenerSaver({send, tell, later = setTimeout, cancel = clearTimeout, now = Date.now}) {
 let id = 0, latest = null, sent = null, sentAt = -Infinity, resends = 0, told = '';
 let gapTimer = 0, answerTimer = 0;
 const problem = state => { if (told !== state) { told = state; tell(state); } };
 const again = ms => {
  cancel(answerTimer);
  answerTimer = later(() => {
   answerTimer = 0;
   if (resends >= RESENDS) return;
   resends++; sent = null; transmit();
  }, ms);
 };
 function transmit() {
  cancel(gapTimer); gapTimer = 0;
  if (latest === null || latest === sent) return;
  sent = latest; sentAt = now();
  if (latest.length > DOCUMENT_MAX) { problem('tooLarge'); return; }
  const parts = splitDocument(latest), save = ++id;
  parts.forEach((text, part) => send({save, part, parts: parts.length, text}));
  again(ANSWER_MS);
 }
 return {
  push(text, {urgent = false} = {}) {
   if (text === latest && text === sent) return;
   latest = text; resends = 0;
   const wait = urgent || text.length < LONG_DOCUMENT ? 0 : LONG_GAP_MS - (now() - sentAt);
   if (wait <= 0) transmit();
   else if (!gapTimer) gapTimer = later(transmit, wait);
  },
  /* Sends a document that waits for its turn now, because the page may be about to go away. */
  flush() { transmit(); },
  answer(payload) {
   if (!payload || payload.save !== id) return;
   if (payload.state === 'resend') { again(RESEND_MS); return; }
   cancel(answerTimer); answerTimer = 0; resends = 0;
   if (payload.state === 'saved') told = '';
   else if (['failed', 'tooLarge', 'refused', 'off'].includes(payload.state)) problem(payload.state);
  }
 };
}

/* What the listener reads when a save or the start did not go as it should. '' means there is nothing to say. */
export const SAVE_PROBLEMS = {
 failed: 'Couldn\'t save your likes and playlists. Banana will keep trying.',
 refused: 'Couldn\'t save your likes and playlists. The last saved copy is safe.',
 tooLarge: 'Your likes and playlists are too large to save. The last saved copy is safe.',
 off: ''
};
export const START_PROBLEMS = {
 recovered: 'The file with your likes and playlists was damaged. Banana put back the last good copy.',
 lost: 'The file with your likes and playlists was damaged, and so was its copy. Both are still in Banana\'s data folder.',
 blocked: 'Banana can\'t open the file with your likes and playlists. Changes won\'t be saved until you restart Banana.',
 newer: 'A newer Banana saved your likes and playlists. Update Banana to see them. Changes won\'t be saved until then.'
};
