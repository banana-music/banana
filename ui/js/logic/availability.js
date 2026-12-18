/* Queue entry ids are host integers. Anything else gets no data-key, so its buttons stay disabled. */
export const keyOk = k => Number.isSafeInteger(k) && k >= 0;
export const REASONS = {fileMissing: 'File not found', unsupportedFormat: 'This format isn\'t supported', decodeFailed: 'Couldn\'t read this file', outputUnavailable: 'No audio output', soundCloudUnavailable: 'SoundCloud couldn\'t play this',
 // Apple Music items. The queue shows each with Skip and Retry, like every unavailable entry.
 notInStorefront: 'Not available in your Apple Music region', subscriptionInactive: 'Your Apple Music subscription isn\'t active', authorizationExpired: 'Apple Music needs you to sign in again',
 // CONTENT_RESTRICTED comes from Apple Music on the web, not from the device: MusicKit keeps a restrictions flag for the
 // signed-in account, from Apple's sign-in answer, and while it is on it removes explicit songs from a queue itself. The
 // helper already replaces MusicKit's storefront guess, so what is left is Apple's own answer (the web Content
 // Restrictions switch) or Apple's server refusing the song. A new answer is read at the next sign-in once the helper has
 // started again, hence sign out, sign in and restart. Native Apple Music and Screen Time do not decide it.
 restricted: 'Apple Music\'s web player blocked this song for your account. Turn off Content Restrictions at music.apple.com, then sign out and back in to Apple Music in Settings and restart Banana.',
 connection: 'Couldn\'t reach Apple Music'};
/* Short visible labels for the tight player-bar and Up next rows; the full sentence above stays the tooltip and
   accessible text, so nothing is truncated to guesswork. */
const SHORT_REASONS = {notInStorefront: 'Wrong region', subscriptionInactive: 'Subscription off', authorizationExpired: 'Sign in again', restricted: 'Blocked by Apple', connection: 'Can\'t reach Apple'};
export const reasonText = r => Object.prototype.hasOwnProperty.call(REASONS, r) ? REASONS[r] : 'Unavailable';
export const reasonShort = r => Object.prototype.hasOwnProperty.call(SHORT_REASONS, r) ? SHORT_REASONS[r] : reasonText(r);
