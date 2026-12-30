// A newer Banana: what the host says about it, the one calm notice and the line in Settings. The host asks GitHub,
// downloads, checks and starts the update after Update is pressed, and opens the release page; this file only shows a
// version number and how far an update is, and passes on which button was pressed.
import {hasOp, send} from './host.js';
import {H} from './state.js';
import {$, esc} from './ui/dom.js';
import {refreshSettings} from './views/settings.js';
import {flashDone} from './views/settingsKit.js';

const STATES = ['idle', 'checking', 'current', 'available', 'notForMac', 'noRelease', 'failed', 'downloading', 'installing', 'updateFailed'];
const REASONS = {offline: 'No connection.', notSigned: 'This release can\'t be installed from Banana.', badSignature: 'The download didn\'t pass the check.', refused: 'The download didn\'t pass the check.', download: 'The download broke off.', disk: 'Not enough room on the disk.', start: 'Windows didn\'t start the update.'};
const VERSION = /^\d{1,9}(\.\d{1,9}){1,3}$/;
export const UPDATE = {state: 'idle', version: '', dismissed: false, percent: 0, reason: ''};
const BUSY = ['downloading', 'installing', 'updateFailed'];

export function ownVersion() {
 return document.documentElement.getAttribute?.('data-app-version') || '';
}

export function onUpdateStatus(p) {
 if (!p || typeof p !== 'object' || !STATES.includes(p.state)) return;
 const version = typeof p.version === 'string' && VERSION.test(p.version) ? p.version : '';
 if (p.state === 'available' && !version) return;
 if (BUSY.includes(p.state) && !version) return;
 const percent = Number.isInteger(p.percent) && p.percent >= 0 && p.percent <= 100 ? p.percent : 0;
 const reason = typeof p.reason === 'string' && Object.hasOwn(REASONS, p.reason) ? p.reason : '';
 const checked = UPDATE.state === 'checking' && p.state !== 'checking';
 Object.assign(UPDATE, {state: p.state, version, dismissed: p.dismissed === true, percent, reason});
 renderUpdateNotice();
 const redraw = () => { if ($('#settings')?.open) refreshSettings(); };
 if (checked && $('#settings')?.open) flashDone('checkForUpdate', redraw);
 redraw();
}

// The switch turns the notice off as well as the check. Check now still answers in Settings.
export function renderUpdateNotice() {
 const box = $('#updateNotice');
 if (!box) return;
 // An update the listener started stays in view until it ends, also when the notice was put away before.
 const show = (UPDATE.state === 'available' && !UPDATE.dismissed && H.settings?.autoUpdate === true) || BUSY.includes(UPDATE.state);
 const wasHidden = box.hidden;
 box.hidden = !show;
 if (!show) { box.innerHTML = ''; box._version = ''; return; }
 // Left alone when it already says this, so a settings reply does not move the focus or repeat the announcement.
 // The percent alone changes only the button's text, so a screen reader doesn't read the whole notice at each step.
 const key = UPDATE.version + '|' + UPDATE.state;
 if (!wasHidden && box._version === key) {
  const progress = box.querySelector?.('[data-progress]');
  if (progress && UPDATE.state === 'downloading') progress.textContent = 'Downloading ' + UPDATE.percent + '%';
  return;
 }
 box._version = key;
 const own = ownVersion();
 box.innerHTML = '<p class="updtitle" id="updTitle">Banana ' + esc(UPDATE.version) + ' is out</p>'
  + (UPDATE.state === 'updateFailed' ? '<p class="updtext">Couldn\'t update. ' + esc(REASONS[UPDATE.reason] || '') + '</p>' : own ? '<p class="updtext">You have ' + esc(own) + '.</p>' : '')
  + '<div class="updacts">' + updateButtons() + '</div>';
}

// Update while it is possible; the release page when the update failed or this Banana can't install one.
function updateButtons() {
 const notNow = '<button class="btn ghost" data-act="dismissUpdate">Not now</button>';
 const page = '<button class="btn primary" data-act="openReleasePage">Open release page</button>';
 if (UPDATE.state === 'downloading') return '<button class="btn primary" data-progress disabled aria-live="off">Downloading ' + UPDATE.percent + '%</button>';
 if (UPDATE.state === 'installing') return '<button class="btn primary" disabled aria-live="polite">Installing</button>';
 if (UPDATE.state === 'updateFailed' || !hasOp('installUpdate')) return notNow + page;
 return notNow + '<button class="btn primary" data-act="installUpdate">Update</button>';
}

/* What a check that just ended found, for the button that asked. */
export const checkResult = () => UPDATE.state === 'current' ? 'Up to date' : updateLine();
export function updateLine() {
 switch (UPDATE.state) {
  case 'checking': return 'Checking…';
  case 'current': return 'Banana is up to date.';
  case 'available': return 'Banana ' + UPDATE.version + ' is out.';
  case 'notForMac': return 'The newest Banana isn\'t out for Mac yet.';
  case 'noRelease': return 'No public release yet.';
  case 'failed': return 'Couldn\'t check just now. Try again later.';
  case 'downloading': return 'Downloading Banana ' + UPDATE.version + '… ' + UPDATE.percent + '%';
  case 'installing': return 'Installing Banana ' + UPDATE.version + '. Banana starts again by itself.';
  case 'updateFailed': return 'Couldn\'t update. ' + (REASONS[UPDATE.reason] || '');
  default: return '';
 }
}

export function updateAction(act) {
 if (act !== 'checkForUpdate' && act !== 'dismissUpdate' && act !== 'openReleasePage' && act !== 'installUpdate') return false;
 // Settings keeps the button in its place while its work runs; a second press asks nothing.
 if (act === 'checkForUpdate' && UPDATE.state === 'checking' || act === 'installUpdate' && (UPDATE.state === 'downloading' || UPDATE.state === 'installing')) return true;
 if (hasOp(act)) send(act);
 return true;
}
