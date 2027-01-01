/* Spotify's own player, Soloist, for accounts whose songs Spotify refuses through the add-on: the setup guide, the
   part of Settings > Accounts and the warning before it is turned off. The host runs Soloist and says where it stands
   (`soloist`); the page only shows that and asks for the next step. The listener's key is read from its box, sent once
   and kept nowhere. */
import {hasOp, send} from './host.js';
import {soloistButton} from './logic/accountRows.js';
import {save, store} from './state.js';
import {$, esc} from './ui/dom.js';
import {icon} from './ui/icons.js';
import {isMacPlatform, pcOrMac} from './shortcuts.js';
import {closeMenu, openMenu} from './ui/menu.js';
import {toast} from './ui/toast.js';
import {refreshSettings, settingsTab} from './views/settings.js';
import {btnHtml, ic, offIcon} from './views/settingsKit.js';

const STATES = ['notSetUp', 'notPaired', 'checking', 'savingKey', 'pairing', 'starting', 'ready', 'expired', 'stopped', 'noWebSocket'];
const PROBLEMS = ['notFound', 'notSoloist', 'notSpotify', 'checkSlow', 'keyInvalid', 'keyNotSaved', 'pairFailed', 'startFailed', 'ended', 'removeFailed'];
// The step a problem belongs to. `notFound` is a file that can't be read, so it is step 1's.
const PROBLEM_STEP = {notFound: 1, notSoloist: 1, notSpotify: 1, keyInvalid: 3, keyNotSaved: 3, pairFailed: 4, startFailed: 4, ended: 4};
export const STEP_NAMES = ['Get Soloist', 'Get your key', 'Paste the key', 'Pick Banana in Spotify'];
export const ZIP_NAME = 'soloist_release_windows_x86_64.zip';
export const MAC_NAME = 'soloist_release_osx_arm64.tar.gz';
export const OFF_WARNING = 'Spotify may <b>refuse to play your songs</b> without it, mostly on accounts <b>less than a year old</b>.';
export const OFF_WAIT_SECONDS = 5;
// A build stops after 90 days; the warning starts this many days before.
export const WARN_DAYS = 14;

const PROBLEM_TEXT = {
 notFound: 'Banana couldn\'t <b>read that file</b>. Choose it again.',
 notSoloist: 'That file <b>isn\'t Soloist for Windows</b>. You need <b>' + ZIP_NAME + '</b>, from the row <b>x86_64 Windows</b>.',
 notSpotify: 'That file <b>isn\'t signed by Spotify</b>, so Banana won\'t use it. Download it again from <b>Spotify\'s page</b>.',
 keyInvalid: 'That doesn\'t look like a key. <b>Copy the whole key</b>, with <b>no spaces</b>, and paste it again.',
 keyNotSaved: 'Soloist <b>didn\'t save the key</b>. Paste it and try again.',
 pairFailed: '<b>Pairing didn\'t work.</b> If you didn\'t pick Banana in time, <b>try again</b>. If you did, the <b>key is probably wrong</b>: go back to step 3 and paste it again.',
 startFailed: 'Soloist <b>didn\'t start</b>. Try again.',
 ended: 'Soloist <b>closed by itself</b>.',
 removeFailed: 'Banana <b>couldn\'t remove Soloist</b>, so your key may still be on this PC. <b>Press Remove again</b>.'
};
// What a Mac says differently. There the download is another file, and macOS can keep Banana off the local network, so
// that Spotify never finds it.
const MAC_PROBLEM_TEXT = {
 checkSlow: 'Your Mac <b>took too long to check</b> who made Soloist, so Banana didn\'t open it. <b>Try again</b>.',
 notSoloist: 'That file <b>isn\'t Soloist for Mac</b>. You need <b>' + MAC_NAME + '</b>, from the row <b>Apple Silicon Mac</b>.',
 pairFailed: PROBLEM_TEXT.pairFailed + ' If <b>Banana never showed up</b> in Spotify, open <b>System Settings</b>, <b>Privacy &amp; Security</b>, <b>Local Network</b>, and turn on <b>Banana</b>.',
 removeFailed: 'Banana <b>couldn\'t remove Soloist</b>, so your key may still be on this Mac. <b>Press Remove again</b>.'
};
const problemText = problem => (isMacPlatform() && MAC_PROBLEM_TEXT[problem]) || PROBLEM_TEXT[problem];

