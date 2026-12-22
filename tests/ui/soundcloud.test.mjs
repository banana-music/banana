import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { runInNewContext } from "node:vm";

const adapter = readFileSync(new URL("../../crates/banana-desktop/assets/soundcloud/player.js", import.meta.url), "utf8");
const events = Object.fromEntries(
  ["READY", "PLAY", "PAUSE", "FINISH", "PLAY_PROGRESS", "SEEK", "ERROR"].map(name => [name, name]),
);
const permalink = "https://soundcloud.com/artist/sets/playlist";

function page({ widgetAvailable = true, location = "https://banana-soundcloud.localhost/" } = {}) {
  const messages = [];
  const widgets = [];
  const listeners = new Map();
  let now = 0;
  const timers = new Map();
  const window = {
    SC: widgetAvailable ? { Widget: Object.assign(createWidget, { Events: events }) } : undefined,
    ipc: { postMessage: message => messages.push(JSON.parse(message)) },
  };
  function createWidget(frame) {
    const handlers = new Map();
    const calls = [];
    const widget = {
      frame, handlers, calls,
      bind: (name, handler) => handlers.set(name, handler),
      unbind: name => handlers.delete(name),
      getDuration: callback => callback(207_561.4),
      getSounds: callback => callback([{}, {}]),
      getCurrentSoundIndex: callback => callback(widget.index ?? 0),
      getCurrentSound: callback => callback(widget.sound),
      play: () => calls.push(["play"]),
      pause: () => calls.push(["pause"]),
      seekTo: position => calls.push(["seek", position]),
      setVolume: percent => calls.push(["volume", percent]),
      isPaused: callback => { widget.answer = (paused = false) => callback(paused); },
      emit: (name, data) => handlers.get(name)?.(data),
    };
    widgets.push(widget);
    return widget;
  }
  runInNewContext(adapter, {
    window,
    location: { href: location },
    URL,
    URLSearchParams,
    performance: { now: () => now },
    setTimeout: (callback, delay) => {
      const id = Symbol();
      timers.set(id, { callback, deadline: now + delay });
      return id;
    },
    clearTimeout: id => timers.delete(id),
    document: {
      body: { append() {} },
      createElement: () => ({ remove() { this.removed = true; } }),
      addEventListener: (name, handler) => listeners.set(name, handler),
    },
  });
  return {
    send: window.__bananaSoundCloudCommand,
    widgets,
    messages,
    ready: () => listeners.get("DOMContentLoaded")?.(),
    advance: ms => {
      now += ms;
      for (const [id, { callback, deadline }] of timers) {
        if (deadline > now) continue;
        timers.delete(id);
        callback();
      }
    },
  };
}

test("SoundCloud load delegates only to the official widget with autoplay off", () => {
  const host = page();
  host.ready();
  host.send({ type: "load", loadId: 1, permalink, volume: 25 });
  assert.deepEqual(host.messages, [{ type: "bridgeReady" }]);
  const [widget] = host.widgets;
  const url = new URL(widget.frame.src);
  assert.equal(url.origin + url.pathname, "https://w.soundcloud.com/player/");
  assert.deepEqual(Object.fromEntries(url.searchParams), {
    url: permalink, auto_play: "false", show_artwork: "false",
    show_user: "false", single_active: "true",
  });
  assert.equal(widget.frame.allow, "autoplay; encrypted-media");
});

test("SoundCloud applies muted volume before queued seek and latest transport", () => {
  const host = page();
  host.ready();
  host.send({ type: "load", loadId: 1, permalink, volume: 80 });
  host.send({ type: "play" });
  host.send({ type: "seek", positionMs: 10 });
  host.send({ type: "seek", positionMs: 20 });
  host.send({ type: "pause" });
  host.send({ type: "volume", percent: 0 });
  const [widget] = host.widgets;
  assert.deepEqual(widget.calls, []);
  widget.emit("READY");
  widget.emit("READY");
  assert.deepEqual(widget.calls, [["volume", 0], ["seek", 20], ["pause"]]);
  host.send({ type: "play" });
  assert.deepEqual(widget.calls.at(-1), ["play"]);
  assert.deepEqual(host.messages.slice(1), [
    { type: "ready", loadId: 1 }, { type: "duration", loadId: 1, durationMs: 207561 },
  ]);
});

test("SoundCloud events carry load ID, validated times and no remote error text", () => {
  const host = page();
  host.ready();
  host.send({ type: "load", loadId: 8, permalink, volume: 0 });
  const [widget] = host.widgets;
  widget.emit("READY");
  widget.emit("PLAY");
  widget.emit("PLAY_PROGRESS", { currentPosition: NaN });
  widget.emit("PLAY_PROGRESS", { currentPosition: 10.2 });
  widget.emit("PLAY_PROGRESS", { currentPosition: 15.9 });
  host.advance(200);
  widget.emit("PLAY_PROGRESS", { currentPosition: 210.9 });
  widget.emit("PAUSE");
  widget.index = 1;
  widget.emit("PLAY");
  widget.emit("FINISH", { currentPosition: 207561 });
  widget.emit("ERROR", { message: "<img src='file:///private'>" });
  assert.deepEqual(host.messages.slice(3), [
    { type: "play", loadId: 8 },
    { type: "duration", loadId: 8, durationMs: 207561 },
    { type: "progress", loadId: 8, positionMs: 10 },
    { type: "progress", loadId: 8, positionMs: 211 },
    { type: "pause", loadId: 8 },
    { type: "play", loadId: 8 },
    { type: "duration", loadId: 8, durationMs: 207561 },
    { type: "finish", loadId: 8 },
    { type: "error", loadId: 8, reason: "widgetError" },
  ]);
});

