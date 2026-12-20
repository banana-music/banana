import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv } from './env.mjs';

export const BAD = '"><img src=x onerror=alert(1)>';
export const ESCAPED = '&quot;&gt;&lt;img src=x onerror=alert(1)&gt;';
export const read = rel => readFileSync(new URL('../../' + rel, import.meta.url), 'utf8');
export const ref = (kind, id, namespace = 'catalog') => ({ provider: 'appleMusic', namespace, kind, id });
export const track = (n, extra = {}) => ({ identity: { catalog: 'c' + n }, libraryId: null, title: 'Song ' + n, artist: 'Artist ' + n, album: 'Album ' + n, durationMs: 200000, ...extra });
export const shelf = (id, title, items) => ({ kind: 'shelf', reference: ref('shelf', id), title, items });
export const escRe = s => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
export const el = (ai, expanded = 'false') => ({ dataset: { ai }, getAttribute: () => expanded, getBoundingClientRect: () => ({ left: 0, right: 0, top: 0, bottom: 0 }), setAttribute() {}, focus() {} });

// Install the fake DOM before loading any UI modules. Each suite owns its request log.
export function installBrowseEnv(nextId) {
  const env = installEnv();
  globalThis.innerWidth = 1920; globalThis.innerHeight = 1080;
  const view = () => env.el('#view').innerHTML;
  env.el('#view').clientWidth = 1340;
  const sentLog = [];
  window.banana.appleBrowse = payload => {
    const id = ++nextId;
    env.calls.push(['appleBrowse', payload]);
    sentLog.push([id, payload]);
    return id;
  };
  const browses = () => env.calls.filter(c => c[0] === 'appleBrowse').map(c => c[1]);
  function lastId(viewName) {
    for (let i = sentLog.length - 1; i >= 0; i--) {
      if (sentLog[i][1].view === viewName) return sentLog[i][0];
    }
    return null;
  }
  function tok(act, label) {
    const m = new RegExp('data-act="' + act + '" data-ai="(a\\d+)"[^>]*aria-label="' + escRe(label) + '"').exec(view());
    assert.ok(m, act + ' ' + label + ' is drawn');
    return m[1];
  }

  /* Runs f with the view answering [data-fk="k"] and [data-fk^="k"] from the markup it has actually drawn at that moment, in
     document order (any other selector finds nothing), and with the page heading recordable. Returns what took focus, as
     [tag, data-fk] or ['h1']. The page body is the active element throughout, as after a redraw drops the focused button. */
  function withDrawnFocus(f) {
    const v = env.el('#view'), h1 = env.el('#view h1'), focused = [], real = v.querySelector;
    v.querySelector = sel => {
      const m = /^\[data-fk(\^?)="([^"]*)"\]$/.exec(sel);
      if (!m) return null;
      for (const t of v.innerHTML.matchAll(/<(\w+)\b([^>]*)>/g)) {
        const fk = /\bdata-fk="([^"]*)"/.exec(t[2]);
        if (fk && (m[1] ? fk[1].startsWith(m[2]) : fk[1] === m[2])) return { tag: t[1], focus: () => focused.push([t[1], fk[1]]) };
      }
      return null;
    };
    h1.focus = () => focused.push(['h1']);
    document.activeElement = document.body;
    try { f(); } finally { v.querySelector = real; h1.focus = () => {}; document.activeElement = null; }
    return focused;
  }

  return { env, view, sentLog, browses, lastId, tok, withDrawnFocus };
}
