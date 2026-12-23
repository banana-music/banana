// A newer Banana: what the host says about it, the one calm notice and the line in Settings. The host asks GitHub and
// opens the release page; this file only shows a version number and passes on which button was pressed.
import {hasOp, send} from './host.js';
import {H} from './state.js';
import {$, esc} from './ui/dom.js';
import {refreshSettings} from './views/settings.js';

const STATES = ['idle', 'checking', 'current', 'available', 'noRelease', 'failed'];
const VERSION = /^\d{1,9}(\.\d{1,9}){1,3}$/;
export const UPDATE = {state: 'idle', version: '', dismissed: false};

export function ownVersion() {
 return document.documentElement.getAttribute?.('data-app-version') || '';
}

export function onUpdateStatus(p) {
 if (!p || typeof p !== 'object' || !STATES.includes(p.state)) return;
 const version = typeof p.version === 'string' && VERSION.test(p.version) ? p.version : '';
 if (p.state === 'available' && !version) return;
 Object.assign(UPDATE, {state: p.state, version, dismissed: p.dismissed === true});
 renderUpdateNotice();
 if ($('#settings')?.open) refreshSettings();
}

// The switch turns the notice off as well as the check. Check now still answers in Settings.
export function renderUpdateNotice() {
 const box = $('#updateNotice');
 if (!box) return;
 const show = UPDATE.state === 'available' && !UPDATE.dismissed && H.settings?.autoUpdate === true;
 const wasHidden = box.hidden;
 box.hidden = !show;
 if (!show) { box.innerHTML = ''; box._version = ''; return; }
 // Left alone when it already says this, so a settings reply does not move the focus or repeat the announcement.
 if (!wasHidden && box._version === UPDATE.version) return;
 box._version = UPDATE.version;
 const own = ownVersion();
 box.innerHTML = '<p class="updtitle" id="updTitle">Banana ' + esc(UPDATE.version) + ' is out</p>'
  + '<p class="updtext">' + (own ? 'You have ' + esc(own) + '. ' : '') + 'The release page shows what\'s new and has the download.</p>'
  + '<div class="updacts"><button class="btn ghost" data-act="dismissUpdate">Not now</button><button class="btn primary" data-act="openReleasePage">Open release page</button></div>';
}

export function updateLine() {
 switch (UPDATE.state) {
  case 'checking': return 'Checking…';
  case 'current': return 'Banana is up to date.';
  case 'available': return 'Banana ' + UPDATE.version + ' is out.';
  case 'noRelease': return 'No public release yet.';
  case 'failed': return 'Couldn\'t check just now. Try again later.';
  default: return '';
 }
}

export function updateAction(act) {
 if (act !== 'checkForUpdate' && act !== 'dismissUpdate' && act !== 'openReleasePage') return false;
 if (hasOp(act)) send(act);
 return true;
}