// `view` is the host's last answer; `installed` is whether the Spotify add-on is; `removing` is Settings asking before it
// deletes.
export const SOLOIST = {view: null, installed: false, step: 1, keyPageOpened: false, removing: false, warned: false, auto: false};

export function resetSoloist() {
 Object.assign(SOLOIST, {view: null, installed: false, step: 1, keyPageOpened: false, removing: false, warned: false, auto: false});
 stopCountdown();
}

export function cleanSoloist(p) {
 if (!p || typeof p !== 'object' || Array.isArray(p) || !STATES.includes(p.state)) return null;
 return {
  state: p.state,
  problem: PROBLEMS.includes(p.problem) ? p.problem : null,
  useSoloist: p.useSoloist !== false,
  program: p.program === true,
  keySaved: p.keySaved === true,
  paired: p.paired === true,
  refused: p.refused === true,
  needsSetup: p.needsSetup === true,
  daysLeft: Number.isInteger(p.daysLeft) ? p.daysLeft : null
 };
}

const guide = () => $('#soloist');
const offDialog = () => $('#soloistOff');
const can = op => hasOp(op);
const ask = (op, payload) => { if (can(op)) send(op, payload); };
const expired = v => v.state === 'expired';
// Step 2 is on Spotify's page, so Banana can't see whether it is done.
export const stepDone = (v, step) => step === 1 ? v.program && !expired(v) : step === 3 ? v.keySaved : step === 4 ? v.paired && !expired(v) : true;
const firstStep = v => !stepDone(v, 1) ? 1 : !v.keySaved ? (SOLOIST.keyPageOpened ? 3 : 2) : 4;

/* Called when the add-on list arrives: the host sends the view on changes, so a page that has none yet asks once. */
export function askSoloist() {
 if (!SOLOIST.view) ask('soloistState');
}

export function onSoloist(payload) {
 const view = cleanSoloist(payload);
 if (!view) return;
 const wasRefused = SOLOIST.view?.refused === true;
 SOLOIST.view = view;
 warnAboutAge(view);
 // A guide that opened by itself goes again when a song plays after all, unless something is under way in it.
 if (wasRefused && !view.refused && SOLOIST.auto && guide().open && !['checking', 'savingKey', 'pairing', 'starting'].includes(view.state)) {
  dismissGuide();
  focusSettings();
 }
 if (view.needsSetup && !guide().open) openByItself();
 else if (guide().open) renderGuide();
 if ($('#settings').open && settingsTab === 'accounts') refreshSettings();
}

/* The add-on list says whether the Spotify add-on is installed. Without it nothing of Soloist is shown; what is saved
   on this PC and the Use Soloist switch stay as they are. True when that changed. */
export function setSpotifyInstalled(installed) {
 if (SOLOIST.installed === installed) return false;
 SOLOIST.installed = installed;
 return true;
}
// Whether there is a Soloist setup that an uninstall of the add-on would take with it.
export const soloistSaved = () => !!SOLOIST.view && (SOLOIST.view.program || SOLOIST.view.keySaved);

/* Run after such a change, once the list is drawn: show what was waiting for the add-on, or close what is open. */
export function spotifyAddonChanged() {
 const v = SOLOIST.view;
 if (!v) return;
 if (SOLOIST.installed) {
  warnAboutAge(v);
  if (v.needsSetup && !guide().open) openByItself();
  return;
 }
 SOLOIST.removing = false;
 // Not the same as "Not now": the guide can come back with the add-on.
 dismissGuide();
 closeOffWarning();
 focusSettings();
 if (['pairing', 'starting', 'ready'].includes(v.state)) ask('soloistCancel');
}

