'use strict';
// Sandboxed preload. The page gets exactly two functions: send(event) and onCommand(cb).
// Cheap size cap here; strict schema checks happen in the main process, which does not trust the page.
const { contextBridge, ipcRenderer } = require('electron');

const MAX_EVENT_BYTES = 256 * 1024;
let handler = null;

ipcRenderer.on('banana:command', (_event, json) => {
  if (!handler || typeof json !== 'string') return;
  try {
    handler(JSON.parse(json));
  } catch (_) {
    /* a throwing page handler must not break the bridge */
  }
});

contextBridge.exposeInMainWorld(
  'bananaBridge',
  Object.freeze({
    send(event) {
      let json;
      try {
        json = JSON.stringify(event);
      } catch (_) {
        return false;
      }
      if (typeof json !== 'string' || json.length > MAX_EVENT_BYTES) return false;
      ipcRenderer.send('banana:event', json);
      return true;
    },
    onCommand(cb) {
      if (typeof cb !== 'function') return false;
      handler = cb;
      return true;
    },
  }),
);
