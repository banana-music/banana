/* Queue entry ids are host integers. Anything else gets no data-key, so its buttons stay disabled. */
export const keyOk = k => Number.isSafeInteger(k) && k >= 0;
export const REASONS = {fileMissing: 'File not found', unsupportedFormat: 'This format isn\'t supported', decodeFailed: 'Couldn\'t read this file', outputUnavailable: 'No audio output', soundCloudUnavailable: 'SoundCloud couldn\'t play this',
 // Apple Music items. The queue shows each with Skip and Retry, like every unavailable entry.
 notInStorefront: 'Not available in your Apple Music region', subscriptionInactive: 'Your Apple Music subscription isn\'t active', authorizationExpired: 'Apple Music needs you to sign in again', restricted: 'Restricted by Apple Music Content Restrictions. Allow explicit Music & Podcasts on your Apple device; Apple Music on the web follows that setting', connection: 'Couldn\'t reach Apple Music'};
export const reasonText = r => Object.prototype.hasOwnProperty.call(REASONS, r) ? REASONS[r] : 'Unavailable';
