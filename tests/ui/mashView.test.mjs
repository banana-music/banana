// The Mash in the interface: the host's queue in a guest's Up next, and the pop-up's own parts (Sync, the door, the host's
// controls, the split cover). All data here is made up; the pixels were looked at in a real browser.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv } from './env.mjs';

installEnv();
const mq = await import('../../ui/js/player/mashQueue.js');
const panel = readFileSync(new URL('../../crates/banana-desktop/assets/listen/panel.js', import.meta.url), 'utf8');
const people = [{ id: 'p0', name: 'Nate', handle: 'nate', host: true }, { id: 'p1', name: 'Ana <b>', handle: 'ana' }];

test('outside a Mash there is no host queue, so the own Up next shows', () => {
  mq.setMashQueue(null, people);
  assert.equal(mq.mashQueueHtml(), null);
  assert.equal(mq.mashQueueOn(), false);
  assert.equal(mq.mashQueueKey(), '');
});

test("a guest's Up next is the host's queue, with a small picture of the guest who added a song", () => {
  mq.setMashQueue([{ id: 'q1', title: 'Midnight City', artist: 'M83' }, { id: 'q2', title: 'Neon <i>', artist: 'Robin', by: 'p1' }], people);
  const html = mq.mashQueueHtml();
  assert.equal((html.match(/class="uprow mashrow"/g) || []).length, 2);
  assert.equal((html.match(/data-mash-person=/g) || []).length, 1, 'only the song a guest added has a picture');
  assert.match(html, /Added by Ana &lt;b&gt;/);
  assert.doesNotMatch(html, /<i>|<b>/, 'titles and names are escaped');
  assert.doesNotMatch(html, /data-act=/, 'the host plays these songs; the rows have no buttons of their own');
  assert.notEqual(mq.mashQueueKey(), '');
});

test('an empty host queue reads as empty, and at most 50 songs come in', () => {
  mq.setMashQueue([], people);
  assert.match(mq.mashQueueHtml(), /Nothing queued\./);
  mq.setMashQueue(Array.from({ length: 80 }, (_, i) => ({ id: 'q' + i, title: 'T' + i, artist: 'A' })), people);
  assert.equal((mq.mashQueueHtml().match(/mashrow/g) || []).length, 50);
  mq.setMashQueue(null, []);
});

test('Sync shows only while the guest plays a song of their own, and sends sync', () => {
  const together = panel.slice(panel.indexOf('case "together"'), panel.indexOf('default: {'));
  assert.match(together, /const own = !host && status\.own === true/);
  assert.match(together, /if \(own\) parts\.push\(btn\("Sync", "[^"]*", \(\) => send\(\{ do: "sync" \}\)\)\)/);
});

test('Leave is the door icon, named Leave for a guest and End for the host', () => {
  assert.match(panel, /iconBtn\(DOOR, host \? "End" : "Leave", \(\) => send\(\{ do: "leave" \}\)\)/);
  assert.doesNotMatch(panel, /btn\(host \? "End" : "Leave"/);
});

test("the host's controls and Add people show only to whom they belong", () => {
  const together = panel.slice(panel.indexOf('case "together"'), panel.indexOf('default: {'));
  assert.match(together, /if \(can\.invite\) buttons\.push\(iconBtn\(INVITE, "Add people"/);
  assert.match(together, /if \(host && \["add", "invite"\]\.some\(.*\)\) buttons\.push\(iconBtn\(SLIDERS, "Host controls"/, 'no host controls without a rule the core sends');
  assert.match(together, /if \(host && rulesOpen\) parts\.push\(rulesMenu\(\)\)/);
  const menu = panel.slice(panel.indexOf('function rulesMenu'), panel.indexOf('function morePart'));
  assert.match(menu, /"Who can add songs"/);
  assert.match(menu, /"Who can invite"/);
  assert.match(menu, /filter\(\(\[key\]\) => now\[key\] === "host" \|\| now\[key\] === "all"\)/, 'a rule the core does not send is not offered');
  assert.match(menu, /const next = \{ do: "rules" \}/);
});

test('the split cover is only for a guest with a song of their own, and only on the big covers', () => {
  const split = panel.slice(panel.indexOf('function syncSplit'), panel.indexOf('function queueSplit'));
  assert.match(split, /status\.role !== "host" && status\.own === true && status\.hostSong/);
  assert.match(split, /#np \.bigart/);
  assert.doesNotMatch(split, /barcover|\.mini /, 'the bar and mini player keep the own cover');
  assert.match(split, /filter\(\(t\) => !t\.closest\("\.lt-split"\)\)/, 'a half is never split again');
});

test("full screen's Up next is the host's queue in a Mash too, without Clear, and the own queue after", async () => {
  const fs = await import('../../ui/js/player/fullscreen.js');
  mq.setMashQueue([{ id: 'q1', title: 'Host Song', artist: 'Nate' }, { id: 'q2', title: 'Guest Pick', artist: 'Ana', by: 'p1' }], people);
  const html = fs.queueHtml();
  assert.equal((html.match(/class="uprow mashrow"/g) || []).length, 2);
  assert.equal((html.match(/data-mash-person=/g) || []).length, 1);
  assert.doesNotMatch(html, /data-act="clearQ"/);
  mq.setMashQueue(null, []);
  assert.doesNotMatch(fs.queueHtml(), /mashrow/);
  const src = readFileSync(new URL('../../ui/js/player/fullscreen.js', import.meta.url), 'utf8');
  assert.match(src, /mashQueueKey\(\)\]\);/, 'a change of the host queue draws full screen again');
  assert.match(src, /q\.innerHTML = queueHtml\(\); fillMashPics\(q\);/);
});

test('each Copy copies the code beside it', () => {
  assert.match(panel, /function copyBtn\(code\)[\s\S]*?writeText\(code \|\| ""\)/);
  const more = panel.slice(panel.indexOf('function morePart'), panel.indexOf("// Banana's own modules"));
  assert.match(more, /copyBtn\(status\.more\)/);
  assert.match(panel, /foot\(\[copyBtn\(status\.code\), iconBtn\(DOOR, "End"/);
  assert.doesNotMatch(panel, /copyBtn\(\)/);
});