function warnAboutAge(v) {
 const soon = v.daysLeft !== null && v.daysLeft <= WARN_DAYS;
 if (!SOLOIST.installed || SOLOIST.warned || !v.program || !v.useSoloist || !(expired(v) || soon)) return;
 SOLOIST.warned = true;
 toast(expired(v) ? 'Soloist has stopped working. Update it in Settings, under Accounts.' : 'Soloist stops working ' + inDays(v.daysLeft) + '. Update it in Settings, under Accounts.');
}
const inDays = n => n <= 0 ? 'today' : n === 1 ? 'tomorrow' : 'in ' + n + ' days';

/* ---------- The guide ---------- */
const solBtn = (act, label, opts = {}) => '<button type="button" class="btn ' + (opts.main ? 'primary' : 'ghost') + '" data-act="' + act + '"' + (opts.disabled ? ' disabled' : '') + (opts.describedBy ? ' aria-describedby="' + opts.describedBy + '"' : '') + '>' + label + '</button>';
// The program is checked each time it opens, so a slow check shows at the step the listener is at.
const problemHtml = (v, step) => v.problem && (v.problem === 'checkSlow' || PROBLEM_STEP[v.problem] === step) ? '<p class="solproblem" role="alert">' + problemText(v.problem) + '</p>' : '';
const doneLine = text => '<p class="soldone">' + icon('check', 2.2) + '<span>' + text + '</span></p>';

function stepOne(v) {
 const done = stepDone(v, 1), opened = store.settings.soloistPageOpened === true;
 const locked = !opened && !v.program;
 const checking = v.state === 'checking';
 const mac = isMacPlatform();
 let html = expired(v)
  ? '<p>Your Soloist is <b>too old</b> and has <b>stopped working</b>. Get the <b>new one</b> from Spotify. Your key and pairing stay.</p>'
  : '';
 const pick = mac ? 'Choose the file' : 'Choose the zip';
 // Safari may unpack a download by itself.
 const unpacked = mac ? ' If <b>Safari unpacked it</b>, pick the file ending in <b>.tar</b>, or <b>soloist</b> inside the new folder.' : '';
 html += '<p>On Spotify\'s page, find the row <b>' + (mac ? 'Apple Silicon Mac' : 'x86_64 Windows') + '</b> and click this file:</p><p class="solfile">' + (mac ? MAC_NAME : ZIP_NAME) + '</p>' +
  '<p id="solPickHint">Then press <b>' + pick + '</b>. It\'s usually in <b>Downloads</b>.' + unpacked + (locked ? ' It unlocks after you open Spotify\'s page.' : '') + '</p>';
 html += problemHtml(v, 1);
 if (checking) html += '<p role="status">Checking the file...</p>';
 else if (done) html += doneLine('Banana has Soloist. Press <b>Next</b>.');
 return html + '<div class="solacts">' + solBtn('solOpenDownload', 'Open Spotify\'s page', {main: !done && !opened}) +
  solBtn('solPick', pick, {main: !done && opened, disabled: locked || !can('soloistPick'), describedBy: 'solPickHint'}) + '</div>';
}

function stepTwo() {
 return '<p>Press <b>Open the key page</b>, then:</p><ol class="sollist">' +
  '<li><b>Sign in</b> with your <b>Premium</b> account.</li>' +
  '<li>Press <b>Spotify Soloist API Key</b>, <b>not Create app</b>.</li>' +
  '<li><b>Accept the terms</b> if it asks.</li>' +
  '<li>Press <b>Generate API Key</b>.</li>' +
  '<li><b>Copy the key</b> and <b>come back here</b>.</li></ol>' +
  '<p><b>Generate API Key greyed out?</b> That account has <b>no Premium</b>. Check it\'s the <b>right account</b>.</p>' +
  '<p><b>Keep it to yourself.</b> It only works for your account.</p>' +
  '<div class="solacts">' + solBtn('solOpenKey', 'Open the key page', {main: !SOLOIST.keyPageOpened}) + '</div>';
}

