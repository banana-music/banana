// Layout guards for windowed (narrow) sizes. Node has no layout engine, so these check the CSS rules
// that keep long titles from sizing the song table and keep the player bar inside small windows.
// The pixel proof lives in the PR (headless screenshots at several widths); these stop the rules
// from being dropped quietly.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join, dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const STYLES = join(ROOT, 'ui/styles');
const css = Object.fromEntries(readdirSync(STYLES).filter(f => f.endsWith('.css')).map(f => [f, readFileSync(join(STYLES, f), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '')]));

// Rules as [media max-width or null, selector list, declarations] from flat CSS with one level of @media.
function rules(src) {
  const out = [];
  const walk = (s, media) => {
    let i = 0;
    while (i < s.length) {
      const open = s.indexOf('{', i); if (open < 0) break;
      const head = s.slice(i, open).trim();
      let depth = 1, j = open + 1;
      while (depth && j < s.length) { if (s[j] === '{') depth++; else if (s[j] === '}') depth--; j++; }
      const body = s.slice(open + 1, j - 1);
      if (head.startsWith('@media')) { const m = /max-width:\s*(\d+)px/.exec(head); walk(body, m ? +m[1] : head); }
      else if (!head.startsWith('@')) out.push([media, head.split(',').map(x => x.trim()), body]);
      i = j;
    }
  };
  walk(src, null);
  return out;
}
const all = Object.values(css).flatMap(rules);
const decl = (body, prop) => { const m = new RegExp('(?:^|;)\\s*' + prop + '\\s*:\\s*([^;]+)').exec(body); return m ? m[1].trim() : null; };
const find = (selector, prop, media = null) => all.filter(([m, sels, body]) => m === media && sels.includes(selector) && decl(body, prop) !== null).map(([, , body]) => decl(body, prop)).pop() ?? null;

test('long titles and album names do not size the song table', () => {
  assert.equal(find('.tt .ti', 'contain'), 'inline-size');
  assert.equal(find('.tt td.al>.ellipsis', 'contain'), 'inline-size');
  // With covers the title cell still reserves the cover and its gap (44px + 14px).
  assert.equal(find('.tt.covers .ti', 'contain-intrinsic-inline-size'), '58px');
  assert.match(css['components.css'], /\.tt \.ti\{[^}]*padding-right:16px/);
});

test('the number column keeps a gap before the cover when it is squeezed', () => {
  const pad = find('.tt .n', 'padding-right');
  assert.ok(pad && parseFloat(pad) >= 12, 'padding-right on .tt .n is ' + pad);
  // The play button over the number (left 12px, 32px wide) still clears the gap at the squeezed width.
  assert.equal(find('.tt .n .rowplay', 'left'), '12px');
});

test('Up next titles truncate to one line', () => {
  assert.equal(find('.uprow .tl', 'white-space'), 'nowrap');
  assert.equal(find('.uprow .tl', 'text-overflow'), 'ellipsis');
  assert.equal(find('.uprow .tl', 'overflow'), 'hidden');
});

test('the player bar gives way to narrow windows down to the window minimum', () => {
  // Wide widths keep the fixed centre column; the narrow tiers switch to flex so the title shrinks first.
  assert.match(find('.bar', 'grid-template-columns'), /640px/);
  assert.match(find('.bar', 'grid-template-columns', 1180), /480px/);
  assert.equal(find('.bar', 'display', 960), 'flex');
  assert.equal(find('.right', 'flex', 960), 'none');
  const center = all.find(([m, sels, b]) => m === 960 && sels.includes('.center') && decl(b, 'max-width'));
  assert.ok(center, 'centre column has a max width at 960px');
  assert.ok(all.some(([m, sels, b]) => m === 960 && sels.includes('.now') && sels.includes('.center') && decl(b, 'flex') === '1 1 0'));
  const hidden640 = all.filter(([m, , b]) => m === 640 && decl(b, 'display') === 'none').flatMap(([, s]) => s);
  assert.ok(hidden640.includes('#npBtn') && hidden640.includes('.right .vol'), 'panel button and volume slider leave below 640px');
  const hidden420 = all.filter(([m, , b]) => m === 420 && decl(b, 'display') === 'none').flatMap(([, s]) => s);
  for (const s of ['#shufBtn', '#repBtn', '.now>.open', '.now>.art']) assert.ok(hidden420.includes(s), s + ' leaves below 420px');
  // The duration and play controls are never hidden at any width.
  for (const [m, sels, b] of all) if (m !== null && decl(b, 'display') === 'none') for (const s of ['#tDur', '#tPos', '#playBtn', '#prevBtn', '#nextBtn', '#muteBtn', '.prog', '#seek']) assert.ok(!sels.includes(s), s + ' hidden at ' + m);
});

test('the desktop window minimum leaves the main area usable beside the fixed sidebar', () => {
  const main = readFileSync(join(ROOT, 'crates/banana-desktop/src/main.rs'), 'utf8');
  const min = /with_min_inner_size\(LogicalSize::new\(([\d.]+),\s*([\d.]+)\)\)/.exec(main);
  assert.ok(min, 'desktop sets a minimum window size');
  const sidebar = parseFloat(/--sidebar:\s*(\d+)px/.exec(css['tokens.css'])?.[1]);
  assert.ok(sidebar > 0, 'the sidebar width is a fixed pixel token');
  assert.ok(+min[1] - sidebar >= 480, 'the main area is ' + (+min[1] - sidebar) + 'px at the minimum width');
  assert.ok(+min[2] >= 560, 'the minimum height ' + min[2] + 'px keeps the bar, the top bar and a song row in view');
  // The flexible bar tier (960px and below) is the one that applies at the minimum width.
  assert.ok(+min[1] <= 960 && all.some(([m, sels]) => m === 960 && sels.includes('.bar')), 'the narrow bar tier covers the minimum width');
});
