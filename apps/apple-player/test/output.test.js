'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const Kit = require('../web/output');

const out = (deviceId, label) => ({ kind: 'audiooutput', deviceId, label });
const DEVICES = [
  out('default', 'Default - Speakers'),
  out('communications', 'Communications - Speakers'),
  out('a', 'Speakers'),
  out('b', 'Monitor (0abc:12de)'),
  out('c', 'Monitor (0abc:12de)'),
  out('d', 'Monitor Pro'),
  { kind: 'audioinput', deviceId: 'mic', label: 'Speakers' },
];

function setup(devices = DEVICES) {
  const reports = [];
  let changed;
  const media = {
    list: devices,
    enumerateDevices: async () => media.list,
    addEventListener: (_name, fn) => { changed = fn; },
  };
  const output = Kit.createOutput(media, (r) => reports.push(r));
  return { output, reports, media, change: () => changed(), watches: () => changed !== undefined };
}
const element = (fail) => {
  const el = { sinks: [] };
  el.setSinkId = async (id) => {
    if (fail && id !== '') throw new Error('refused');
    el.sinks.push(id);
  };
  return el;
};

test('a device is found by its Windows name, with a USB suffix, and by its place among namesakes', () => {
  assert.equal(Kit.findDevice(DEVICES, { name: 'Speakers', nth: 0, of: 1 }), 'a');
  assert.equal(Kit.findDevice(DEVICES, { name: 'Monitor', nth: 1, of: 2 }), 'c');
  // A different number of namesakes than Windows has: which one is meant cannot be told.
  assert.equal(Kit.findDevice(DEVICES, { name: 'Monitor', nth: 0, of: 1 }), null);
  assert.equal(Kit.findDevice(DEVICES, { name: 'Headphones', nth: 0, of: 1 }), null);
});

test('on a Mac the name can have how the device is connected behind it, and Windows takes only its own two', () => {
  const mac = [out('a', 'MacBook Pro Speakers (Built-in)'), out('b', 'TV (HDMI)'), out('c', 'Desk (0abc:12de)'), out('d', 'Desk (Office)'), out('e', 'AirPods (Bluetooth)')];
  const found = (name, isMac) => Kit.findDevice(mac, { name, nth: 0, of: 1 }, isMac);
  assert.deepEqual(['MacBook Pro Speakers', 'TV', 'Desk', 'AirPods'].map((name) => found(name, true)), ['a', 'b', 'c', 'e']);
  assert.deepEqual(['MacBook Pro Speakers', 'TV', 'Desk', 'AirPods'].map((name) => found(name, false)), [null, null, 'c', 'e']);
});

test('the page says which system it is on', async () => {
  for (const [platform, sink] of [['MacIntel', 'a'], ['Win32', '']]) {
    const win = { navigator: { platform, mediaDevices: { enumerateDevices: async () => [out('a', 'Speakers (Built-in)')], addEventListener() {} } } };
    const output = Kit.install(win, () => {}), el = element();
    await output.attach(el);
    await output.set({ seq: 1, device: { name: 'Speakers', nth: 0, of: 1 } });
    assert.deepEqual(el.sinks, [sink], platform);
  }
});

test('nothing is touched until Banana names an output, then old and new players follow it', async () => {
  const { output, reports } = setup();
  const first = element();
  await output.attach(first);
  assert.deepEqual(first.sinks, []);
  await output.set({ seq: 1, device: { name: 'Speakers', nth: 0, of: 1 } });
  const later = element();
  await output.attach(later);
  assert.deepEqual(first.sinks.slice(0, 1), ['a']);
  assert.deepEqual(later.sinks, ['a']);
  await output.set({ seq: 2, device: null });
  assert.equal(later.sinks.at(-1), '');
  assert.deepEqual(reports, [{ seq: 1, ok: true }, { seq: 2, ok: true }]);
});

test('the devices are watched only once an output was chosen, not for the Windows default', async () => {
  const { output, change, watches } = setup();
  const el = element();
  await output.attach(el);
  await output.set({ seq: 1, device: null });
  assert.equal(watches(), false);
  await output.set({ seq: 2, device: { name: 'Speakers', nth: 0, of: 1 } });
  assert.equal(watches(), true);
  await change();
  assert.deepEqual(el.sinks, ['', 'a', 'a']);
});

test('a missing device or a refusal plays on the default and says so, and a device that returns is used again', async () => {
  const gone = setup([DEVICES[0]]);
  const el = element();
  await gone.output.attach(el);
  await gone.output.set({ seq: 4, device: { name: 'Speakers', nth: 0, of: 1 } });
  assert.deepEqual(el.sinks, ['']);
  assert.deepEqual(gone.reports, [{ seq: 4, ok: false }]);
  gone.media.list = DEVICES;
  await gone.change();
  await gone.output.attach(element());
  assert.equal(el.sinks.at(-1), 'a');
  assert.deepEqual(gone.reports.at(-1), { seq: 4, ok: true });

  const refusing = setup();
  await refusing.output.set({ seq: 1, device: { name: 'Speakers', nth: 0, of: 1 } });
  await refusing.output.attach(element(true));
  assert.deepEqual(refusing.reports.at(-1), { seq: 1, ok: false });
});

test('an element that feeds an audio context is left to the context', async () => {
  const { output, reports } = setup();
  const sourced = element(true);
  const context = element();
  output.source(sourced);
  await output.set({ seq: 1, device: { name: 'Speakers', nth: 0, of: 1 } });
  await output.attach(sourced);
  await output.attach(context);
  assert.deepEqual(context.sinks, ['a']);
  assert.deepEqual(reports, [{ seq: 1, ok: true }]);
});

test('the page hooks see elements that are never in the document and new audio contexts', async () => {
  const played = [];
  class Media {
    async setSinkId(id) { this.sink = id; }
    play() { played.push(this); }
  }
  class Context {
    async setSinkId(id) { this.sink = id; }
    createMediaElementSource() { return 'node'; }
  }
  const win = { navigator: { mediaDevices: { enumerateDevices: async () => DEVICES } }, HTMLMediaElement: Media, AudioContext: Context };
  const output = Kit.install(win, () => {});
  await output.set({ seq: 1, device: { name: 'Speakers', nth: 0, of: 1 } });
  const element = new Media();
  element.play();
  const context = new win.AudioContext();
  await output.attach({});
  await output.set({ seq: 2, device: { name: 'Speakers', nth: 0, of: 1 } });
  assert.equal(element.sink, 'a');
  assert.equal(context.sink, 'a');
  assert.ok(context instanceof Context);
  assert.equal(context.createMediaElementSource(element), 'node');
  assert.deepEqual(played, [element]);
});

test('a stopped element that left the page is let go, and comes back when it plays again', async () => {
  const { output } = setup();
  const old = Object.assign(element(), { paused: true, isConnected: false });
  await output.attach(old);
  await output.set({ seq: 1, device: null });
  await output.attach(element());
  const before = old.sinks.length;
  await output.set({ seq: 2, device: null });
  assert.equal(old.sinks.length, before);
  old.paused = false;
  await output.attach(old);
  assert.equal(old.sinks.length, before + 1);
});