function stepThree(v) {
 const saving = v.state === 'savingKey';
 // Saving the key while the file is still being checked would cut the check short.
 const busy = saving || v.state === 'checking';
 const mac = isMacPlatform();
 let html = '<p>Click the box, <b>paste</b> your key with <b>' + (mac ? 'Command+V' : 'Ctrl+V') + '</b>, then press <b>Save the key</b>.</p>' +
  '<label class="sr" for="solKey">Soloist key</label><input class="solkey" id="solKey" type="password" placeholder="Paste your key here" autocomplete="off" spellcheck="false" autocapitalize="off" maxlength="4096"' + (saving ? ' disabled' : '') + '>';
 html += problemHtml(v, 3);
 if (saving) html += '<p role="status">Saving your key...</p>';
 else if (v.keySaved && !v.problem) html += doneLine('Key saved. Press <b>Next</b>.');
 // Said before step 4: the pairing starts as soon as that step is there, and macOS asks then.
 if (mac) html += '<p>Next, your <b>Mac may ask</b> if <b>Banana</b> can find devices on your <b>local network</b>. Press <b>Allow</b>, or Spotify won\'t find Banana.</p>';
 return html + '<div class="solacts">' + solBtn('solSaveKey', 'Save the key', {main: !v.keySaved, disabled: busy || !v.program}) + '</div>';
}

function stepFour(v) {
 let html = '<p>Open the <b>Spotify app</b> on your <b>phone</b> or this <b>' + pcOrMac() + '</b>, on the <b>same network</b>. Play any song, press <b>Devices</b> and pick <b>Banana</b>.</p>';
 if (isMacPlatform()) html += '<p>If your <b>Mac asks</b> about the <b>local network</b>, press <b>Allow</b>.</p>';
 if (expired(v)) return html + '<p class="solproblem" role="alert">Your Soloist is <b>too old</b>. Go back to <b>step 1</b> and get the new one.</p>';
 html += problemHtml(v, 4);
 if (v.state === 'pairing') return html + '<p role="status">Waiting for you to pick <b>Banana</b>...</p><div class="solacts">' + solBtn('solCancelPair', 'Cancel') + '</div>';
 if (v.paired) return html + doneLine('<b>You\'re done.</b> Play a Spotify song in Banana: it now plays through <b>Soloist</b>.');
 return html + '<div class="solacts">' + solBtn('solPair', v.problem === 'pairFailed' ? 'Try again' : 'Start pairing', {main: true, disabled: !v.keySaved}) + '</div>';
}

