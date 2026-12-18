/* Queue entry ids are host integers. Anything else gets no data-key, so its buttons stay disabled. */
export const keyOk = k => Number.isSafeInteger(k) && k >= 0;
export const REASONS = {fileMissing: 'File not found', unsupportedFormat: 'This format isn\'t supported', decodeFailed: 'Couldn\'t read this file', outputUnavailable: 'No audio output', soundCloudUnavailable: 'SoundCloud couldn\'t play this',
 // Apple Music items. The queue shows each with Skip and Retry, like every unavailable entry.
 notInStorefront: 'Not available in your Apple Music region', subscriptionInactive: 'Your Apple Music subscription isn\'t active', authorizationExpired: 'Apple Music needs you to sign in again',
 // Apple enforces content restrictions in two separate places: Screen Time on the listener's devices and the web
 // Parental Controls at music.apple.com. CONTENT_RESTRICTED is not tied to explicit ratings; both places are named so
 // the advice does not claim one setting is enough.
 restricted: 'Blocked by Apple Music content settings. Check Screen Time on your device and Parental Controls at music.apple.com.',
 connection: 'Couldn\'t reach Apple Music'};
/* Short visible labels for the tight player-bar and Up next rows; the full sentence above stays the tooltip and
   accessible text, so nothing is truncated to guesswork. */
const SHORT_REASONS = {notInStorefront: 'Wrong region', subscriptionInactive: 'Subscription off', authorizationExpired: 'Sign in again', restricted: 'Restricted', connection: 'Can\'t reach Apple'};
export const reasonText = r => Object.prototype.hasOwnProperty.call(REASONS, r) ? REASONS[r] : 'Unavailable';
export const reasonShort = r => Object.prototype.hasOwnProperty.call(SHORT_REASONS, r) ? SHORT_REASONS[r] : reasonText(r);
