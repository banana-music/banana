/* Settings > Accounts as plain data: which icon a button gets, and what the Soloist button in the Spotify row shows. No DOM. */

/* One icon means one thing (docs/settings-rules.md, section 9). A button that says it is working turns refresh-cw. */
const ICONS = {
 'Cancel': 'x', 'Connect': 'plug', 'Disconnect': 'unplug', 'Install': 'download', 'Keep': 'x', 'Open link': 'external', 'Reinstall': 'download',
 'Remove': 'trash-2', 'Restart': 'rotate-cw', 'Retry': 'rotate-cw', 'Show window': 'app-window', 'Sign in again': 'log-in', 'Turn on': 'power',
 'Update available': 'download'
};
/* The icons of a service's ··· menu, by item. */
export const MENU_ICONS = {update: 'download', reinstall: 'download', connect: 'plug', disconnect: 'unplug', turnOff: 'power', uninstall: 'trash-2'};
export const accountButton = (act, label) => ({act, label, icon: ICONS[label] || null});

export const SOLOIST_NAMES = {
 setup: 'Set up Soloist, Spotify\'s own player. Only needed if Spotify won\'t play your songs.',
 refused: 'Set up Soloist, Spotify\'s own player. Spotify refused to play a song here.',
 on: 'Soloist is on',
 off: 'Soloist is off'
};
/* While Soloist works, its button says what on. */
const WORKING = {checking: 'Checking the file...', savingKey: 'Saving your key...', pairing: 'Waiting for you to pick Banana in the Spotify app.', starting: 'Starting...'};

/* The one button Soloist has, in the Spotify row. `v` is the host's view (soloist.js cleanSoloist), `installed` whether the Spotify
   add-on is, signed in or not, `soon` whether this Soloist is old or about to be, and `file` what Spotify's download is here. Null: no button.
   `press` is what it does: the setup guide or its menu. */
export function soloistButton(v, {installed = false, soon = false, file = 'zip'} = {}) {
 if (!v || !installed) return null;
 const set = v.program && v.keySaved && v.paired, trouble = soon || v.state === 'expired' || v.state === 'noWebSocket' || !!v.problem;
 const b = {icon: 'mic-vocal', dashed: false, dot: trouble, badge: false, slash: false, busy: false, press: 'menu', menu: []};
 if (WORKING[v.state]) return {...b, icon: 'refresh-cw', busy: true, dot: false, press: 'guide', name: WORKING[v.state]};
 if (!set && !trouble) return {...b, dashed: true, dot: v.refused, press: 'guide', name: SOLOIST_NAMES[v.refused ? 'refused' : 'setup']};
 b.menu = soloistMenu(v, {set, soon, file});
 if (!set) return {...b, dashed: true, name: SOLOIST_NAMES[v.refused ? 'refused' : 'setup']};
 return {...b, badge: v.useSoloist, slash: !v.useSoloist, name: SOLOIST_NAMES[v.useSoloist ? 'on' : 'off']};
}

function soloistMenu(v, {set, soon, file}) {
 const items = [], add = (act, label, icon, more = {}) => items.push({act, label, icon, ...more});
 if (set) add('solToggle', 'Use Soloist', 'mic-vocal', {checked: v.useSoloist});
 else add('solSetup', 'Continue setup', 'mic-vocal');
 if (soon || v.state === 'expired') {
  add('solOpenDownload', 'Open Spotify\'s page', 'external');
  add('solPick', 'Choose the new ' + file, 'download');
 }
 if (v.state === 'noWebSocket' || v.problem === 'ended' || v.problem === 'startFailed' || (set && v.problem === 'checkSlow')) add('solRetry', 'Try again', 'rotate-cw');
 if (set) add('solPairAgain', 'Pair again', 'link');
 if (v.program || v.keySaved) add('solRemove', 'Remove Soloist', 'trash-2');
 return items;
}