export function guideHtml() {
 const v = SOLOIST.view, step = SOLOIST.step;
 if (!v) return '';
 const title = step === 1 && v.refused ? 'Spotify won\'t play here yet' : 'Set up Soloist';
 const intro = step !== 1 || expired(v) ? '' : v.refused
  ? '<p class="solintro">Banana noticed that your songs aren\'t starting. Spotify only lets <b>some accounts</b> play in apps like Banana, and <b>yours isn\'t one of them</b>. <b>You didn\'t do anything wrong.</b></p><p class="solintro">Spotify\'s own free player, <b>Soloist</b>, <b>can fix this</b>. You set it up <b>once</b>, and Banana shows you how.</p>'
  : '<p class="solintro">Spotify only lets <b>some accounts</b> play in apps like Banana. If yours is refused, Spotify\'s own free player, <b>Soloist</b>, <b>can fix it</b>. You set it up <b>once</b>.</p>';
 const body = [stepOne, stepTwo, stepThree, stepFour][step - 1](v);
 const left = step === 1
  ? '<button type="button" class="btn ghost" data-act="solClose">Not now</button>'
  : solBtn('solBack', v.problem === 'pairFailed' && step === 4 ? 'Back to step 3' : 'Back');
 const done = stepDone(v, step);
 // Next is yellow when it is the button to press next; while locked it shows dimmed yellow.
 const nextIsMain = step === 2 ? SOLOIST.keyPageOpened : true;
 const right = solBtn('solNext', step === 4 ? 'Done' : 'Next', {main: nextIsMain, disabled: !done});
 return '<div class="prompt solguide"><div class="solhead"><h2 id="soloistTitle">' + title + '</h2>' +
  (step === 1 ? '' : '<button type="button" class="circle" data-act="solClose" aria-label="Close the setup guide">' + icon('x', 2) + '</button>') + '</div>' + intro +
  '<section class="solstep" aria-labelledby="solStepTitle"><h3 id="solStepTitle">' + step + '. ' + STEP_NAMES[step - 1] + '</h3>' + body + '</section>' +
  '<div class="solfoot">' + left + right + '</div>' +
  '<div class="solbars" role="img" aria-label="Step ' + step + ' of 4">' + [1, 2, 3, 4].map(n => '<span' + (n <= step ? ' class="on"' : '') + '></span>').join('') + '</div></div>';
}

const mainButton = d => d.querySelector('.solstep .btn.primary:not([disabled])') || d.querySelector('.solfoot .btn:not([disabled])');
function renderGuide(stepChanged = false) {
 const d = guide();
 const active = document.activeElement;
 const inside = !!active && !!d.contains?.(active);
 const act = inside ? active.dataset?.act : null, inBox = inside && active.id === 'solKey';
 // What is typed stays in the box across a redraw, and nowhere else.
 const typed = $('#solKey')?.value || '';
 $('#soloistBody').innerHTML = guideHtml();
 const box = $('#solKey');
 if (box && typed && !stepChanged) box.value = typed;
 if (!d.open) return;
 const same = !stepChanged && (inBox ? box : act ? d.querySelector('[data-act="' + act + '"]:not([disabled])') : null);
 const target = same || (stepChanged && SOLOIST.step === 3 ? box : null) || mainButton(d);
 if (stepChanged || inside) target?.focus?.();
}

function announceStep() {
 $('#soloistSay').textContent = 'Step ' + SOLOIST.step + ' of 4: ' + STEP_NAMES[SOLOIST.step - 1];
}
function showStep(step) {
 SOLOIST.step = step;
 renderGuide(true);
 announceStep();
}
function openByItself() {
 openGuide(1);
 SOLOIST.auto = true;
}
export function openGuide(step) {
 SOLOIST.auto = false;
 if (!SOLOIST.view || !SOLOIST.installed) return;
 const d = guide();
 if (!$('#soloistBody') || !d.innerHTML) d.innerHTML = '<div id="soloistBody"></div><p class="sr" id="soloistSay" role="status"></p>';
 SOLOIST.step = step || firstStep(SOLOIST.view);
 renderGuide(true);
 if (!d.open) d.showModal();
 mainButton(d)?.focus?.();
 announceStep();
}
// Closing keeps the progress. The host then doesn't open the guide again by itself until the next start.
export function closeGuide() {
 if (!dismissGuide()) return;
 focusSettings();
 ask('soloistGuideClosed');
}
function dismissGuide() {
 const d = guide();
 if (!d.open) return false;
 const box = $('#solKey');
 if (box) box.value = '';
 d.close();
 return true;
}
// The guide can open over Settings by itself, and Settings is redrawn under it: focus goes back into Settings.
function focusSettings() {
 const settings = $('#settings'), a = document.activeElement;
 if (!settings.open || (a && a !== document.body && settings.contains?.(a))) return;
 ($('#settings [data-act="solSetup"]') || $('#settings [data-act="solMenu"]') || $('#setPanel'))?.focus?.();
}