test("SoundCloud says it is alive only when the loaded player itself answers", () => {
  const host = page();
  host.send({ type: "check" });
  host.send({ type: "load", loadId: 1, permalink, volume: 0 });
  host.send({ type: "play" });
  host.send({ type: "check" });
  const [widget] = host.widgets;
  assert.equal(widget.answer, undefined, "a player that still loads is not asked");
  widget.emit("READY");
  assert.deepEqual(widget.calls.at(-1), ["play"], "asking does not push out a waiting Play");
  host.messages.length = 0;
  host.send({ type: "check" });
  assert.deepEqual(host.messages, []);
  widget.answer();
  assert.deepEqual(host.messages, [{ type: "alive", loadId: 1 }]);
  host.send({ type: "check" });
  widget.answer(true);
  assert.equal(host.messages.length, 1, "a player that stopped by itself does not count as playing");
  host.send({ type: "check" });
  host.send({ type: "load", loadId: 2, permalink, volume: 0 });
  widget.answer();
  assert.equal(host.messages.length, 1, "a late answer from the song before says nothing");
});

test("SoundCloud removes old frames and suppresses stale callbacks", () => {
  const host = page();
  host.ready();
  host.send({ type: "load", loadId: 1, permalink, volume: 0 });
  const [old] = host.widgets;
  const stale = old.handlers.get("READY");
  host.send({ type: "load", loadId: 2, permalink, volume: 0 });
  stale();
  assert.equal(old.frame.removed, true);
  assert.equal(old.handlers.size, 0);
  assert.equal(host.messages.length, 1);
  host.send({ type: "clear" });
  assert.equal(host.widgets[1].frame.removed, true);
});

test("SoundCloud fails closed outside the local page or without the official script", () => {
  assert.equal(page({ location: "https://w.soundcloud.com/player/" }).send, undefined);
  const host = page({ widgetAvailable: false });
  host.ready();
  host.send({ type: "load", loadId: 1, permalink, volume: 0 });
  assert.deepEqual(host.messages.at(-1), { type: "error", loadId: 1, reason: "widgetUnavailable" });
});

test("SoundCloud removes a widget that never becomes ready", () => {
  const host = page();
  host.ready();
  host.send({ type: "load", loadId: 11, permalink, volume: 0 });
  host.advance(12_000);
  assert.deepEqual(host.messages.at(-1), { type: "error", loadId: 11, reason: "widgetTimeout" });
  assert.equal(host.widgets[0].frame.removed, true);
});

test("SoundCloud credits the playlist sound playing now with literal, bounded text", () => {
  const host = page();
  host.send({ type: "load", loadId: 4, permalink, volume: 0 });
  const [widget] = host.widgets;
  widget.emit("READY");
  widget.sound = { title: "  <b>First</b>  ", user: { username: "Guest" }, permalink_url: "https://soundcloud.com/guest/first", artwork_url: "https://evil.test/x" };
  widget.emit("PLAY");
  assert.deepEqual(host.messages.find(m => m.type === "sound"), { type: "sound", loadId: 4, title: "<b>First</b>", uploader: "Guest", permalink: "https://soundcloud.com/guest/first" });
  const long = "\u{1F3B5}".repeat(200);
  for (const [sound, link] of [
   [{ title: long, user: { username: "Guest" }, permalink_url: "https://soundcloud.com/guest/first?secret_token=s" }, null],
   [{ title: "Second", user: { username: "Other" }, permalink_url: "https://evil.test/a/b" }, null],
  ]) {
   host.messages.length = 0;
   widget.sound = sound;
   widget.emit("PLAY");
   const sent = host.messages.find(m => m.type === "sound");
   assert.equal(sent.permalink, link);
   assert.ok(Array.from(sent.title).length <= 120);
   assert.ok(new TextEncoder().encode(sent.title).length <= 512);
  }
  for (const sound of [undefined, { title: "No uploader" }, { title: " ", user: { username: "Guest" } }, { title: "T", user: { username: 7 } }]) {
   host.messages.length = 0;
   widget.sound = sound;
   widget.emit("PLAY");
   assert.equal(host.messages.some(m => m.type === "sound"), false);
  }
  const single = page();
  single.send({ type: "load", loadId: 5, permalink: "https://soundcloud.com/artist/track", volume: 0 });
  single.widgets[0].emit("READY");
  single.widgets[0].sound = { title: "T", user: { username: "U" } };
  single.widgets[0].emit("PLAY");
  assert.equal(single.messages.some(m => m.type === "sound"), false);
});

test("SoundCloud leaves intermediate playlist finishes to the widget", () => {
  const host = page();
  host.send({ type: "load", loadId: 1, permalink, volume: 0 });
  const [widget] = host.widgets;
  widget.emit("READY");
  widget.emit("PLAY");
  widget.emit("FINISH", { currentPosition: 207561 });
  assert.equal(host.messages.some(message => message.type === "finish"), false);
  widget.index = 1;
  widget.emit("PLAY");
  widget.emit("FINISH", { currentPosition: 207561 });
  assert.deepEqual(host.messages.at(-1), { type: "finish", loadId: 1 });
});

test("SoundCloud reports an early finish and a silent play failure as unavailable", () => {
  const host = page();
  host.send({ type: "load", loadId: 1, permalink, volume: 0 });
  const [first] = host.widgets;
  first.emit("READY");
  first.emit("PLAY");
  first.emit("FINISH", { currentPosition: 30000 });
  assert.deepEqual(host.messages.at(-1), { type: "error", loadId: 1, reason: "incompletePlayback" });
  host.send({ type: "load", loadId: 2, permalink, volume: 0 });
  host.widgets[1].emit("READY");
  host.send({ type: "play" });
  host.advance(12000);
  assert.deepEqual(host.messages.at(-1), { type: "error", loadId: 2, reason: "widgetTimeout" });
});
