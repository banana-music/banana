'use strict';
// Widevine CDM readiness with a timeout. Pure: `components` and the timer functions are injected for tests.

const DEFAULT_TIMEOUT_MS = 30000;

function versionOf(components) {
  try {
    const entry = components.status()[components.WIDEVINE_CDM_ID];
    const v = entry && entry.version;
    return typeof v === 'string' && /^[0-9][0-9.]{0,30}$/.test(v) ? v : undefined;
  } catch (_) {
    return undefined;
  }
}

/**
 * Resolves, never rejects, never hangs.
 * { cdm: 'ready', version? }
 * { cdm: 'unavailable', reason: 'no-components-api' | 'timeout' | 'rejected', late? }
 * `late` (timeout only) settles to { ok } when the pending install eventually finishes.
 */
async function waitForCdm({ components, timeoutMs = DEFAULT_TIMEOUT_MS, timers = { setTimeout, clearTimeout } }) {
  if (!components || typeof components.whenReady !== 'function') {
    return { cdm: 'unavailable', reason: 'no-components-api' };
  }
  let timer;
  const timeout = new Promise((resolve) => {
    timer = timers.setTimeout(() => resolve({ timedOut: true }), timeoutMs);
  });
  let pending;
  try {
    pending = Promise.resolve(components.whenReady([components.WIDEVINE_CDM_ID])).then(
      () => ({ ok: true }),
      () => ({ ok: false }),
    );
  } catch (_) {
    timers.clearTimeout(timer);
    return { cdm: 'unavailable', reason: 'rejected' };
  }
  const first = await Promise.race([pending, timeout]);
  timers.clearTimeout(timer);
  if (first.timedOut) return { cdm: 'unavailable', reason: 'timeout', late: pending };
  if (!first.ok) return { cdm: 'unavailable', reason: 'rejected' };
  return { cdm: 'ready', version: versionOf(components) };
}

module.exports = { waitForCdm, versionOf, DEFAULT_TIMEOUT_MS };
