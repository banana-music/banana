import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { Script } from 'node:vm';

const html = readFileSync(new URL('../ui/banana.html', import.meta.url), 'utf8');
const [, script] = html.match(/<script>([\s\S]*?)<\/script>/);
new Script(script);

function extract(pattern) {
    const match = script.match(pattern);
    assert.ok(match, 'Expected page code matching ' + pattern);
    return match[0];
}

// Run the page's player actions, settings handler, and click/input listeners
// with the smallest DOM needed for the volume controls.
const volumeCode = [
    extract(/^const S = .*$/m),
    extract(/^const clamp = .*$/m),
    extract(/^const nat = .*$/m),
    extract(/^const A = \{[\s\S]*?^};/m),
    extract(/^function cleanSettings\([\s\S]*?^}/m),
    extract(/^function onSettings\([\s\S]*?^}/m),
    extract(/^function setOnce.*$/m),
    extract(/^function renderVolume\([\s\S]*?^}/m),
    extract(/^document\.addEventListener\('click', e => \{\r?\n const mi[\s\S]*?^}\);/m),
    extract(/^document\.addEventListener\('input', e => \{[\s\S]*?^}\);/m),
].join('\n');

function page() {
    const sent = [];
    const listeners = {};
    const slider = { id: 'vol', style: { setProperty() {} }, setAttribute() {} };
    const mute = { dataset: { act: 'mute' }, setAttribute() {} };
    const controls = { '#vol': slider, '#muteBtn': mute, '#menu': { hidden: true }, '#settings': { open: false } };
    const context = {
        performance, sent,
        live: true,
        document: { addEventListener(type, cb) { listeners[type] = cb; } },
        $: id => controls[id],
        H: { settings: null }, SET: { got: false }, LIB: { left: 0 }, LIMITS: { text: 120 },
        reaskLibrary() {},
        icon: name => name,
        barCache: {},
        send(op, { percent, muted }) { sent.push({ op, percent, muted }); },
    };
    new Script(volumeCode + '\nthis.onSettings = onSettings; renderVolume();').runInNewContext(context);
    return {
        slider, sent,
        settings(volume, muted = false, mode = 'demo') {
            context.onSettings({ mode, keepInTray: true, mediaKeys: true, volume, muted });
        },
        slide(value) {
            slider.value = value;
            listeners.input({ target: slider });
        },
        clickMute() {
            listeners.click({ target: { closest(selector) { return selector === '[data-act]' ? mute : null; } } });
        },
    };
}

test('stale settings and mode switches preserve the latest local volume and mute', () => {
    const app = page();
    assert.equal(app.slider.disabled, true);
    app.settings(65);
    assert.equal(app.slider.disabled, false);
    assert.equal(+app.slider.value, 65);
    app.slide(20);
    app.slide(80);
    app.settings(20);
    assert.equal(+app.slider.value, 80);
    app.clickMute();
    assert.deepEqual(app.sent.at(-1), { op: 'setVolume', percent: 80, muted: true });
    app.settings(80, false, 'local');
    assert.equal(+app.slider.value, 0);
    app.clickMute();
    assert.deepEqual(app.sent.at(-1), { op: 'setVolume', percent: 80, muted: false });
    assert.equal(app.sent.length, 4);

    const reopened = page();
    reopened.settings(80, true, 'local');
    assert.equal(+reopened.slider.value, 0);
    assert.deepEqual(reopened.sent, []);
    reopened.clickMute();
    assert.deepEqual(reopened.sent, [{ op: 'setVolume', percent: 80, muted: false }]);
});
