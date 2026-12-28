// Layout guards for windowed (narrow) sizes. Node has no layout engine, so these check the CSS rules
// that keep long titles from sizing the song table and keep the player bar inside small windows.
// The pixel proof lives in the PR (headless screenshots at several widths); these stop the rules
// from being dropped quietly.
import { componentSheets } from './componentStyles.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join, dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const STYLES = join(ROOT, 'ui/styles');
const css = Object.fromEntries(readdirSync(STYLES).filter(f => f.endsWith('.css')).map(f => [f, readFileSync(join(STYLES, f), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '')]));

// Rules as [media max-width or null, selector list, declarations] from flat CSS with one level of @media
// or @container. A container rule is keyed '<container name>:<max-width>'.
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
      else if (head.startsWith('@container')) { const n = /^@container\s+([\w-]+)/.exec(head), m = /max-width:\s*(\d+)px/.exec(head); walk(body, n && m ? n[1] + ':' + m[1] : head); }
      else if (!head.startsWith('@')) out.push([media, head.split(',').map(x => x.trim()), body]);
      i = j;
    }
  };
  walk(src, null);
  return out;
}
const all = Object.values(css).flatMap(rules);

test('component styles load once in cascade order between layout and genre tiles', () => {
  const html = readFileSync(join(ROOT, 'ui/index.html'), 'utf8');
  const links = [...html.matchAll(/<link rel="stylesheet" href="\/styles\/([^"]+)">/g)].map(m => m[1]);
  const first = links.indexOf('layout.css');
  assert.deepEqual(links.slice(first, first + componentSheets.length + 2),
    ['layout.css', ...componentSheets, 'genretiles.css']);
  assert.deepEqual(links.filter(name => componentSheets.includes(name)), componentSheets);
});
const decl = (body, prop) => { const m = new RegExp('(?:^|;)\\s*' + prop + '\\s*:\\s*([^;]+)').exec(body); return m ? m[1].trim() : null; };
const find = (selector, prop, media = null) => all.filter(([m, sels, body]) => m === media && sels.includes(selector) && decl(body, prop) !== null).map(([, , body]) => decl(body, prop)).pop() ?? null;

