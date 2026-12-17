'use strict';
// Chromium features the hidden player must not use. Same list as banana_os::CHROMIUM_DISABLE_MEDIA_FEATURES (crates/banana-os,
// checked by test/switches.test.js): without it the helper's Chromium registers its own Windows media entry and takes the media
// keys away from Banana's own pipeline.
const DISABLE_FEATURES = 'HardwareMediaKeyHandling,MediaSessionService';

module.exports = { DISABLE_FEATURES };