// The key goes from its box to the host, once. The box is emptied before anything else happens.
export function saveKey() {
 const box = $('#solKey');
 const key = String(box?.value || '').trim();
 if (box) box.value = '';
 if (!key || !can('soloistKey') || SOLOIST.view?.state === 'checking') return false;
 send('soloistKey', {key});
 return true;
}

/* ---------- The warning before Soloist is turned off ---------- */
let countdown = 0, secondsLeft = 0;
function stopCountdown() { clearInterval(countdown); countdown = 0; }
const offLabel = () => secondsLeft > 0 ? 'Turn off (' + secondsLeft + ')' : 'Turn off';
export function countDown() {
 secondsLeft = Math.max(0, secondsLeft - 1);
 const yes = $('#solOffYes');
 yes.textContent = offLabel();
 if (secondsLeft) return;
 stopCountdown();
 yes.disabled = false;
 $('#solOffSay').textContent = 'You can turn it off now.';
}
export function openOffWarning() {
 const d = offDialog();
 stopCountdown();
 secondsLeft = OFF_WAIT_SECONDS;
 d.innerHTML = '<div class="prompt"><h2 id="soloistOffTitle">Turn off Soloist?</h2><p id="soloistOffText">' + OFF_WARNING + '</p><div class="acts"><button type="button" class="btn primary" data-act="solOffKeep">Cancel</button><button type="button" class="btn ghost soloff" id="solOffYes" data-act="solOffYes" disabled>' + offLabel() + '</button></div><p class="sr" id="solOffSay" role="status"></p></div>';
 if (!d.open) d.showModal();
 $('#soloistOff [data-act="solOffKeep"]')?.focus?.();
 countdown = setInterval(countDown, 1000);
}
export function closeOffWarning() {
 stopCountdown();
 const d = offDialog();
 if (d.open) d.close();
}

/* ---------- Settings > Accounts, in the Spotify row ---------- */
const trouble = v => {
 if (expired(v)) return 'This Soloist is too old and has stopped working.';
 if (v.state === 'noWebSocket') return 'Soloist started, but Banana couldn\'t connect to it.';
 return endsSoon(v) ? 'Soloist stops working ' + inDays(v.daysLeft) + '. Update it.' : '';
};
const endsSoon = v => v.program && v.daysLeft !== null && v.daysLeft <= WARN_DAYS;
const statusLine = html => '<span class="ksm addonproblem" role="status">' + html + '</span>';
const buttonNow = () => soloistButton(SOLOIST.view, {installed: SOLOIST.installed, soon: !!SOLOIST.view && endsSoon(SOLOIST.view), file: isMacPlatform() ? 'file' : 'zip'});

/* Soloist's part of the Spotify row: its button, and a line only when something is wrong or asked. `asks`: the row holds a
   question, so nothing else in it can be pressed. Null when there is nothing of Soloist to show: it goes with the add-on
   (`gone`), except when its uninstall could not delete Soloist. */
