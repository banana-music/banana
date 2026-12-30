/* Queue entry ids are host integers. Anything else gets no data-key, so its buttons stay disabled. */
export const keyOk = k => Number.isSafeInteger(k) && k >= 0;
export const REASONS = {fileMissing: 'File not found', onlyInCloud: 'This song is only in the cloud. Download it in the Finder, then play it again.', unsupportedFormat: 'This format isn\'t supported', decodeFailed: 'Couldn\'t read this file', outputUnavailable: 'No audio output', outputBusy: 'Another app is using your sound output', soundCloudUnavailable: 'SoundCloud couldn\'t play this', soundCloudPreview: 'SoundCloud only plays a preview of this song', addonUnavailable: 'The add-on couldn\'t play this',
 // Apple Music items. The queue shows each with Skip and Retry, like every unavailable entry.
 notInStorefront: 'Not available in your Apple Music region', subscriptionInactive: 'Your Apple Music subscription isn\'t active', authorizationExpired: 'Apple Music needs you to sign in again',
 // CONTENT_RESTRICTED is Apple's playback server refusing a song. The helper forces MusicKit's web restrictions flag
 // off after configure, after authorization and before every setQueue (as Cider does), so MusicKit does not remove
 // explicit songs client-side. The line states the refusal only and never blames settings the listener already checked.
 restricted: 'Apple Music refused to play this song as restricted. This comes from Apple\'s playback server, not from a Banana setting.',
 connection: 'Couldn\'t reach Apple Music'};
/* Short visible labels for the tight player-bar and Up next rows; the full sentence above stays the tooltip and
   accessible text, so nothing is truncated to guesswork. */
const SHORT_REASONS = {notInStorefront: 'Wrong region', subscriptionInactive: 'Subscription off', authorizationExpired: 'Sign in again', restricted: 'Blocked by Apple', connection: 'Can\'t reach Apple', soundCloudPreview: 'Only a preview', onlyInCloud: 'Only in the cloud', outputBusy: 'Output in use'};
export const reasonText = r => Object.prototype.hasOwnProperty.call(REASONS, r) ? REASONS[r] : 'Unavailable';
export const reasonShort = r => Object.prototype.hasOwnProperty.call(SHORT_REASONS, r) ? SHORT_REASONS[r] : reasonText(r);
