/* Queue entry ids are host integers. Anything else gets no data-key, so its buttons stay disabled. */
export const keyOk = k => Number.isSafeInteger(k) && k >= 0;
export const REASONS = {fileMissing: 'File not found', unsupportedFormat: 'This format isn\'t supported', decodeFailed: 'Couldn\'t read this file', outputUnavailable: 'No audio output', soundCloudUnavailable: 'SoundCloud couldn\'t play this'};
export const reasonText = r => Object.prototype.hasOwnProperty.call(REASONS, r) ? REASONS[r] : 'Unavailable';