export function soloistPart(gone = false) {
 const v = SOLOIST.view;
 if (!v || !can('soloistPick')) return null;
 const removeBtn = () => btnHtml('solRemoveYes', 'Remove', 'trash-2');
 if (!SOLOIST.installed || gone) return v.problem === 'removeFailed' ? {asks: false, line: statusLine(problemText('removeFailed')), button: removeBtn()} : null;
 if (SOLOIST.removing) return {asks: true, line: statusLine('Remove Soloist, your key and the pairing from this ' + pcOrMac() + '?'), button: btnHtml('solKeep', 'Keep', 'x') + removeBtn()};
 const b = buttonNow();
 // Settings shows a problem of its own steps; the guide shows it while it is open.
 const line = [trouble(v) && esc(trouble(v)), v.problem && problemText(v.problem)].filter(Boolean).map(statusLine).join('');
 const face = b.busy ? ic(b.icon).replace('<svg', '<svg class="spin"') : b.slash ? offIcon(b.icon) : ic(b.icon);
 const button = btnHtml(b.press === 'menu' ? 'solMenu' : 'solSetup', b.name, b.icon, {kind: b.dashed ? 'dash' : '', dot: b.dot, badge: b.badge, iconHtml: face, attrs: b.press === 'menu' ? ' aria-haspopup="menu" aria-expanded="false"' : ''});
 return {asks: false, line, button};
}
function soloistMenu() {
 const btn = $('#settings [data-act="solMenu"]'), b = buttonNow();
 if (!btn || !b) return;
 if (btn.getAttribute('aria-expanded') === 'true') { closeMenu(true); return; }
 openMenu(btn, b.menu.map(i => ({id: i.act, label: i.label, icon: ic(i.icon, 16), ...(i.checked === undefined ? {} : {checked: i.checked, checkbox: true})})),
  {align: 'right', kind: 'kit', title: 'Soloist', onPick: soloistAction});
}

const redrawRow = () => { if ($('#settings').open) refreshSettings(); };
/* Every button of the guide, the Settings part and the warning. `trusted` is false for a click made by a script, which
   never opens a page or a file, sends a key or deletes anything. True when the action was one of these. */
export function soloistAction(act, trusted) {
 if (!act.startsWith('sol')) return false;
 const v = SOLOIST.view;
 if (!v || trusted !== true) return true;
 switch (act) {
  case 'solOpenDownload':
   ask('openSoloistPage', {page: 'download'});
   store.settings.soloistPageOpened = true;
   save();
   if (guide().open) renderGuide();
   break;
  case 'solOpenKey':
   ask('openSoloistPage', {page: 'key'});
   SOLOIST.keyPageOpened = true;
   renderGuide();
   break;
  case 'solPick': ask('soloistPick'); break;
  case 'solSaveKey': saveKey(); break;
  case 'solPair': ask('soloistPair'); break;
  case 'solCancelPair': case 'solRetry': ask('soloistCancel'); break;
  case 'solBack': if (SOLOIST.step > 1) showStep(SOLOIST.step - 1); break;
  case 'solNext':
   if (!stepDone(v, SOLOIST.step)) break;
   if (SOLOIST.step === 4) { closeGuide(); break; }
   showStep(SOLOIST.step + 1);
   // Banana starts the pairing as soon as the listener gets to it.
   if (SOLOIST.step === 4 && !v.paired && v.state !== 'pairing') ask('soloistPair');
   break;
  case 'solClose': closeGuide(); break;
  case 'solSetup': openGuide(); break;
  case 'solMenu': soloistMenu(); break;
  case 'solPairAgain': openGuide(4); ask('soloistPair'); break;
  case 'solRemove': SOLOIST.removing = true; redrawRow(); $('#settings [data-act="solKeep"]')?.focus?.(); break;
  case 'solKeep': SOLOIST.removing = false; redrawRow(); $('#settings [data-act="solMenu"]')?.focus?.(); break;
  case 'solRemoveYes': SOLOIST.removing = false; ask('soloistRemove'); redrawRow(); break;
  case 'solToggle': if (v.useSoloist) openOffWarning(); else ask('setUseSoloist', {on: true}); break;
  case 'solOffKeep': closeOffWarning(); break;
  case 'solOffYes': if (secondsLeft === 0) { ask('setUseSoloist', {on: false}); closeOffWarning(); } break;
  default: return false;
 }
 return true;
}

export function bindSoloistDialogs() {
 const d = guide(), off = offDialog();
 d.addEventListener('cancel', e => { e.preventDefault(); closeGuide(); });
 d.addEventListener('keydown', e => { if (e.key === 'Enter' && e.target?.id === 'solKey') { e.preventDefault(); if (e.isTrusted) saveKey(); } });
 off.addEventListener('cancel', e => { e.preventDefault(); closeOffWarning(); });
}
