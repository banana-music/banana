import {addonSetUp, addonsPending, offersMusicAddons} from '../addons.js';
import {AP} from '../apple.js';
import {BROWSE_LINES} from '../logic/appleText.js';
import {CONNECT_LINES as C, connectLine, emptyLine} from '../logic/connectText.js';
import {pcOrMac} from '../shortcuts.js';
import {store} from '../state.js';
import {esc} from '../ui/dom.js';

/* ---------- Connect your music: the first setup ----------
   Only for a listener who never had a music service. The block belongs to no service, so it has no logo. Everybody else keeps the
   services' own sections with their logos (homeServices.js, appleBrowse.js), also after a sign-in ended or expired. */

/* Nobody ever connected Apple Music here. A player that is starting or has a problem may still know an account. */
export const appleNeverUsed = () => !store.appleUsed && (!AP.status || ['signedOut', 'notSetUp', 'notInstalled'].includes(AP.status.state));
/* The listener never had a service, and both the Apple player and the add-ons have said where they stand. */
const firstSetup = () => appleNeverUsed() && !addonsPending() && !addonSetUp();

const offer = () => firstSetup() ? {apple: AP.status?.state === 'signedOut', addons: offersMusicAddons()} : {apple: false, addons: false, installed: addonSetUp() && offersMusicAddons()};
const accountsButton = '<button class="btn ghost" data-act="appleSettings" data-fk="set">' + esc(C.openAccounts) + '</button>';

/* The block under the first local section of Home. */
export function connectMusicHtml() {
 const line = connectLine(offer());
 return line ? '<section class="sec" aria-labelledby="connectMusic"><div class="sechead"><h2 id="connectMusic">' + esc(C.title) + '</h2></div><div class="amsg"><p>' + esc(line) + '</p>' + accountsButton + '</div></section>' : '';
}
/* Home with no music at all: a folder or a service, as one choice. */
export function noMusicHtml() {
 const ways = offer();
 return '<div class="empty"><h2>' + esc(C.emptyTitle) + '</h2><p>' + esc(emptyLine({...ways, computer: pcOrMac()})) + '</p><div class="acts"><button class="btn ghost" data-act="librarySettings" data-fk="folders">' + esc(BROWSE_LINES.addFolders) + '</button>' + (connectLine(ways) || ways.installed ? accountsButton : '') + '</div></div>';
}
/* Search in all sources, in place of the line about Apple Music: which service to connect is the listener's choice. */
export function noServiceSearchHtml() {
 return connectLine(offer()) ? '<p class="scmsg">' + esc(C.noService) + ' <button class="textlink" data-act="appleSettings">' + esc(C.openAccounts) + '</button></p>' : '';
}
