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
    addEventListener: (name, handler) => listeners.set(name, handler),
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
      createElement: () => {
        const posted = [];
        return { posted, contentWindow: { postMessage: (data, origin) => posted.push([data, origin]) }, remove() { this.removed = true; } };
      },
      addEventListener: (name, handler) => listeners.set(name, handler),
    },
  });
  return {
    send: window.__bananaSoundCloudCommand,
    widgets,
    messages,
    fromFrame: (frame, data, origin = "https://w.soundcloud.com") => listeners.get("message")?.({ origin, source: frame.contentWindow, data }),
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
    show_user: "false", single_active: "false",
  });
  assert.equal(widget.frame.allow, "autoplay; encrypted-media; speaker-selection");
});

test("SoundCloud gets a fade in steps finer than one percent", () => {
  const host = page();
  host.send({ type: "load", loadId: 1, permalink, volume: 5 });
  const [widget] = host.widgets;
  widget.emit("READY");
  host.send({ type: "volume", permille: 123 });
  host.send({ type: "volume", permille: 350 });
  assert.deepEqual(widget.calls, [["volume", 0.5], ["volume", 12.3], ["volume", 35]]);
});

test("SoundCloud applies muted volume before queued seek and latest transport", () => {
  const host = page();
  host.ready();
  host.send({ type: "load", loadId: 1, permalink, volume: 80 });
  host.send({ type: "play" });
  host.send({ type: "seek", positionMs: 10 });
  host.send({ type: "seek", positionMs: 20 });
  host.send({ type: "pause" });
  host.send({ type: "volume", permille: 0 });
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
  widget.emit("SEEK", { currentPosition: 3141.6 });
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
    { type: "seeked", loadId: 8, positionMs: 3142 },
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

test("SoundCloud stays paused when the pause came before the sound had started", () => {
  const host = page();
  host.ready();
  host.send({ type: "load", loadId: 1, permalink, volume: 30 });
  const [widget] = host.widgets;
  widget.emit("READY");
  host.send({ type: "play" });
  host.send({ type: "pause" });
  const said = host.messages.length;
  // The widget lost that pause and starts anyway.
  widget.emit("PLAY");
  assert.deepEqual(widget.calls.slice(1), [["play"], ["pause"], ["pause"]]);
  assert.equal(host.messages.length, said, "the app is not told that it plays");
  host.send({ type: "play" });
  widget.emit("PLAY");
  assert.deepEqual(widget.calls.slice(-1), [["play"]]);
  assert.equal(host.messages[said].type, "play");
});

test("SoundCloud loads the next song's player ahead in silence and plays that song in it", () => {
  const host = page();
  host.ready();
  const next = "https://soundcloud.com/artist/next";
  const load = (loadId, permalink) => host.send({ type: "load", loadId, permalink, volume: 300 });
  load(1, "https://soundcloud.com/artist/first");
  host.widgets[0].emit("READY");
  host.send({ type: "prepare", permalink: next });
  host.send({ type: "prepare", permalink: next });
  assert.equal(host.widgets.length, 2, "asked twice, loaded once");
  const said = host.messages.length;
  const [first, ahead] = host.widgets;
  ahead.emit("READY");
  assert.deepEqual(ahead.calls, []);
  assert.equal(host.messages.length, said, "it says nothing before its song is loaded");
  assert.ok(!first.frame.removed, "the song that plays is not disturbed");
  load(2, next);
  host.send({ type: "play" });
  assert.equal(host.widgets.length, 2, "no third widget");
  assert.ok(first.frame.removed && !ahead.frame.removed);
  assert.deepEqual(ahead.calls, [["volume", 30], ["play"]]);
  assert.deepEqual(host.messages.slice(said), [
    { type: "ready", loadId: 2 }, { type: "duration", loadId: 2, durationMs: 207561 },
  ]);

  // Still loading when its song starts: it goes on, with the usual time limit from there.
  host.send({ type: "prepare", permalink });
  host.advance(11000);
  load(3, permalink);
  host.send({ type: "play" });
  host.advance(11000);
  assert.deepEqual(host.widgets[2].calls, []);
  host.widgets[2].emit("READY");
  assert.deepEqual(host.widgets[2].calls, [["volume", 30], ["play"]]);
});

test("SoundCloud drops a player loaded ahead when it fails, is not next any more or another song plays", () => {
  const host = page();
  host.ready();
  const next = "https://soundcloud.com/artist/next";
  const prepare = () => { host.send({ type: "prepare", permalink: next }); return host.widgets.at(-1); };
  host.send({ type: "load", loadId: 1, permalink, volume: 30 });
  host.widgets[0].emit("READY");
  const said = host.messages.length;
  const failed = prepare();
  failed.emit("ERROR");
  const late = prepare();
  host.advance(12000);
  assert.ok(failed.frame.removed && late.frame.removed);
  assert.equal(host.messages.length, said, "the song that plays hears nothing of it");
  const other = prepare();
  host.send({ type: "load", loadId: 2, permalink: "https://soundcloud.com/artist/other", volume: 30 });
  assert.ok(other.frame.removed);
  assert.equal(host.widgets.length, 5);
  const unwanted = prepare();
  host.send({ type: "prepare", permalink: null });
  host.send({ type: "prepare", permalink: null });
  assert.ok(unwanted.frame.removed && !host.widgets[4].frame.removed, "the song that plays stays");
  const last = prepare();
  host.send({ type: "clear" });
  assert.ok(last.frame.removed && host.widgets[4].frame.removed);
});

test("SoundCloud's page works at the address it has on Windows and at the one on a Mac", () => {
  for (const location of ["https://banana-soundcloud.localhost/", "banana-soundcloud://localhost/"]) {
    const host = page({ location });
    host.ready();
    host.send({ type: "load", loadId: 1, permalink, volume: 0 });
    assert.deepEqual(host.messages, [{ type: "bridgeReady" }], location);
    assert.equal(host.widgets.length, 1, location);
  }
});

test("SoundCloud fails closed outside the local page or without the official script", () => {
  for (const location of ["https://w.soundcloud.com/player/", "banana://localhost/", "banana-soundcloud://localhost/?a", "banana-soundcloud://localhost/player.css"]) {
    assert.equal(page({ location }).send, undefined, location);
  }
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

test("SoundCloud refuses a song it only previews before the song is heard", () => {
  const link = "https://soundcloud.com/artist/preview";
  const refused = loadId => ({ type: "error", loadId, reason: "preview" });
  const host = page();
  host.send({ type: "load", loadId: 1, permalink: link, volume: 300 });
  host.send({ type: "play" });
  host.widgets[0].sound = { policy: "SNIP", duration: 30000 };
  host.widgets[0].emit("READY");
  assert.deepEqual(host.widgets[0].calls, []);
  assert.ok(host.widgets[0].frame.removed);
  assert.deepEqual(host.messages, [refused(1)]);

  // The answer comes after the start: the player goes away again.
  host.send({ type: "load", loadId: 2, permalink: link, volume: 300 });
  let answer;
  host.widgets[1].getCurrentSound = callback => { answer = callback; };
  host.widgets[1].emit("READY");
  assert.ok(!host.widgets[1].frame.removed, "the start does not wait");
  answer({ policy: "SNIP" });
  assert.ok(host.widgets[1].frame.removed);
  assert.deepEqual(host.messages.at(-1), refused(2));

  // Loaded ahead, it says nothing until its turn.
  host.send({ type: "prepare", permalink: link });
  host.widgets[2].sound = { policy: "SNIP" };
  const said = host.messages.length;
  host.widgets[2].emit("READY");
  assert.equal(host.messages.length, said);
  host.send({ type: "load", loadId: 3, permalink: link, volume: 300 });
  assert.deepEqual(host.messages.slice(said), [refused(3)]);
  assert.deepEqual(host.widgets[2].calls, []);
});

const track = "https://soundcloud.com/artist/track";
const sound = (link, title, user, extra = {}) => ({ permalink_url: link, title, user: { username: user }, ...extra });
// Time passes in small steps, as the page's own timers run.
const settle = host => { for (let i = 0; i < 40; i++) host.advance(400); };

test("SoundCloud reads a playlist's songs in a hidden widget of its own as bounded literal data", () => {
  const host = page();
  host.ready();
  host.send({ type: "load", loadId: 1, permalink: track, volume: 10 });
  const [playing] = host.widgets;
  playing.emit("READY");
  const before = host.messages.length;
  host.send({ type: "list", listId: 3, permalink });
  const reader = host.widgets[1];
  const url = new URL(reader.frame.src);
  assert.equal(url.origin + url.pathname, "https://w.soundcloud.com/player/");
  assert.deepEqual(Object.fromEntries(url.searchParams), { url: permalink, auto_play: "false", show_artwork: "false", show_user: "false" });
  reader.getSounds = callback => callback([
    sound("http://soundcloud.com/a/one", " <b>One</b> ", "Ann", { artwork_url: "https://i1.sndcdn.com/x-large.jpg", access: "playable" }),
    // A lone surrogate would make the host refuse the whole listing, so it becomes U+FFFD.
    sound("https://soundcloud.com/a/two?secret_token=s", "Two", "Bo\uD800", { policy: "SNIP" }),
    { id: 5 },
    // 322 characters but 622 bytes: over the host's 512-byte limit, so dropped rather than costing the whole listing.
    sound("https://soundcloud.com/c/gone", "Gone", "Cy", { access: "blocked", artwork_url: "https://i1.sndcdn.com/" + "é".repeat(300) }),
    sound("https://soundcloud.com/d/long", "t".repeat(300), "u".repeat(300), { artwork_url: "https://i1.sndcdn.com/" + "x".repeat(600) }),
    null,
  ]);
  reader.emit("READY");
  // Some of these songs have no details (the widget fills them in a little later), so it waits for them to the limit.
  assert.equal(host.messages.length, before, "not yet");
  settle(host);
  const [answer] = host.messages.slice(before);
  assert.equal(host.messages.length, before + 1);
  assert.deepEqual(answer.members.slice(0, 4), [
    { permalink: "https://soundcloud.com/a/one", title: "<b>One</b>", uploader: "Ann", artwork: "https://i1.sndcdn.com/x-large.jpg", access: "playable" },
    { permalink: null, title: "Two", uploader: "Bo\uFFFD", artwork: null, access: "preview" },
    { permalink: null, title: "", uploader: "", artwork: null, access: "playable" },
    { permalink: "https://soundcloud.com/c/gone", title: "Gone", uploader: "Cy", artwork: null, access: "blocked" },
  ]);
  assert.deepEqual([answer.type, answer.listId, answer.total, answer.members.length], ["members", 3, 6, 6]);
  assert.equal(answer.members[4].title.length, 120, "text is cut to 120 characters");
  assert.equal(answer.members[4].artwork, null, "a long address is dropped");
  assert.deepEqual(answer.members[5], { permalink: null, title: "", uploader: "", artwork: null, access: "playable" });
  // The song that was loaded is untouched: its widget stays, and the reader goes.
  assert.equal(playing.frame.removed, undefined);
  assert.equal(reader.frame.removed, true);
  reader.emit("READY");
  assert.equal(host.messages.length, before + 1, "one answer for each reading");
});

test("SoundCloud gives at most 200 songs of a playlist, and says how many it has", () => {
  const host = page();
  host.ready();
  host.send({ type: "list", listId: 1, permalink });
  const [reader] = host.widgets;
  reader.getSounds = callback => callback(Array.from({ length: 250 }, (_, n) => sound(`https://soundcloud.com/a/s${n}`, `S${n}`, "Ann")));
  reader.emit("READY");
  const answer = host.messages.at(-1);
  assert.deepEqual([answer.total, answer.members.length, answer.members[199].title], [250, 200, "S199"]);
});

test("SoundCloud ends a playlist reading as failed when it cannot be read, once", () => {
  const unreadable = [
    ["an empty answer", reader => { reader.getSounds = callback => callback([]); reader.emit("READY"); }],
    ["no answer list", reader => { reader.getSounds = callback => callback(undefined); reader.emit("READY"); }],
    ["a widget error", reader => reader.emit("ERROR")],
  ];
  for (const [name, act] of unreadable) {
    const host = page();
    host.ready();
    host.send({ type: "list", listId: 7, permalink });
    const before = host.messages.length;
    act(host.widgets[0]);
    settle(host);
    assert.deepEqual(host.messages.slice(before), [{ type: "listFailed", listId: 7 }], name);
    assert.equal(host.widgets[0].frame.removed, true, name);
    host.advance(60_000);
    assert.equal(host.messages.length, before + 1, name + ": nothing more after it");
  }
  const silent = page();
  silent.ready();
  silent.send({ type: "list", listId: 8, permalink });
  silent.advance(14_999);
  assert.equal(silent.messages.some(m => m.type === "listFailed"), false);
  silent.advance(2);
  assert.deepEqual(silent.messages.at(-1), { type: "listFailed", listId: 8 });
  const noWidget = page({ widgetAvailable: false });
  noWidget.ready();
  noWidget.send({ type: "list", listId: 9, permalink });
  assert.deepEqual(noWidget.messages.at(-1), { type: "listFailed", listId: 9 });
});

test("SoundCloud waits for the widget to fill in a playlist's songs before it reports them, and reports what is left at the limit", () => {
  const stub = (id, extra = {}) => ({ id, kind: "track", policy: "ALLOW", playable: true, ...extra });
  const host = page();
  host.ready();
  host.send({ type: "list", listId: 1, permalink });
  const [reader] = host.widgets;
  let reads = 0;
  reader.getSounds = callback => {
    reads++;
    callback(reads < 4
      ? [sound("https://soundcloud.com/a/one", "One", "Ann"), stub(2), stub(3)]
      : [sound("https://soundcloud.com/a/one", "One", "Ann"), sound("https://soundcloud.com/a/two", "Two", "Bo"), sound("https://soundcloud.com/a/three", "Three", "Cy")]);
  };
  reader.emit("READY");
  host.advance(400);
  host.advance(400);
  assert.equal(host.messages.some(m => m.type === "members"), false, "not while songs lack details");
  host.advance(400);
  const answer = host.messages.at(-1);
  assert.equal(reads, 4);
  assert.deepEqual(answer.members.map(m => m.title), ["One", "Two", "Three"]);
  assert.equal(reader.frame.removed, true);
  // Songs that never fill in go as they are after the limit, with what the widget said about them.
  const stuck = page();
  stuck.ready();
  stuck.send({ type: "list", listId: 2, permalink });
  const [slow] = stuck.widgets;
  slow.getSounds = callback => callback([stub(1, { policy: "SNIP" }), stub(2, { playable: false }), stub(3, { policy: "BLOCK" }), stub(4)]);
  slow.emit("READY");
  stuck.advance(9_999);
  assert.equal(stuck.messages.some(m => m.type === "members"), false);
  settle(stuck);
  const done = stuck.messages.at(-1);
  assert.deepEqual(done.members.map(m => [m.title, m.permalink, m.access]), [["", null, "preview"], ["", null, "blocked"], ["", null, "blocked"], ["", null, "playable"]]);
  assert.equal(done.total, 4);
  // Nothing in a reading plays or skips: only getSounds is ever called on the reader.
  assert.deepEqual(slow.calls, []);
});

test("SoundCloud drops an unfinished playlist reading when another starts, without a report for it", () => {
  const host = page();
  host.ready();
  host.send({ type: "list", listId: 1, permalink });
  host.send({ type: "list", listId: 2, permalink });
  const [first, second] = host.widgets;
  assert.equal(first.frame.removed, true);
  first.emit("READY");
  second.getSounds = callback => callback([sound("https://soundcloud.com/a/one", "One", "Ann")]);
  second.emit("READY");
  assert.deepEqual(host.messages.slice(1).map(m => [m.type, m.listId]), [["members", 2]]);
  host.advance(60_000);
  assert.equal(host.messages.length, 2);
});

test("SoundCloud sends even the widest allowed playlist listing whole, under the limit the host accepts", () => {
  const host = page();
  host.ready();
  host.send({ type: "list", listId: 1, permalink });
  const [reader] = host.widgets;
  const wide = "\u{1F3B5}".repeat(120);
  const link = n => `https://soundcloud.com/a/s${n}`;
  reader.getSounds = callback => callback(Array.from({ length: 200 }, (_, n) => sound(link(n), wide, wide, { artwork_url: "https://i1.sndcdn.com/" + "x".repeat(480) + ".jpg" })));
  reader.emit("READY");
  const answer = host.messages.at(-1);
  const bytes = Buffer.byteLength(JSON.stringify(answer));
  // The old limit was 192 KiB, which this listing is over; the host now accepts up to 512 KiB, and the page keeps under 500,000.
  assert.ok(bytes > 192 * 1024 && bytes <= 500_000, `over the old limit, under the new: ${bytes}`);
  assert.equal(answer.total, 200);
  assert.equal(answer.members.length, 200, "a listing that fits is sent whole");
  assert.deepEqual(answer.members.map(m => m.permalink), Array.from({ length: 200 }, (_, n) => link(n)), "in order");
  // A link too long to be a SoundCloud page is dropped, so one song cannot make the listing large.
  const long = page();
  long.ready();
  long.send({ type: "list", listId: 3, permalink });
  long.widgets[0].getSounds = callback => callback([sound("https://soundcloud.com/a/" + "b".repeat(100_000), "One", "Ann")]);
  long.widgets[0].emit("READY");
  assert.equal(long.messages.at(-1).members[0].permalink, null);
  assert.ok(Buffer.byteLength(JSON.stringify(long.messages.at(-1))) < 1000);
  // A short playlist is sent whole.
  const small = page();
  small.ready();
  small.send({ type: "list", listId: 2, permalink });
  small.widgets[0].getSounds = callback => callback([sound(link(1), "One", "Ann"), sound(link(2), "Two", "Bo")]);
  small.widgets[0].emit("READY");
  assert.equal(small.messages.at(-1).members.length, 2);
});
test("SoundCloud plays the end of a song on behind the next one, in silence for the app, until it is ended", () => {
  const host = page();
  const next = "https://soundcloud.com/artist/next";
  host.send({ type: "load", loadId: 1, permalink: "https://soundcloud.com/artist/one", volume: 800 });
  const [first] = host.widgets;
  first.emit("READY");
  host.send({ type: "play" });
  first.emit("PLAY");
  host.send({ type: "prepare", permalink: next });
  const second = host.widgets[1];
  second.emit("READY");
  host.send({ type: "tail" });
  host.send({ type: "load", loadId: 2, permalink: next, volume: 0 });
  host.send({ type: "play" });
  assert.equal(first.frame.removed, undefined);
  assert.ok(!first.calls.some(([name]) => name === "pause"));
  assert.equal(new URL(first.frame.src).searchParams.get("single_active"), "false");
  assert.deepEqual(second.calls, [["volume", 0], ["play"]]);
  const before = host.messages.length;
  first.emit("PLAY_PROGRESS", { currentPosition: 190_000 });
  first.emit("PAUSE");
  assert.equal(host.messages.length, before);
  // Each player has its own level.
  host.send({ type: "tailVolume", permille: 400 });
  host.send({ type: "volume", permille: 300 });
  assert.deepEqual(first.calls.at(-1), ["volume", 40]);
  assert.deepEqual(second.calls.at(-1), ["volume", 30]);
  host.send({ type: "tailEnd" });
  assert.equal(first.frame.removed, true);
  assert.equal(second.frame.removed, undefined);
  host.send({ type: "tailVolume", permille: 400 });
  host.send({ type: "tailEnd" });
});

test("SoundCloud never leaves the song before playing: its end, an error, another tail or a time limit removes it", () => {
  const start = () => {
    const host = page();
    host.send({ type: "load", loadId: 1, permalink: "https://soundcloud.com/artist/one", volume: 800 });
    host.widgets[0].emit("READY");
    host.send({ type: "tail" });
    host.send({ type: "load", loadId: 2, permalink: "https://soundcloud.com/artist/two", volume: 0 });
    host.widgets[1].emit("READY");
    return host;
  };
  const ends = [
    host => host.widgets[0].emit("FINISH", { currentPosition: 207_561 }),
    host => host.widgets[0].emit("ERROR"),
    host => host.send({ type: "tail" }),
    host => host.advance(20_000),
  ];
  for (const end of ends) {
    const host = start();
    const before = host.messages.length;
    assert.equal(host.widgets[0].frame.removed, undefined);
    end(host);
    assert.equal(host.widgets[0].frame.removed, true);
    assert.equal(host.widgets[1].frame.removed, undefined);
    assert.equal(host.messages.length, before, "the app is told nothing");
  }
  // A song on this PC comes next: the player is emptied, and the tail still plays out.
  const host = page();
  host.send({ type: "load", loadId: 1, permalink, volume: 800 });
  host.widgets[0].emit("READY");
  host.send({ type: "tail" });
  host.send({ type: "clear" });
  assert.equal(host.widgets[0].frame.removed, undefined);
  host.send({ type: "tailEnd" });
  assert.equal(host.widgets[0].frame.removed, true);
});

test("SoundCloud hands the chosen output to the song frame only, and passes its answer on", () => {
  const host = page();
  host.ready();
  const device = { name: "Speakers", nth: 0, of: 1 };
  host.send({ type: "load", loadId: 1, permalink, volume: 25 });
  const [widget] = host.widgets;
  // Nothing was chosen: the frame's hello is left unanswered.
  host.fromFrame(widget.frame, { banana: "outputHello" });
  assert.deepEqual(widget.frame.posted, []);
  host.send({ type: "output", seq: 3, device });
  host.fromFrame(widget.frame, { banana: "outputHello" });
  const sent = [{ banana: "output", target: { seq: 3, device } }, "https://w.soundcloud.com"];
  assert.deepEqual(JSON.parse(JSON.stringify(widget.frame.posted)), [sent, sent]);
  host.fromFrame(widget.frame, { banana: "outputStatus", seq: 3, ok: false }, "https://example.test");
  host.fromFrame(widget.frame, { banana: "outputStatus", seq: 2, ok: false });
  host.fromFrame(widget.frame, { banana: "outputStatus", seq: 3, ok: false });
  assert.deepEqual(host.messages.filter(m => m.type === "output"), [{ type: "output", seq: 3, ok: false }]);
});

test("SoundCloud moves both songs of a blend to a newly chosen output, and the current one answers for it", () => {
  const host = page();
  host.ready();
  host.send({ type: "load", loadId: 1, permalink: "https://soundcloud.com/artist/one", volume: 800 });
  const [first] = host.widgets;
  first.emit("READY");
  host.send({ type: "prepare", permalink: "https://soundcloud.com/artist/two" });
  const second = host.widgets[1];
  host.send({ type: "output", seq: 4, device: { name: "Speakers", nth: 0, of: 1 } });
  assert.equal(first.frame.posted.length, 1);
  assert.equal(second.frame.posted.length, 0, "the one that waits is told when its song comes");
  host.send({ type: "tail" });
  host.send({ type: "load", loadId: 2, permalink: "https://soundcloud.com/artist/two", volume: 0 });
  assert.equal(second.frame.posted.length, 1);
  host.send({ type: "output", seq: 5, device: { name: "Headphones", nth: 0, of: 1 } });
  for (const widget of [first, second]) assert.equal(widget.frame.posted.at(-1)[0].target.seq, 5);
  host.fromFrame(first.frame, { banana: "outputStatus", seq: 5, ok: false });
  assert.equal(host.messages.filter(m => m.type === "output").length, 0);
  host.fromFrame(second.frame, { banana: "outputStatus", seq: 5, ok: true });
  assert.deepEqual(host.messages.filter(m => m.type === "output"), [{ type: "output", seq: 5, ok: true }]);
});

const seekFix = readFileSync(new URL("../../crates/banana-desktop/assets/soundcloud/seek.js", import.meta.url), "utf8");

/** A page that gets the script for jumps, with WebKit's media element as far as the script needs it. */
function songPage({ origin = "https://w.soundcloud.com", framed = true } = {}) {
  let now = 0;
  class HTMLMediaElement {
    seeking = false;
    jumps = [];
    get currentTime() { return this.jumps.at(-1) ?? 0; }
    set currentTime(seconds) { this.jumps.push(seconds); this.seeking = true; }
  }
  const window = {};
  window.parent = framed ? {} : window;
  runInNewContext(seekFix, { window, location: { origin }, HTMLMediaElement, performance: { now: () => now } });
  return { Song: HTMLMediaElement, wait: ms => { now += ms; } };
}

test("SoundCloud's player on a Mac jumps once when it asks for the same jump again and again", () => {
  const { Song, wait } = songPage();
  const [song, next] = [new Song(), new Song()];
  const ask = (media, seconds) => { for (let n = 0; n < 5; n++) { wait(100); media.currentTime = seconds + n / 1e6; } };
  ask(song, 90);
  assert.deepEqual(song.jumps, [90]);
  assert.equal(song.currentTime, 90, "the player still reads where the song is");
  // The listener does not wait for the first jump, goes on, and comes back.
  ask(song, 91);
  ask(song, 90);
  assert.deepEqual(song.jumps, [90, 91, 90]);
  // The song that comes next jumps too, and neither one's repeats count for the other.
  ask(next, 30);
  ask(song, 90.00001);
  assert.deepEqual([song.jumps.length, next.jumps], [3, [30]]);
  // The song is there. The same jump once more is a new one.
  song.seeking = false;
  ask(song, 90);
  assert.deepEqual(song.jumps, [90, 91, 90, 90]);
});

test("SoundCloud's player on a Mac may ask again for a jump that takes too long", () => {
  const { Song, wait } = songPage();
  const song = new Song();
  song.currentTime = 90;
  wait(2_999);
  song.currentTime = 90.000001;
  assert.deepEqual(song.jumps, [90]);
  wait(1);
  song.currentTime = 90.000002;
  assert.deepEqual(song.jumps, [90, 90.000002]);
  wait(2_999);
  song.currentTime = 90.000003;
  assert.equal(song.jumps.length, 2, "the wait starts over");
});

test("the script for SoundCloud's jumps leaves every page but the player's own frame alone", () => {
  for (const place of [{ origin: "banana-soundcloud://localhost" }, { origin: "null" }, { origin: "https://w.soundcloud.com.example.com" }, { framed: false }]) {
    const song = new (songPage(place).Song)();
    song.currentTime = 90;
    song.currentTime = 90;
    assert.deepEqual(song.jumps, [90, 90], JSON.stringify(place));
  }
});

const keys = readFileSync(new URL("../../crates/banana-desktop/assets/soundcloud/keys.js", import.meta.url), "utf8");

/** A page that gets the script for the media keys. `press` does what WebKit does with a key that macOS gives to the page. */
function keyPage({ origin = "https://w.soundcloud.com", framed = true } = {}) {
  const taken = new Map();
  const posted = [];
  class MediaSession {
    setActionHandler(action, handler) { taken.set(action, handler); }
  }
  const window = {};
  window.parent = framed ? { postMessage: (data, to) => posted.push([data, to]) } : window;
  const navigator = { mediaSession: new MediaSession() };
  runInNewContext(keys, { window, location: { origin }, navigator, MediaSession });
  return { taken, posted, session: navigator.mediaSession, press: (action, details) => taken.get(action)({ action, ...details }) };
}

test("the media keys that SoundCloud's player on a Mac gets go to Banana, whatever the player asks for later", () => {
  const { taken, posted, session, press } = keyPage();
  assert.deepEqual([...taken.keys()], ["play", "pause", "nexttrack", "previoustrack", "seekto"]);
  let player = 0;
  for (const action of ["play", "pause", "seekforward", "seekbackward"]) session.setActionHandler(action, () => { player++; });
  session.setActionHandler("pause", null);
  assert.equal(taken.size, 5, "the player gets no key of its own");
  for (const action of ["play", "pause", "nexttrack", "previoustrack"]) press(action);
  press("seekto", { seekTime: 90.5 });
  assert.equal(player, 0);
  assert.deepEqual(posted.map(([data]) => [data.banana, data.key]), [...taken.keys()].map(key => ["mediaKey", key]));
  assert.ok(posted.every(([, to]) => to === "banana-soundcloud://localhost"), "nobody else can read them");
  assert.equal(posted.at(-1)[0].positionMs, 90_500);
});

test("the script for the media keys leaves every page but the player's own frame alone", () => {
  for (const place of [{ origin: "banana-soundcloud://localhost" }, { origin: "null" }, { origin: "https://w.soundcloud.com.example.com" }, { framed: false }]) {
    const { taken, session } = keyPage(place);
    assert.equal(taken.size, 0, JSON.stringify(place));
    session.setActionHandler("play", () => {});
    assert.equal(taken.size, 1, JSON.stringify(place));
  }
});

test("SoundCloud passes on a media key only from the frame of a song, only one that it knows, and only on a Mac", () => {
  const host = page({ location: "banana-soundcloud://localhost/" });
  host.ready();
  const frames = () => host.widgets.map(widget => widget.frame);
  const heard = () => host.messages.splice(0).filter(({ type }) => type.startsWith("media"));
  const press = (frame, key, positionMs, origin) => host.fromFrame(frame, { banana: "mediaKey", key, positionMs }, origin);
  host.send({ type: "load", loadId: 1, permalink, volume: 25 });
  const [song] = frames();
  for (const key of ["play", "pause", "nexttrack", "previoustrack"]) press(song, key, NaN);
  press(song, "seekto", 90_500.4);
  assert.deepEqual(heard(), [
    { type: "mediaKey", key: "play" }, { type: "mediaKey", key: "pause" },
    { type: "mediaKey", key: "nexttrack" }, { type: "mediaKey", key: "previoustrack" },
    { type: "mediaSeek", positionMs: 90_500 },
  ]);

  for (const key of ["stop", "Play", "", undefined, null, 1, ["play"], { play: 1 }, "constructor"]) press(song, key, 1);
  for (const place of [NaN, -1, Infinity, "90", null, undefined, 8 * 24 * 60 * 60 * 1000]) press(song, "seekto", place);
  for (const data of [null, "play", { key: "play" }, { banana: "mediakey", key: "play" }]) host.fromFrame(song, data);
  for (const origin of ["https://example.test", "banana-soundcloud://localhost", "null", ""]) press(song, "play", NaN, origin);
  assert.deepEqual(heard(), [], "a strange word, place or origin");

  // Neither the song that waits nor a playlist that is read plays anything.
  host.send({ type: "prepare", permalink: "https://soundcloud.com/artist/next" });
  host.send({ type: "list", listId: 1, permalink });
  const [, next, list] = frames();
  for (const frame of [next, list, { contentWindow: {} }]) press(frame, "play", NaN);
  assert.deepEqual(heard(), [], "a frame that does not play");

  // Both songs of a blend play, until the first one is gone.
  host.send({ type: "tail" });
  host.send({ type: "load", loadId: 2, permalink: "https://soundcloud.com/artist/next", volume: 0 });
  for (const frame of [song, next]) press(frame, "pause", NaN);
  assert.equal(heard().length, 2);
  host.send({ type: "tailEnd" });
  press(song, "pause", NaN);
  assert.deepEqual(heard(), []);
  host.send({ type: "clear" });
  press(next, "pause", NaN);
  assert.deepEqual(heard(), []);

  const windows = page();
  windows.ready();
  windows.send({ type: "load", loadId: 1, permalink, volume: 25 });
  windows.fromFrame(windows.widgets[0].frame, { banana: "mediaKey", key: "pause" });
  windows.fromFrame(windows.widgets[0].frame, { banana: "mediaKey", key: "seekto", positionMs: 1 });
  assert.deepEqual(windows.messages, [{ type: "bridgeReady" }]);
});
