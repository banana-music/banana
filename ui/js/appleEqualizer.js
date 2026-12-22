import {APPLE_EQ_RISK, wantsAppleEq} from './logic/sound.js';
import {send, live} from './host.js';
import {H, S, curSong} from './state.js';
import {$, $$, esc} from './ui/dom.js';
import {eqDragging} from './views/settings.js';

/* The notice before the equalizer changes the first Apple Music song. The host keeps the answer and leaves the song as it is
   until there is one. It is shown once: closing it without a choice keeps the equalizer off for Apple Music, and the row in
   Settings can change that. */
let open = false;
export function askAppleEqualizer() {
 const d = $('#appleEq'), song = curSong();
 if (!live || open || !d || !S.playing || !(song && song.apple) || !wantsAppleEq(H.settings && H.settings.sound)) return;
 // Not over another question, and not under a band slider that is still held.
 if (eqDragging() || [...$$('dialog[open]')].some(other => other.id !== 'settings')) return;
 open = true;
 d.innerHTML = '<div class="prompt"><h2 id="appleEqTitle">Use the equalizer for Apple Music?</h2><p>' + esc(APPLE_EQ_RISK) + ' You can change this later in Settings, under Audio quality.</p><div class="acts"><button class="btn primary" data-apple-eq="off">Keep it off</button><button class="btn ghost" data-apple-eq="on">Use it for Apple Music</button></div></div>';
 d.showModal();
}
export function answerAppleEqualizer(answer) {
 if (!open) return;
 open = false;
 send('setSound', {appleEq: answer === 'on'});
 const d = $('#appleEq'); if (d.open) d.close();
}
