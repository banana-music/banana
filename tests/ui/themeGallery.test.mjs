// The theme gallery under Appearance: nothing is asked for before it is opened, and an install or remove is asked once.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv } from './env.mjs';

const env = installEnv();
document.documentElement.style = { setProperty() {}, removeProperty() {} };
const { cleanGallery, galleryGroup, previewSvg } = await import('../../ui/js/logic/themeGallery.js');
const { galleryHtml, installTheme, onThemeGallery, openGallery, removeTheme } = await import('../../ui/js/themeGallery.js');
const { sectionHtml } = await import('../../ui/js/views/settings.js');
const { store } = await import('../../ui/js/state.js');

const preview = { bg: '#001020', side: '#001828', bar: '#001828', card: '#102030', text: '#f0f0f0', text2: '#a0a0a0', accent: '#5fd3c4' };
const sea = (state, extra = {}) => ({ id: 'sea', name: 'Sea', author: 'Someone', state, preview, ...extra });
const list = (themes, extra = {}) => ({ status: 'ready', themes, ...extra });
const asked = () => env.take().filter(([op]) => /Theme(Gallery)?$/.test(op));
const esc = s => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/"/g, '&quot;');
const html = (g, busy = null) => galleryGroup(cleanGallery(g), busy, esc);

test('a switched off gallery is not in Settings, and nothing is asked for by looking at Appearance', () => {
 env.take();
 assert.equal(galleryHtml(), '');
 assert.doesNotMatch(sectionHtml('appearance'), /Theme gallery/);
 assert.match(galleryHtml(true), /data-act="themeGallery"[^>]*>Browse</);
 assert.deepEqual(asked(), []);
});

test('each theme gets the buttons of its state', () => {
 const acts = state => [...html(list([sea(state)])).matchAll(/data-act="(\w+)"/g)].map(m => m[1]);
 assert.deepEqual(acts('available'), ['installTheme']);
 assert.deepEqual(acts('installed'), ['removeTheme']);
 assert.deepEqual(acts('update'), ['installTheme', 'removeTheme']);
 for (const state of ['own', 'broken', 'newer']) assert.deepEqual(acts(state), []);
 assert.match(html(list([sea('broken')])), /Can't be used/);
 assert.match(html(list([sea('own')])), /In your themes folder/);
 assert.match(html({ status: 'unreachable', themes: [sea('installed')] }), /Try again[\s\S]*Installed/);
 assert.match(html(list([])), /No themes yet/);
});

test('text from a theme stays text, and a picture takes only hex colors', () => {
 const out = html(list([sea('available', { name: '<img src=x>', author: '"><b>' })]));
 assert.doesNotMatch(out, /<img|<b>/);
 assert.equal(cleanGallery(list([sea('available', { preview: { ...preview, accent: 'url(x)' } })])).themes[0].preview, null);
 assert.match(previewSvg(null), /none/);
 assert.deepEqual(cleanGallery(list([sea('available', { id: '../up' }), sea('nonsense')])).themes, []);
 for (const bad of [null, 'x', {}, { status: 'odd', themes: [] }, { status: 'ready' }]) assert.equal(cleanGallery(bad), null);
});

test('one install or remove at a time, and removing the theme in use goes back to Banana', () => {
 openGallery();
 assert.deepEqual(asked().map(([op]) => op), ['requestThemeGallery']);
 onThemeGallery(list([sea('available')]));
 assert.equal(installTheme('sea'), true);
 assert.equal(installTheme('sea'), false);
 assert.equal(removeTheme('gone'), false);
 assert.deepEqual(asked(), [['installTheme', { id: 'sea' }]]);
 assert.match(galleryHtml(true), /Installing…/);
 // A list that is not the answer changes nothing about what is on its way.
 onThemeGallery(list([sea('available')]));
 assert.match(galleryHtml(true), /Installing…/);
 onThemeGallery(list([sea('installed')], { answered: { id: 'sea' } }));
 assert.match(galleryHtml(true), />Installed</);

 store.settings.themePack = 'sea';
 assert.equal(removeTheme('sea'), true);
 onThemeGallery(list([sea('installed')], { answered: { id: 'sea', problem: 'notWritten' } }));
 assert.equal(store.settings.themePack, 'sea');
 assert.match(galleryHtml(true), /Windows would not change the themes folder/);
 removeTheme('sea');
 onThemeGallery(list([sea('available')], { answered: { id: 'sea' } }));
 assert.equal(store.settings.themePack, '');
});