test('short narrow details pair the cover with the title and give actions the full row', () => {
  assert.match(css['responsive.css'], /@media \(max-height:720px\)\{\s*@container main \(max-width:760px\)/);
  assert.equal(find('.colhead', 'display', 'main:760'), 'grid');
  assert.equal(find('.colhead .cover', 'grid-row', 'main:760'), '1/4');
  assert.equal(find('.colhead .colacts', 'grid-column', 'main:760'), '1/-1');
});

test('long titles and album names do not size the song table', () => {
  assert.equal(find('.tt .ti', 'contain'), 'inline-size');
  assert.equal(find('.tt td.al>.ellipsis', 'contain'), 'inline-size');
  // With covers the title cell still reserves the cover and its gap (44px + 14px).
  assert.equal(find('.tt.covers .ti', 'contain-intrinsic-inline-size'), '58px');
  assert.match(css['tracks.css'], /\.tt \.ti\{[^}]*padding-right:16px/);
});

test('the number column keeps a gap before the cover when it is squeezed', () => {
  const pad = find('.tt .n', 'padding-right');
  assert.ok(pad && parseFloat(pad) >= 12, 'padding-right on .tt .n is ' + pad);
  // The play button over the number (left 27px, 32px wide) still clears the gap at the squeezed width.
  assert.equal(find('.tt .n .rowplay', 'left'), '27px');
});

// The live check found the bar's SoundCloud title and uploader at 0px and the Now playing credit cut
// off. These guard the rules behind the fix; only a live check can prove the pixels.
test('SoundCloud credit keeps its room in the bar and wraps in Now playing', () => {
  // No provider's bar text column grows to fill the bar; every column sizes to its own text and shrinks as one flex item,
  // so the heart sits right after the title block above a SoundCloud badge as it does for local and Apple songs.
  assert.equal(find('.now .sctext', 'flex'), null, 'the SoundCloud text column does not stretch past its text');
  assert.equal(find('.now>.heart', 'flex'), 'none', 'the heart never grows or shrinks');
  assert.equal(find('.now>.heart', 'margin-left'), '4px', 'the same gap follows every title block');
  assert.equal(find('.now .sclogo-bar img', 'height'), '10px');
  assert.equal(find('.now .sclogo-bar:focus-visible', 'outline-offset'), '-2px', 'the ring is not clipped by the column');
  // No SoundCloud rule may restyle the shared layout classes, and the logo has no rule as a grid.
  for (const [, sels, body] of all) {
    if (!sels.some(s => /\.sc|sclogo/.test(s))) continue;
    for (const s of sels) assert.doesNotMatch(s, /\.(?:bar|row)\b/, s);
    assert.notEqual(decl(body, 'display'), 'grid', sels.join(','));
  }
});

test('Up next titles truncate to one line', () => {
  assert.equal(find('.uprow .tl', 'white-space'), 'nowrap');
  assert.equal(find('.uprow .tl', 'text-overflow'), 'ellipsis');
  assert.equal(find('.uprow .tl', 'overflow'), 'hidden');
});

test('Up next rows line up with the heading at rest and slide right for the drag handle on hover and focus', () => {
  // The list reaches 4px further into the panel padding so rows end at the Clear button's right edge with the scrollbar clear of them.
  assert.equal(find('.uplist', 'margin-right'), '-8px');
  assert.equal(find('.uplist', 'padding-right'), '4px');
  assert.equal(find('.upbtn', 'position'), 'relative');
  assert.equal(find('.upgrip', 'position'), 'absolute');
  assert.equal(find('.upgrip', 'left'), '0');
  assert.equal(find('.upgrip', 'width'), '10px');
  assert.equal(find('.upgrip', 'margin-right'), null, 'the grip no longer takes a column at rest');
  assert.match(find('.upbtn', 'transition') || '', /^padding-left 130ms /);
  for (const s of ['.uprow:hover .upbtn[data-key]', '.uprow.hv .upbtn[data-key]', '.uprow:focus-within .upbtn[data-key]', '.uprow.lifted .upbtn[data-key]']) assert.equal(find(s, 'padding-left'), '18px', s);
  assert.equal(find('.uplist.drag-on .uprow:not(.lifted):not(.dropping) .upbtn[data-key]', 'padding-left'), '0', 'rows passed over during a drag stay at rest');
  assert.equal(find('.uplist.drag-on .uprow:not(.lifted):not(.dropping) .upbtn[data-key] .upgrip', 'opacity'), '0', 'their handles stay hidden');
  // Reduced motion: the shared motion rules remove the slide transition.
  assert.match(css['motion.css'], /\.reduce-motion \*[^{]*\{animation:none!important;transition:none!important\}/);
  assert.match(css['motion.css'], /@media \(prefers-reduced-motion:reduce\)\{[^}]*\*::after\{animation:none!important;transition:none!important\}/);
});

test('SoundCloud queue rows place the small cloud before the uploader at search-row size and colour', () => {
  assert.equal(find('.uprow .scmark', 'width'), '12px');
  assert.equal(find('.uprow .scmark', 'height'), '12px');
  assert.equal(find('.uprow .sclogo-row', 'color'), 'var(--faint)');
  assert.equal(find('.uprow .sclogo-row', 'display'), 'inline-flex');
  assert.equal(find('.findLogos', 'color'), 'var(--faint)', 'same colour as in search result rows');
});

test('Up next keeps its scrollbar gutter but shows the thumb only on hover, focus inside or drag', () => {
  // Both the panel and the full-screen queue use .uplist, so one set of rules covers them; the sidebar playlist list is separate.
  assert.equal(find('.uplist', 'scrollbar-gutter'), 'stable', 'the 4px gutter stays reserved so rows never shift');
  assert.equal(find('.uplist::-webkit-scrollbar', 'width'), '4px');
  assert.equal(find('.uplist::-webkit-scrollbar-thumb', 'background'), 'transparent', 'the thumb is invisible at rest');
  assert.equal(find('.uplist:hover::-webkit-scrollbar-thumb', 'background'), 'var(--b3)', 'hovering the list shows the thumb');
  assert.equal(find('.uplist:focus-within::-webkit-scrollbar-thumb', 'background'), 'var(--b3)', 'keyboard focus inside the list shows it');
  assert.equal(find('.uplist::-webkit-scrollbar-thumb:active', 'background'), 'var(--text2)', 'dragging the thumb keeps it visible and brightens it');
  assert.equal(find('.uplist.scroll-on::-webkit-scrollbar-thumb', 'background'), 'var(--b3)', 'the class the pointer and focus listeners set shows the thumb too');
  assert.equal(find('.uplist::-webkit-scrollbar-thumb:hover', 'background'), 'var(--text2)');
  const fallback = css['player.css'].slice(css['player.css'].indexOf('@supports not selector(::-webkit-scrollbar)'));
  assert.match(fallback, /\.uplist\{scrollbar-width:thin;scrollbar-color:transparent transparent\}/);
  assert.match(fallback, /\.uplist:hover,\.uplist:focus-within,\.uplist\.scroll-on,\.uplist:active\{scrollbar-color:var\(--b3\) transparent\}/);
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
  assert.ok(hidden640.includes('.right .vol'), 'the volume slider leaves below 640px');
  assert.equal(find('#npBtn', 'display', 1180), null, 'the arrow stays at every width');
  // Without a column of its own the panel lies over the page, under the arrow.
  assert.equal(find('.app .np', 'display', 1180), null);
  assert.equal(find('.app .np', 'position', 1180), 'absolute');
  assert.equal(find('.app .np', 'width', 1180), 'var(--np)');
  assert.equal(find('.app .np', 'bottom', 1180), '0', 'down to the player bar, whose row is not the panel\'s');
  for (const s of ['.help', '.gear']) assert.equal(find('.app:not(.no-np) .topbar ' + s, 'visibility', 1180), 'hidden', s + ' takes no focus under the open panel');
  assert.ok(+find('.app .np', 'z-index', 1180) < +find('.nparrow', 'z-index'), 'the arrow is above the panel');
  const hidden420 = all.filter(([m, , b]) => m === 420 && decl(b, 'display') === 'none').flatMap(([, s]) => s);
  for (const s of ['#shufBtn', '#repBtn', '.now>.barcover']) assert.ok(hidden420.includes(s), s + ' leaves below 420px');
  // The duration and play controls are never hidden at any width.
  for (const [m, sels, b] of all) if (m !== null && decl(b, 'display') === 'none') for (const s of ['#tDur', '#tPos', '#playBtn', '#prevBtn', '#nextBtn', '#muteBtn', '.prog', '#seek']) assert.ok(!sels.includes(s), s + ' hidden at ' + m);
});

test('an unavailable song keeps its title and reason beside Skip and Retry at every bar width', () => {
  // The buttons once took the title's room: at a 720px window the bar gives .now 180px and the title
  // got 0px. .now is now the size container, so the switch follows the width it really gets at every
  // bar tier (720-860, 961-1100 and 1181-1268px windows all land under 300px).
  assert.match(find('.now.un', 'container'), /^barnow\s*\/\s*inline-size$/);
  assert.equal(find('.nowfix', 'display'), 'contents', 'one row with the buttons while it fits, as shipped');
  const stack = 'barnow:299', bare = 'barnow:229';
  assert.equal(find('.nowin', 'display', stack), 'grid');
  assert.equal(find('.nowin', 'grid-template-areas', stack), '"art tx" "art fix"');
  assert.equal(find('.nowin', 'grid-template-columns', stack), '56px minmax(0,1fr)');
  assert.equal(find('.nowin>.ellipsis', 'grid-area', stack), 'tx');
  assert.equal(find('.nowin>.nowfix', 'grid-area', stack), 'fix');
  assert.equal(find('.nowin>.nowfix', 'display', stack), 'flex');
  assert.equal(find('.nowin>.barcover', 'grid-area', stack), 'art');
  // Stacked, an unavailable SoundCloud song has four lines (title, uploader, logo, Skip and Retry) in the 88px bar: measured at
  // 1280x800 they were 89px tall and Skip and Retry were cut off; the tightened stack is 83px.
  assert.equal(find('.nowin', 'row-gap', stack), '2px');
  assert.equal(find('.nowin .sclogo-bar', 'padding-block', stack), '1px');
  assert.equal(find('.nowin .tl', 'line-height', stack), '18px');
  assert.equal(find('.nowin .ar', 'line-height', stack), '16px');
  // With the big cover in the sidebar the small cover leaves the bar, so the text takes the full row.
  assert.equal(find('.nowin.no-cover', 'grid-template-areas', stack), '"tx" "fix"');
  assert.equal(find('.nowin.no-cover', 'grid-template-columns', stack), 'minmax(0,1fr)');
  // Under 230px the cover leaves: Skip and Retry are 98px together and lay on the heart while it stayed.
  assert.equal(find('.nowin>.barcover', 'display', bare), 'none');
  assert.equal(find('.nowin', 'grid-template-areas', bare), '"tx" "fix"');
  // The small-window tier reaches the unavailable cover too.
  const hidden420 = all.filter(([m, , b]) => m === 420 && decl(b, 'display') === 'none').flatMap(([, s]) => s);
  for (const s of ['.nowin>.barcover']) assert.ok(hidden420.includes(s), s + ' leaves below 420px');
  // Nothing in these tiers touches the available bar or the centre and right controls.
  for (const [m, sels] of all) if (typeof m === 'string' && m.startsWith('barnow:')) for (const s of sels) assert.match(s, /^\.nowin(?:[.> ]|$)/, s + ' in ' + m);
});

test('zoom counts: the bars follow the width of the page, not of the window', () => {
  // @media sees the unzoomed window, so at 720px and 120% zoom the 600px page got the wide rules and buttons lay
  // on each other, the cover and the title.
  assert.match(find('.bar', 'container'), /^playbar\s*\/\s*inline-size$/);
  assert.equal(find('.bar', 'grid-template-columns'), 'minmax(0,1fr) min(640px,calc(100% - 492px)) minmax(0,1fr)');
  assert.equal(find('.bar', 'grid-template-columns', 1180), 'minmax(0,1fr) min(480px,calc(100% - 420px)) minmax(0,1fr)');
  assert.equal(find('.now', 'min-width', 'playbar:712'), '176px', 'the song keeps room');
  assert.equal(find('.center', 'min-width', 'playbar:712'), '0');
  assert.equal(find('.right .vol', 'display', 'playbar:612'), 'none');
  assert.equal(find('.topbar .help', 'display', 'main:480'), 'none');
  assert.equal(find('.topbar #qk', 'display', 'main:580'), 'none');
  // Play, the neighbours and mute never hide.
  for (const [m, sels, b] of all) if (typeof m === 'string' && m.startsWith('playbar:') && decl(b, 'display') === 'none') assert.deepEqual(sels, ['.right .vol']);
  // A wide sidebar or panel is drawn narrower while the page is tight, down to their own minimums. The saved widths stay.
  assert.equal(find('#app', '--sidebar'), 'var(--side)');
  assert.match(find('body', '--side'), /^min\(var\(--sidebar\),max\(200px,/);
  assert.match(find('body', '--panel'), /^min\(var\(--np\),max\(300px,/);
});

test('the Now playing header buttons sit in one row, so the mini player button is never pushed off the top', () => {
  // .nphbtns is a bare span: without a rule its buttons stacked vertically (the markup shipped with the full screen and mini buttons).
  assert.equal(find('.nphbtns', 'display'), 'flex');
  assert.equal(find('.nphbtns', 'align-items'), 'center');
  assert.equal(find('.nphbtns', 'gap'), '4px');
});

// The main window's sizes, from the Windows source and from the macOS one.
const windowSizes = file => Object.fromEntries([...readFileSync(join(ROOT, 'crates/banana-desktop/src', file), 'utf8').matchAll(/with_(min_inner_size|inner_size)\(LogicalSize::new\(([\d.]+),\s*([\d.]+)\)\)/g)].map(([, name, width, height]) => [name, [+width, +height]]));

test('the desktop window minimum leaves the main area usable beside the fixed sidebar', () => {
  const sidebar = parseFloat(/--sidebar:\s*(\d+)px/.exec(css['tokens.css'])?.[1]);
  assert.ok(sidebar > 0, 'the sidebar width is a fixed pixel token');
  for (const file of ['main.rs', 'mac.rs']) {
    const min = windowSizes(file).min_inner_size;
    assert.ok(min, file + ' sets a minimum window size');
    assert.ok(min[0] - sidebar >= 480, file + ': the main area is ' + (min[0] - sidebar) + 'px at the minimum width');
    assert.ok(min[1] >= 560, file + ': the minimum height ' + min[1] + 'px keeps the bar, the top bar and a song row in view');
    // The flexible bar tier (960px and below) is the one that applies at the minimum width.
    assert.ok(min[0] <= 960 && all.some(([m, sels]) => m === 960 && sels.includes('.bar')), file + ': the narrow bar tier covers the minimum width');
  }
});

test('the macOS window opens at the size of the Windows one', () => {
  assert.deepEqual(windowSizes('mac.rs'), windowSizes('main.rs'));
  assert.deepEqual(windowSizes('mac.rs').inner_size, [1366, 860]);
});

// R1 shell (HANDOFF "Layout" and "Visual rules", measured on the 1920x1080 stills).
const tokens = sel => Object.fromEntries([...(all.find(([m, s]) => m === null && s.length === 1 && s[0] === sel)?.[2] ?? '').matchAll(/(--[\w-]+)\s*:\s*([^;]+)/g)].map(([, k, v]) => [k, v.trim()]));
const dark = tokens(':root'), light = tokens(':root.light');

test('the shell grid is 240px sidebar, flexible main, 340px Now playing and an 88px bar', () => {
  assert.equal(dark['--sidebar'], '240px');
  assert.equal(dark['--np'], '340px');
  assert.equal(dark['--bar'], '88px');
  assert.equal(find('.app', 'grid-template-columns'), 'var(--sidebar) minmax(0,1fr) var(--np)');
  assert.equal(find('.app', 'grid-template-rows'), 'minmax(0,1fr) var(--bar)');
  assert.equal(find('.app', 'grid-template-areas'), '"side main np" "bar bar bar"');
  // Turning the panel off gives main its space.
  assert.equal(find('.app.no-np', 'grid-template-columns'), 'var(--sidebar) minmax(0,1fr) 0');
  assert.ok(all.some(([m, s, b]) => m === null && s.includes('.app.no-np.np-gone .np') && decl(b, 'display') === 'none'));
});

test('only the main area scrolls', () => {
  assert.equal(find('.main', 'overflow-y'), 'auto');
  assert.equal(find('.app', 'overflow'), 'hidden');
  assert.equal(find('.side', 'overflow'), 'hidden');
  assert.equal(find('.np', 'overflow'), 'hidden');
  assert.equal(find('.bar', 'overflow'), 'hidden');
  assert.match(css['base.css'], /html,body\{[^}]*overflow:hidden/);
  // No other rule lets a shell region scroll, at any width.
  for (const [m, sels, b] of all) for (const s of ['.app', '.side', '.np', '.bar', 'html', 'body']) if (sels.includes(s)) for (const p of ['overflow', 'overflow-y']) assert.ok(!/auto|scroll/.test(decl(b, p) || ''), s + ' ' + p + ' at ' + m);
});

test('each shell region takes its HANDOFF surface from a token, set in one place', () => {
  assert.equal(dark['--bg'], '#0E0D0B');
  assert.equal(dark['--side-bg'], 'var(--bg)');
  assert.equal(dark['--np-bg'], 'var(--s2)');
  assert.equal(dark['--s2'], '#14120F');
  assert.equal(dark['--bar-bg'], 'var(--s3)');
  assert.equal(dark['--s3'], '#161410');
  assert.equal(dark['--bar-line'], 'var(--b2)');
  assert.equal(dark['--b2'], '#24211A');
  assert.equal(find('.side', 'background'), 'var(--side-bg)');
  assert.equal(find('.np', 'background'), 'var(--np-bg)');
  assert.equal(find('.bar', 'background'), 'var(--bar-bg)');
  assert.equal(find('.bar', 'border-top'), '1px solid var(--bar-line)');
  // The frames are drawn by layout.css only, so restyling a region's contents cannot repaint the frame.
  // Any background-* property on any selector that ends at a frame (".side", ".app .np", "#app .bar"...).
  for (const [f, src] of Object.entries(css)) if (f !== 'layout.css') for (const [m, sels, b] of rules(src)) for (const s of sels) if (/(^|[\s>+~])\.(side|np|bar)$/.test(s)) assert.ok(!/(^|;)\s*background[\w-]*\s*:/.test(b), s + ' sets a background in ' + f + (m === null ? '' : ' at ' + m));
});

test('content views take their HANDOFF surfaces and text from tokens with light values', () => {
  for (const k of ['--text-soft', '--ghost-bg', '--ghost-line', '--chip-bg', '--chip-line']) { assert.ok(dark[k], k + ' in :root'); assert.ok(light[k], k + ' in :root.light'); }
  // Measured on the stills: outlined buttons are a 4% light fill with a 25% edge; chips 8% and 16%.
  assert.equal(dark['--ghost-bg'], 'rgba(245,241,230,.04)');
  assert.equal(dark['--ghost-line'], 'rgba(245,241,230,.25)');
  assert.equal(find('.btn.ghost', 'background'), 'var(--ghost-bg)');
  assert.equal(find('.chip', 'background'), 'var(--chip-bg)');
  assert.equal(find('.chip', 'height'), '28px');
});

test('content titles use the HANDOFF medium weight', () => {
  // Card, playlist, song and top-song titles are Inter 500 in the stills; section headings stay bold.
  for (const s of ['.card .t', '.plrow .t', '.plcard .t', '.tt .ti .tl', '.bigrow .tl', '.latest .t', '.byline']) assert.equal(find(s, 'font-weight'), '500', s);
  assert.equal(find('.sechead h2', 'font-weight'), '700');
  assert.equal(find('.pagehead h1', 'font-size'), '40px');
  // Buttons with a leading icon: a 14px icon and a tighter left edge.
  assert.equal(find('.btn svg', 'width'), '14px');
  assert.equal(find('.btn:has(>svg)', 'padding-left'), '18px');
});

test('every shell token has a light value', () => {
  const shell = ['--side-bg', '--np-bg', '--bar-bg', '--bar-line', '--nav-text', '--nav-on', '--circle', '--circle-off', '--circle-off-o', '--field', '--field-line', '--placeholder', '--kbd-bg', '--kbd-line'];
  for (const k of shell) { assert.ok(dark[k], k + ' in :root'); assert.ok(light[k], k + ' in :root.light'); }
  for (const k of Object.keys(light)) assert.ok(k in dark, k + ' is only defined for light');
});

test('the search placeholder keeps 4.5:1 contrast on its field', () => {
  const plain = v => { const m = /^#([0-9A-F]{6})$/i.exec(v); return m ? [0, 2, 4].map(i => parseInt(m[1].slice(i, i + 2), 16)) : null; };
  // A see-through field is measured where it sits: blended over the page background.
  const hex = (v, t = dark) => { const m = /^rgba\((\d+),(\d+),(\d+),([\d.]+)\)$/.exec(v); if (!m) return plain(v); const under = plain(res(t, '--bg')), a = +m[4]; return [1, 2, 3].map((i, k) => Math.round(+m[i] * a + under[k] * (1 - a))); };
  const res = (t, v) => { let x = t[v]; for (let i = 0; i < 4 && x && x.startsWith('var('); i++) x = t[x.slice(4, -1)] ?? dark[x.slice(4, -1)]; return x; };
  const lum = c => { const [r, g, b] = c.map(v => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
  for (const [name, t] of [['dark', dark], ['light', { ...dark, ...light }]]) {
    const fg = hex(res(t, '--placeholder'), t), bg = hex(res(t, '--field'), t);
    assert.ok(fg && bg, name + ' placeholder and field are plain colours');
    const [hi, lo] = [lum(fg), lum(bg)].sort((a, b) => b - a);
    assert.ok((hi + 0.05) / (lo + 0.05) >= 4.5, name + ' placeholder contrast ' + ((hi + 0.05) / (lo + 0.05)).toFixed(2));
  }
});

// R3 chrome: motion and the player chrome.
test('reduced motion stops hover lifts, fades, pop-ins and the moving bars, and the startup reveal still runs', () => {
  const m = css['motion.css'];
  assert.match(m, /\.reduce-motion \*,\.reduce-motion \*::before,\.reduce-motion \*::after\{animation:none!important;transition:none!important\}/);
  assert.match(m, /\.reduce-motion dialog::backdrop\{animation:none!important\}/);
  // Pseudo-elements other than ::before/::after are outside "*": the slider thumb fade needs its own rule.
  assert.match(m, /\.reduce-motion input\[type=range\]::-webkit-slider-thumb\{transition:none!important\}/);
  assert.match(m, /@media \(prefers-reduced-motion:reduce\)\{[^@]*input\[type=range\]::-webkit-slider-thumb\{transition:none!important\}/);
  assert.match(m, /\.reduce-motion \.card:hover \.open \.art,\.reduce-motion \.circ:hover \.open \.art\{transform:none;box-shadow:none\}/);
  // The OS preference also works before motion.js has run.
  const media = all.find(([mm]) => typeof mm === 'string' && mm.includes('prefers-reduced-motion'));
  assert.ok(media, 'a prefers-reduced-motion block');
  assert.ok(Object.values(css).every(src => !/\.reduce(?![-\w])/.test(src)), 'the old .reduce class is gone');
  // The reveal rule is an id selector, so the blanket "animation:none" above cannot switch it off.
  const reveal = all.find(([, sels]) => sels.includes('html:not(.ready) #app'));
  assert.ok(reveal && /animation:boot-reveal 0s 3s forwards!important/.test(reveal[2]));
  assert.ok(/#app/.test(reveal[1][0]), 'outranks .reduce-motion *');
});

test('the playing indicator is the supplied now-playing mark, bounces only while playing and holds still when paused or reduced', () => {
  const mark = css['now-playing-mark.css'];
  assert.ok(mark, 'now-playing-mark.css is linked and shipped');
  // The canvas lies exactly over the still mark, which hides only while the canvas is there (playingMark.test.mjs has the rest).
  assert.match(mark, /\.bn-np > canvas \{ position: absolute; left: 0; top: 0; width: 100%; height: 100%; \}/);
  assert.match(mark, /\.bn-np\.is-moving > svg \{ visibility: hidden; \}/);
  // An endless animation in the stylesheet would have the screen show every frame it can, up to 180 a second.
  assert.doesNotMatch(mark, /animation|@keyframes/);
  assert.doesNotMatch(readFileSync(join(ROOT, 'ui/js/ui/playingMark.js'), 'utf8'), /\.animate\(/);
  // The bars are spans too: a row rule that hides the number must not reach inside the mark.
  assert.doesNotMatch(css['search.css'], /\.findNum span/);
  assert.match(css['tracks.css'], /\.bn-np\{overflow:visible\}/);
  assert.match(css['tracks.css'], /\.tt tr\.playing \.n \.bn-np\{display:block\}/);
  assert.match(css['tracks.css'], /\.tt \.n \.bn-np\{display:none;position:absolute;left:31px;top:50%;margin-top:-8\.75px;overflow:visible\}/);
  assert.match(css['sonic-mode.css'], /\.bn-brand__mark \{ overflow: visible; \}/);
  assert.match(css['sidebar.css'], /:root\.light \.brand \.bn-np g\{fill:var\(--text\)\}/);
  assert.doesNotMatch(css['motion.css'], /\.bars|@keyframes wave/);
  assert.doesNotMatch(Object.values(css).join('\n'), /\.bars/);
  const html = readFileSync(join(ROOT, 'ui/index.html'), 'utf8');
  assert.match(html, /<link rel="stylesheet" href="\/styles\/now-playing-mark\.css">/);
  assert.match(html, /class="bn-np bn-np--m brand-mark" aria-hidden="true"><svg class="bn-brand__mark bn-still" width="34" height="22" viewBox="13 24 98 66"/);
});

test('the player bar times sit at the ends of the seek bar, like the HANDOFF', () => {
  assert.equal(find('.prog', 'grid-template-columns'), 'minmax(40px,auto) minmax(0,1fr) minmax(40px,auto)');
  assert.equal(find('.prog .tm:last-child', 'text-align'), 'right');
  assert.equal(find('.prog .tm:first-child', 'text-align'), null, 'the first time keeps the start alignment');
});

test('the Now playing panel keeps the HANDOFF inner edges and queue rhythm', () => {
  assert.equal(find('.np', 'padding'), '0 23px 0 24px');
  assert.equal(find('.uprow', 'min-height'), '52px');
  assert.equal(find('.uprow', 'flex'), 'none', 'full queues never shrink a row so its controls stay inside it');
  assert.equal(find('.uprow', 'flex-wrap'), 'wrap');
  assert.equal(find('.upend', 'flex'), 'none', 'the end of the row keeps its width');
  assert.equal(find('.upside', 'display'), 'grid', 'Remove and the duration share a grid cell');
  assert.equal(find('.upside>.tm', 'grid-area'), '1/1');
  assert.equal(find('.upside>.tm', 'pointer-events'), 'none', 'duration text cannot intercept Remove');
  assert.equal(find('.upside>.upact', 'grid-area'), '1/1');
  assert.equal(find('.autospark', 'opacity'), null, 'the autoplay sparkle always shows');
  assert.equal(find('.autospark', 'flex'), 'none', 'the artist is cut before the sparkle is');
  assert.equal(find('.uprow .upside>.upact:not(:disabled)', 'pointer-events', '@media (hover:none)'), 'auto');
  assert.equal(find('.upacts', 'flex'), null, 'the old own-line arrow strip is gone');
  assert.equal(find('.uplist', 'gap'), '8px');
  assert.equal(find('.uprow .art', 'width'), '40px');
});

// Sidebar slingshot: the overlay, its motion and the reduced-motion fade.
test('the slingshot highlight is a click-through overlay placed with custom properties', () => {
  assert.equal(find('.sling', 'position'), 'absolute');
  assert.equal(find('.sling', 'pointer-events'), 'none');
  // The row hover is the reference's own fill (#1C1B1A on the dark sidebar), the same in the overlay and the plain row.
  assert.equal(find('.sling', 'background'), 'var(--row-hover)');
  assert.equal(dark['--row-hover'], '#1C1B1A');
  assert.equal(dark['--nav-on'], '#221F17', 'the open row and current page fill of the references');
  assert.equal(find('.sling', 'opacity'), '0');
  assert.equal(find('.sling.on', 'opacity'), '1');
  // Stacking: the overlay is under the rows, so the opaque current-page fill hides it and labels stay clean.
  assert.equal(find('.sling', 'z-index'), '0');
  for (const s of ['.sling-on .navitem', '.sling-on .plrow']) { assert.equal(find(s, 'position'), 'relative', s); assert.equal(find(s, 'z-index'), '1', s); }
  assert.equal(find('.navitem[aria-current="page"]', 'background'), 'var(--nav-on)');
  assert.equal(find('.plrow[aria-current="page"]', 'background'), 'var(--nav-on)');
  for (const k of ['--nav-on', '--s5']) for (const t of [dark, light]) if (t[k]) assert.match(t[k], /^(#[0-9A-Fa-f]{6}|var\(--s\d\))$/, k + ' is an opaque colour');
  for (const [prop, v] of [['left', 'var(--sl,0)'], ['right', 'var(--sr,0)'], ['top', 'var(--st,0)'], ['bottom', 'var(--sb,0)']]) assert.equal(find('.sling', prop), v);
  assert.equal(find('.side', 'position'), 'relative', 'the overlay is placed inside the sidebar');
  // The overlay draws the row hover only once the script runs; without it the plain row hover stays.
  assert.equal(find('.navitem:hover', 'background'), 'var(--hover)');
  assert.equal(find('.plrow:hover', 'background'), 'var(--row-hover)');
  assert.equal(find('.sling-on .navitem:hover:not([aria-current])', 'background'), 'transparent');
  assert.equal(find('.sling-on .plrow:hover:not([aria-current])', 'background'), 'transparent');
  // Keyboard focus and the current page are untouched: nothing here removes an outline or the active fill.
  for (const [, sels, b] of all) if (sels.some(s => /\.sling/.test(s))) assert.doesNotMatch(b, /outline/, sels.join());
  assert.equal(find('.navitem[aria-current="page"]', 'background'), 'var(--nav-on)');
  assert.match(css['base.css'], /:focus-visible\{outline:2px solid var\(--text\)/);
});

test('the slingshot throws the leading edge ahead with overshoot and lets the trailing edge follow', () => {
  const dn = find('.sling.dn', 'transition'), up = find('.sling.up', 'transition');
  const parts = t => Object.fromEntries(t.split(/,(?![^(]*\))/).map(x => x.trim()).map(x => [x.split(' ')[0], x.slice(x.indexOf(' ') + 1)]));
  const d = parts(dn), u = parts(up);
  // Durations are tokens, not literals: the throw is shorter than the trail so the leading edge arrives first.
  assert.equal(dark['--t-throw'], '.3s'); assert.equal(dark['--t-trail'], '.46s');
  assert.ok(!('--t-throw' in light) && !('--t-trail' in light), 'motion tokens are theme-independent');
  assert.ok(parseFloat(dark['--t-throw']) < parseFloat(dark['--t-trail']), 'the leading edge arrives first');
  // Down: the bottom edge leads (overshooting curve), the top edge trails (plain ease).
  assert.equal(d.bottom, 'var(--t-throw) cubic-bezier(.2,1.45,.4,1)');
  assert.equal(d.top, 'var(--t-trail) cubic-bezier(.3,0,.2,1)');
  // Up mirrors it.
  assert.equal(u.top, d.bottom); assert.equal(u.bottom, d.top);
  assert.equal(d.opacity, 'var(--t-fast) ease-out');
  assert.equal(find('.sling.snap', 'transition'), 'none', 'placing without travel');
  // Overshoot of a CSS cubic-bezier(.., y1, .., 1): the peak of the curve above 1, as a share of the travel.
  const peak = c => { const y1 = +/cubic-bezier\([^,]+,([\d.]+)/.exec(c)[1]; let m = 0; for (let i = 0; i <= 1000; i++) { const t = i / 1000; m = Math.max(m, 3 * (1 - t) ** 2 * t * y1 + 3 * (1 - t) * t * t + t ** 3); } return m - 1; };
  assert.ok(peak(d.bottom) < 0.08, 'a neighbour move overshoots by ' + peak(d.bottom).toFixed(3) + ' of its travel');
  // A long throw leads with a much softer curve, and the trailing edge keeps its own.
  const fd = parts(find('.sling.dn.far', 'transition')), fu = parts(find('.sling.up.far', 'transition'));
  assert.equal(fd.bottom, 'var(--t-throw) cubic-bezier(.2,1.15,.4,1)'); assert.equal(fd.top, d.top);
  assert.equal(fu.top, fd.bottom); assert.equal(fu.bottom, fd.top);
  assert.ok(peak(fd.bottom) < 0.02 && peak(fd.bottom) < peak(d.bottom) / 3, 'a long throw overshoots by only ' + peak(fd.bottom).toFixed(4) + ' of its travel');
  // No other transition on the overlay carries a literal duration.
  for (const [, sels, b] of all) if (sels.some(s => /\.sling/.test(s)) && /transition/.test(b)) assert.doesNotMatch(b, /[\s,]\.?\d+(\.\d+)?m?s[\s,;!]|[\s,]\.\d+s$/, sels.join() + ' uses a duration token');
});

test('reduced motion turns the slingshot into a plain fade, with or without motion.js', () => {
  assert.equal(find('.reduce-motion .sling', 'transition'), 'opacity var(--t-fast) linear!important');
  const media = all.find(([m, sels]) => typeof m === 'string' && m.includes('prefers-reduced-motion') && sels.includes('.sling'));
  assert.ok(media, 'the OS preference rule also covers the overlay');
  assert.match(media[2], /transition:opacity var\(--t-fast\) linear!important/);
  // The blanket reduce rule alone would remove the fade, so the overlay's own rule has to outrank it.
  assert.ok(/^\.reduce-motion \.sling$/.test('.reduce-motion .sling') && css['motion.css'].indexOf('.reduce-motion .sling') > css['motion.css'].indexOf('.reduce-motion *,'));
});

test('slingshot.js moves the overlay only through CSSOM custom properties and never touches focus', () => {
  const src = readFileSync(join(ROOT, 'ui/js/slingshot.js'), 'utf8');
  assert.doesNotMatch(src, /\.focus\(|\.blur\(|\.click\(|cssText|\.style\.[a-zA-Z]+\s*=|setAttribute\(\s*['"]style/);
  assert.match(src, /hl\.style\.setProperty\(k, v \+ 'px'\)/);
  assert.match(src, /'--sl'.*'--sr'.*'--st'.*'--sb'/s);
  // Delegated on the sidebar: no per-row listeners, and the sidebar renderers re-sync after rebuilding the lists.
  assert.equal(find('.sling-on .pllist', 'z-index'), '1', 'masked list stays above the highlight');
  assert.match(src, /side\.addEventListener\('pointerover'/);
  assert.doesNotMatch(src, /querySelectorAll|forEach/);
  const sidebar = readFileSync(join(ROOT, 'ui/js/views/sidebar.js'), 'utf8');
  assert.equal((sidebar.match(/syncSling\(\);/g) || []).length, 3, 'nav, playlist search row and playlist list');
  assert.match(readFileSync(join(ROOT, 'ui/js/main.js'), 'utf8'), /initSlingshot\(\);/);
});

// The artist page (HANDOFF screens 06 and 07): the CSS the layout stands on. The pixel proof is the screenshots with the PR.
test('the artist page: round avatar, two columns of 80px rows, the latest release beside them', () => {
  assert.equal(find('.arthead .avatar', 'width'), '232px');
  assert.equal(find('.arthead .avatar', 'height'), '232px');
  assert.equal(find('.arthead .avatar', 'border-radius'), '50%');
  assert.equal(find('.arthead', 'align-items'), 'center');
  assert.equal(find('.arthead .roundbtn.play', 'width'), '64px');
  assert.equal(find('.artgrid', 'grid-template-columns'), '240px minmax(0,1fr)');
  assert.equal(find('.artgrid.solo', 'grid-template-columns'), 'minmax(0,1fr)', 'without a latest release the songs take the width');
  assert.equal(find('.topsongs', 'grid-template-columns'), 'repeat(2,minmax(0,1fr))');
  assert.equal(find('.bigrow', 'height'), '80px');
  assert.equal(find('.bigrow', 'border-radius'), '10px');
  assert.equal(find('.bigrow', 'width'), '100%', 'the whole row is the button');
  assert.equal(find('.latest .art', 'width'), '240px');
  assert.equal(find('.arthead h1', 'overflow-wrap'), 'anywhere', 'a long name wraps instead of widening the page');
});

test('a big row shows its play mark on hover and on keyboard focus, and the mark is not the only way in', () => {
  assert.equal(find('.bplay', 'opacity'), '0');
  assert.ok(all.some(([m, sels]) => m === null && sels.includes('.bigrow:hover .bplay') && sels.includes('.bigrow:focus-visible .bplay')));
  assert.equal(find('.bigrow:hover .bplay', 'opacity'), '1');
  // The mark is the one yellow part of a row: the accent is for play buttons.
  assert.match(css['artist.css'], /\.bplay svg\{[^}]*background:var\(--accent\)/);
  assert.equal(find('.bplay', 'transition'), 'opacity var(--t-fast)', 'a fade that Reduce animations and the OS setting turn off');
  assert.match(css['motion.css'], /\.reduce-motion \*,[^{]*\{animation:none!important;transition:none!important\}/);
});

test('the artist page at narrow widths: the latest release stacks above one column of songs and nothing is hidden', () => {
  assert.equal(find('.artgrid', 'grid-template-columns', 'main:1000'), 'minmax(0,1fr)');
  assert.notEqual(find('.latest', 'display', 'main:1000'), 'none', 'the latest release stays');
  assert.equal(find('.latest', 'display', 'main:1000'), 'grid');
  assert.equal(find('.latest .art', 'width', 'main:1000'), '132px');
  assert.equal(find('.arthead .avatar', 'width', 'main:1000'), '180px');
  assert.equal(find('.arthead h1', 'font-size', 'main:1000'), '54px');
  assert.equal(find('.topsongs', 'grid-template-columns', 'main:760'), 'minmax(0,1fr)');
  // Albums and Fans also like are grids of whole columns, set from the width of the main area.
  assert.equal(find('.shelf', 'grid-template-columns'), 'repeat(var(--cols,6),minmax(0,1fr))');
});

test('Latest release is never hidden, and only a card that is a button looks like a link', () => {
  // No rule in any media or container query takes the latest release off the page.
  for (const [media, sels, body] of all) {
    if (sels.some(sel => /(^|[\s,>])\.latest(\s|$|[.:#\[])/.test(sel))) assert.doesNotMatch(body, /display\s*:\s*none/, `${media} ${sels.join()}`);
  }
  // It stays a compact row at the widest narrow breakpoint, and stacks above the songs.
  assert.equal(find('.latest', 'display', 'main:1000'), 'grid');
  assert.equal(find('.artgrid', 'grid-template-columns', 'main:1000'), 'minmax(0,1fr)');
  // A static card has no underline on hover and no hover play: only a title that is a button, and only .card with a .hoverplay.
  assert.equal(find('.card .t:hover', 'text-decoration'), null);
  assert.equal(find('.card button.t:hover', 'text-decoration'), 'underline');
  assert.equal(find('.latest .t:hover', 'text-decoration'), null);
  // A long album title takes two lines before it is cut.
  assert.equal(find('.card .t.two', 'white-space'), 'normal');
  assert.equal(find('.card .t.two', '-webkit-line-clamp'), '2');
});

// PR1 shell polish: top bar divider, resizable sidebars, appearance zoom, Settings surface and nav icons.
test('the top bar has the same thin neutral divider as the side frames and no duplicate stuck shadow', () => {
  assert.equal(find('.topbar', 'border-bottom'), '1px solid var(--b1)');
  assert.equal(find('.tint.active + .topbar', 'border-bottom-color'), 'transparent');
  assert.equal(find('.topbar.stuck', 'box-shadow'), null, 'the divider replaces the stuck shadow');
  assert.match(css['controls.css'], /\.topbar\.stuck\{background:var\(--scrim\);backdrop-filter:blur\(14px\)\}/);
});

test('resize handles are narrow centered hit areas with the spring pill, hidden with the right panel', () => {
  assert.equal(find('.rz-handle', 'position'), 'absolute');
  assert.equal(find('.rz-handle', 'top'), '0');
  assert.equal(find('.rz-handle', 'bottom'), 'var(--bar)');
  assert.equal(find('.rz-handle', 'left'), 'var(--sidebar)');
  assert.equal(find('.rz-handle', 'width'), '14px');
  assert.equal(find('.rz-handle', 'margin-left'), '-7px');
  assert.equal(find('.rz-handle', 'cursor'), 'col-resize');
  assert.equal(find('.rz-handle', 'z-index'), '30');
  assert.equal(find('.rz-handle.right', 'left'), 'calc(100% - var(--np))');
  assert.equal(find('.app.no-np .rz-handle.right', 'display'), 'none');
  assert.equal(find('.rz-handle.right', 'display', 1180), 'none');
  assert.equal(find('.rz-pill', 'width'), '4px');
  assert.equal(find('.rz-pill', 'height'), '44px');
  assert.equal(find('.rz-pill', 'background'), '#FFD23F');
  assert.equal(find('.rz-pill', 'opacity'), '0');
  assert.equal(find('.rz-pill', 'transform'), 'scaleY(0)');
  for (const sel of ['.rz-handle:hover .rz-pill', '.rz-handle:focus-visible .rz-pill', '.rz-handle.is-dragging .rz-pill']) {
    assert.equal(find(sel, 'opacity'), '1', sel);
    assert.equal(find(sel, 'transform'), 'scaleY(1)', sel);
  }
  assert.equal(find('.rz-handle.is-dragging .rz-pill', 'width'), '6px');
  assert.equal(find('.rz-handle.is-dragging .rz-pill', 'margin-left'), '-3px');
  assert.equal(find('html.rz-active *', 'cursor'), 'col-resize!important');
  assert.equal(find('html.rz-active *', 'user-select'), 'none!important');
  assert.match(css['layout.css'], /@media \(prefers-reduced-motion: reduce\)\{\.rz-pill\{transition:none\}\}/);
  const html = readFileSync(join(ROOT, 'ui/index.html'), 'utf8');
  assert.match(html, /<div class="rz-handle" id=left-handle role=separator aria-orientation=vertical aria-label="Resize sidebar" tabindex=0><span class=rz-pill><\/span><\/div>/);
  assert.match(html, /<div class="rz-handle right" id=right-handle role=separator aria-orientation=vertical aria-label="Resize Now playing panel" tabindex=0><span class=rz-pill><\/span><\/div>/);
});

test('CSS zoom scales the whole page and the app box fills the logical viewport at 90-120%', () => {
  assert.match(css['layout.css'], /html\{--ui-zoom:1;--ui-view-w:100vw;--ui-view-h:100vh;zoom:var\(--ui-zoom\)\}/);
  assert.equal(find('.app', 'width'), 'var(--ui-view-w)');
  assert.equal(find('.app', 'height'), 'var(--ui-view-h)');
  assert.equal(find('.app', 'position'), 'relative');
  // Dialogs size from the logical viewport behind zoom, so they never exceed the visual window at 120%.
  assert.equal(find('#settings:has(#zoomRange)', 'zoom'), 'calc(1 / var(--ui-zoom))');
  assert.equal(find('.setwin', 'width'), 'min(980px,calc(var(--ui-view-w,100vw) - 48px))');
  assert.equal(find('.setwin', 'height'), 'min(680px,calc(var(--ui-view-h,100vh) - 48px))');
  assert.equal(find('.prompt', 'width'), 'min(440px,calc(var(--ui-view-w,100vw) - 32px))');
  assert.equal(find('.prompt', 'max-height'), 'calc(var(--ui-view-h,100vh) - 32px)');
});

test('Settings is darker neutral near-black with yellow kept for switches and focus', () => {
  assert.equal(find('.setwin', 'background'), 'var(--s1)');
  assert.equal(find('.setwin', 'border'), '1px solid var(--b1)');
  assert.equal(find('.snav', 'background'), 'var(--bg)');
  assert.equal(find('.scard', 'background'), 'var(--s2)');
  assert.equal(find('.sbody::-webkit-scrollbar-thumb', 'border'), '2px solid var(--s1)');
  assert.equal(find('.snav [role=tab][aria-selected="true"]', 'background'), 'var(--s4)');
  assert.equal(find('.snav [role=tab][aria-selected="true"]', 'color'), 'var(--text)');
  assert.equal(find('.seg', 'background'), 'var(--s3)');
  assert.equal(find('.seg [role=radio][aria-checked="true"]', 'background'), 'var(--s4)');
  assert.equal(find('.seg [role=radio][aria-checked="true"]', 'color'), 'var(--text)');
  assert.equal(find('.switch[aria-checked="true"]', 'background'), 'var(--accent)');
  assert.equal(find('.setwin :focus-visible', 'outline-color'), 'var(--accent-text)');
  assert.equal(find('.setwin input[type=range]', '--fill'), 'var(--text2)');
  assert.equal(find('.kib', 'width'), '36px');
  assert.equal(find('.ksld.w160 input[type=range]', 'width'), '160px');
  // Both themes get every colour from tokens (no raw settings-only hex values).
  assert.doesNotMatch(css['settings.css'], /#[0-9A-Fa-f]{3,8}\b/, 'Settings colours come from the theme tokens');
});

// A 720px window at 120% zoom leaves a Settings card 239px: names were cut to nothing, controls went past the card, and the
// page scrolled sideways. The card's own width decides, because @media sees the window without the zoom.
test('a narrow Settings card keeps whole names, and controls with no room beside them go below', () => {
  const narrow = 'settings:520', narrowest = 'settings:326';
  assert.match(find('.sbody', 'container'), /^settings\s*\/\s*inline-size$/);
  // In a wide card the group is not a box: each control is laid out by the row, as before.
  assert.equal(find('.kctl', 'display'), 'contents');
  for (const row of ['.krow', '.igrow', '.kkeyrow']) assert.equal(find(row, 'flex-wrap', narrow), 'wrap', row);
  assert.equal(find('.kctl', 'display', narrow), 'flex');
  for (const group of ['.kctl', '.kkeys']) assert.equal(find(group, 'margin-left', narrow), 'auto', group + ' ends at the right edge, beside the name or below it');
  // The name takes the lines it needs. A long second line wraps beside the controls and does not send them below.
  assert.equal(find('.kname', 'white-space', narrow), 'normal');
  assert.equal(find('.kname', 'overflow', narrow), 'visible');
  assert.equal(find('.ktx>.ksm', 'width', narrow), '0');
  assert.equal(find('.ktx>.ksm', 'min-width', narrow), '100%');
  // A control wider than the card gives way instead of leaving it, and ten bands become two lines of five.
  for (const wide of ['.kdd', '.ksld', '.ksld input', '.kseg']) assert.equal(find(wide, 'flex-shrink', narrow), '1', wide);
  assert.equal(find('.igpreview', 'max-width', narrow), '100%');
  assert.equal(find('.keqb', 'flex-wrap', narrowest), 'wrap');
  assert.equal(find('.keqb .eqband', 'flex', narrowest), '0 0 20%');
});

test('selected nav icons are filled and the Library bookshelf animates only when leaving', () => {
  assert.match(css['sidebar.css'], /\.ic-lib \.bk\{transform-box:fill-box;transform-origin:50% 100%\}/);
  assert.equal(find('.ic-lib .bk', 'animation'), null);
  assert.match(find('.ic-lib.is-falling .bk', 'animation'), /^lib-drop 540ms cubic-bezier\(\.22,\.8,\.3,1\) both$/);
  assert.equal(find('.ic-lib.is-falling .bk1', 'animation-delay'), '45ms');
  assert.equal(find('.ic-lib.is-falling .bk2', 'animation-delay'), '90ms');
  assert.match(css['sidebar.css'], /@keyframes lib-drop\{/);
  assert.match(css['motion.css'], /\.reduce-motion \*,\.reduce-motion \*::before,\.reduce-motion \*::after\{animation:none!important;transition:none!important\}/);
  assert.match(css['motion.css'], /@media \(prefers-reduced-motion:reduce\)\{[^@]*\*,\*::before,\*::after\{animation:none!important;transition:none!important\}/);
  // The brand SVG is the supplied medium 7-bar cut, replacing the old two static marks.
  assert.doesNotMatch(readFileSync(join(ROOT, 'ui/index.html'), 'utf8'), /mark-yellow|mark-dark/);
});

test('no :has() rule restyles the whole page after a change', () => {
  // `~*` beside :has() restyled every element after any change: with a long list drawn, each tick of the play time took a second.
  for (const [file, src] of Object.entries(css)) assert.doesNotMatch(src, /:has\([^{}]*~\s*\*/, file);
  // Rules that look for one part of the page look only where it is, not through every row of a list.
  for (const file of ['artist.css', 'selection.css', 'search.css']) assert.doesNotMatch(css[file], /\.app:has\((?!>)(?!\.find\b)/, file);
});
