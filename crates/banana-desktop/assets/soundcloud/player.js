(() => {
  "use strict";
  // The page's address on Windows and on a Mac.
  if (!["https://banana-soundcloud.localhost/", "banana-soundcloud://localhost/"].includes(location.href)) return;

  const maxTime = 7 * 24 * 60 * 60 * 1000;
  let current;
  // The output device Banana chose, once it sent one. Only the frames that play are told.
  let output;
  const widgetOrigin = "https://w.soundcloud.com";

  function sendOutput(player = current) {
    if (output && player) player.frame.contentWindow?.postMessage({ banana: "output", target: output }, widgetOrigin);
  }

  // Only a Mac has keys.js, which passes on the media keys that macOS gives to the frame of a song.
  const onMac = location.href === "banana-soundcloud://localhost/";
  const mediaKeys = ["play", "pause", "nexttrack", "previoustrack"];

  function press({ key, positionMs }) {
    if (mediaKeys.includes(key)) emit("mediaKey", { key });
    else if (key === "seekto") withTime(positionMs, place => emit("mediaSeek", { positionMs: place }));
  }

  window.addEventListener?.("message", event => {
    if (event.origin !== widgetOrigin) return;
    const from = player => !!player && event.source === player.frame.contentWindow;
    const data = event.data;
    if (onMac && data?.banana === "mediaKey") {
      // The song that fades out still plays, and macOS may give the keys to that one.
      if (from(current) || from(tail)) press(data);
      return;
    }
    if (!from(current)) return;
    if (data?.banana === "outputHello") sendOutput();
    else if (data?.banana === "outputStatus" && data.seq === output?.seq) {
      emit("output", { seq: output.seq, ok: data.ok === true });
    }
  });
  // The next song's player, loaded during the last seconds of this one so the wait between them is shorter. Nothing plays
  // in it until its song is loaded.
  let prepared;
  // The song before, which fades out behind the current one during a blend. It reports nothing any more.
  let tail;
  // The app ends a tail. When it does not, its song ends it, or this time does: two songs are never left playing.
  const maxTail = 20000;

  function emit(type, fields = {}) {
    window.ipc.postMessage(JSON.stringify({ type, ...fields }));
  }

  // A lone surrogate becomes U+FFFD. The host's JSON reader refuses one, and with it the whole message it came in.
  function wellFormed(text) {
    return typeof text.toWellFormed === "function"
      ? text.toWellFormed()
      : text.replace(/[\uD800-\uDBFF](?![\uDC00-\uDFFF])|(?<![\uD800-\uDBFF])[\uDC00-\uDFFF]/g, "\uFFFD");
  }

  // Credit text is literal and bounded: whole code points, at most 120.
  function creditText(value) {
    return typeof value === "string" ? Array.from(wellFormed(value.trim())).slice(0, 120).join("") : "";
  }

  // Only a canonical public page is linked; anything else credits the playlist page.
  function creditLink(value) {
    return typeof value === "string" && value.length <= 200 && /^https:\/\/soundcloud\.com\/[A-Za-z0-9_-]+\/[A-Za-z0-9_-]+$/.test(value)
      ? value
      : null;
  }

  function withTime(value, send) {
    if (typeof value === "number" && Number.isFinite(value) && value >= 0 && value <= maxTime) {
      send(Math.round(value));
    }
  }

  function close(player) {
    if (!player) return;
    clearTimeout(player.timeout);
    clearTimeout(player.playTimeout);
    for (const event of player.events) player.widget.unbind(event);
    player.frame.remove();
  }

  function unload() {
    const previous = current;
    current = undefined;
    close(previous);
  }

  function endTail() {
    const previous = tail;
    tail = undefined;
    close(previous);
  }

  function startTail() {
    endTail();
    if (!current) return;
    tail = current;
    current = undefined;
    clearTimeout(tail.playTimeout);
    tail.timeout = setTimeout(endTail, maxTail);
  }

  function forget() {
    const previous = prepared;
    prepared = undefined;
    close(previous);
  }

  function prepare(command) {
    if (prepared && prepared.permalink === command.permalink) return;
    forget();
    if (!command.permalink || !window.SC?.Widget) return;
    prepared = open(command.permalink);
    // One that does not come up is dropped without a word: the song then loads as usual.
    prepared.timeout = setTimeout(forget, 12000);
  }

  function load(command) {
    unload();
    if (!window.SC?.Widget) {
      emit("error", { loadId: command.loadId, reason: "widgetUnavailable" });
      return;
    }
    let player;
    if (prepared?.permalink === command.permalink) {
      player = prepared;
      prepared = undefined;
      clearTimeout(player.timeout);
    } else {
      forget();
      player = open(command.permalink);
    }
    current = player;
    // A player that was loaded ahead said hello before it was the current one, so it is told the device now.
    sendOutput();
    player.loadId = command.loadId;
    player.volume = command.volume;
    if (player.ready) player.start();
    else player.timeout = setTimeout(() => player.fail("widgetTimeout"), 12000);
  }

  function open(permalink) {
    const frame = document.createElement("iframe");
    frame.title = "SoundCloud player";
    // speaker-selection is only granted to this page while a device is chosen.
    frame.allow = "autoplay; encrypted-media; speaker-selection";
    const source = new URL("https://w.soundcloud.com/player/");
    source.search = new URLSearchParams({
      url: permalink,
      auto_play: "false",
      show_artwork: "false",
      show_user: "false",
      // SoundCloud would pause the first of two songs that blend. Only this page starts them, and it stops the first.
      single_active: "false",
    });
    frame.src = source.href;
    document.body.append(frame);

    const widget = window.SC.Widget(frame);
    const events = window.SC.Widget.Events;
    const playlist = new URL(permalink).pathname.split("/")[2] === "sets";
    const player = { permalink, widget, frame, events: [], ready: false, queue: [] };
    const publish = (type, fields) => emit(type, { loadId: player.loadId, ...fields });
    const duration = () => widget.getDuration(value => {
      if (current === player) withTime(value, durationMs => {
        player.durationMs = durationMs;
        publish("duration", { durationMs });
      });
    });
    const bind = (event, handle) => {
      player.events.push(event);
      widget.bind(event, data => {
        if (tail === player && (event === events.FINISH || event === events.ERROR)) endTail();
        const ahead = prepared === player && (event === events.READY || event === events.ERROR);
        if (current === player || ahead) handle(data);
      });
    };

    const fail = reason => {
      if (prepared === player) {
        forget();
        return;
      }
      unload();
      publish("error", { reason });
    };
    player.fail = fail;
    // A song that waits for the network is not paused. One that stopped by itself is, and counts as quiet.
    player.check = () => widget.isPaused(paused => {
      if (current === player && paused === false) publish("alive");
    });
    let lastProgress = -Infinity;
    bind(events.PLAY_PROGRESS, data => {
      if (!player.ready) return;
      const now = performance.now();
      if (now - lastProgress < 200) return;
      withTime(data?.currentPosition, positionMs => {
        lastProgress = now;
        player.positionMs = positionMs;
        publish("progress", { positionMs });
      });
    });
    bind(events.READY, () => {
      if (player.ready) return;
      player.ready = true;
      clearTimeout(player.timeout);
      // SoundCloud plays only 30 seconds of some songs, and the widget still gives the length of the whole song. It knows
      // at once, so such a song is refused before it is heard. The start does not wait for this answer.
      if (!playlist) {
        widget.getCurrentSound(sound => {
          player.preview = !!sound && typeof sound === "object" && access(sound) === "preview";
          if (player.preview && current === player) fail("preview");
        });
      }
      if (current === player) player.start();
    });
    // The song is this player's now, and the widget is up.
    player.start = () => {
      if (player.preview) {
        fail("preview");
        return;
      }
      widget.setVolume(player.volume / 10);
      publish("ready");
      if (playlist) {
        widget.getSounds(sounds => {
          if (current === player && Array.isArray(sounds)) player.soundCount = sounds.length;
        });
      }
      duration();
      for (const queued of player.queue.splice(0)) apply(player, queued);
    };
    bind(events.PLAY, () => {
      if (!player.ready) return;
      // The widget loses a pause that comes before its sound has started, so it gets it again now.
      if (player.paused) {
        widget.pause();
        return;
      }
      clearTimeout(player.playTimeout);
      lastProgress = -Infinity;
      if (playlist) {
        player.soundIndex = undefined;
        widget.getCurrentSoundIndex(index => {
          if (current === player && Number.isSafeInteger(index) && index >= 0) player.soundIndex = index;
        });
        // The app shows the uploader of the sound playing now, since the widget is hidden.
        widget.getCurrentSound(sound => {
          if (current !== player || !sound || typeof sound !== "object") return;
          const title = creditText(sound.title);
          const uploader = creditText(sound.user && sound.user.username);
          if (title && uploader) publish("sound", { title, uploader, permalink: creditLink(sound.permalink_url) });
        });
      }
      publish("play");
      duration();
    });
    bind(events.PAUSE, () => {
      if (player.ready) publish("pause");
    });
    bind(events.FINISH, data => {
      if (!player.ready) return;
      const finish = positionMs => {
        if (player.durationMs > 0 && positionMs + 1500 < player.durationMs) {
          fail("incompletePlayback");
        } else if (!playlist || player.soundIndex === player.soundCount - 1) {
          publish("finish");
        } else if (player.soundIndex === undefined || !player.soundCount) {
          fail("widgetUnavailable");
        }
      };
      withTime(data?.currentPosition ?? player.positionMs ?? player.durationMs ?? 0, finish);
    });
    bind(events.SEEK, data => {
      if (!player.ready) return;
      lastProgress = -Infinity;
      withTime(data?.currentPosition, positionMs => {
        player.positionMs = positionMs;
        publish("seeked", { positionMs });
      });
    });
    bind(events.ERROR, () => fail("widgetError"));
    return player;
  }

  function apply(player, command) {
    switch (command.type) {
      case "play":
        clearTimeout(player.playTimeout);
        player.playTimeout = setTimeout(() => player.fail("widgetTimeout"), 12000);
        player.paused = false;
        player.widget.play();
        break;
      case "pause":
        clearTimeout(player.playTimeout);
        player.paused = true;
        player.widget.pause();
        break;
      case "seek": player.widget.seekTo(command.positionMs); break;
      case "volume": player.widget.setVolume(command.permille / 10); break;
    }
  }

  // The widget's own data for each song of a playlist, read before any of them is queued so the app knows the
  // uploader from the start. A hidden widget of its own reads it, so a song that is playing is not disturbed.
  const maxListed = 200;
  const listTimeout = 15000;
  let lister;

  function unlist() {
    if (!lister) return;
    const previous = lister;
    lister = undefined;
    clearTimeout(previous.timeout);
    clearTimeout(previous.poll);
    for (const event of previous.events) previous.widget.unbind(event);
    previous.frame.remove();
  }

  // "playable", "preview" or "blocked", from the widget's own fields: `policy` ("ALLOW", "SNIP" for a preview, "BLOCK")
  // and `playable`. A sound that says nothing is taken as playable: the widget refuses it later if it is not.
  function access(sound) {
    if (sound.policy === "BLOCK" || sound.playable === false || sound.access === "blocked") return "blocked";
    if (sound.policy === "SNIP" || sound.access === "preview") return "preview";
    return "playable";
  }

  // The widget lists a playlist at once but fills in the songs after the first few a moment later: until then a song
  // is only an id with no title, page or uploader. It fills them in by itself (nothing here plays or skips), so the
  // listing waits, up to a limit, until every song it will give has its details.
  const hydrateTime = 10000;
  const hydratePoll = 400;
  const hydrated = sound => !!sound && typeof sound === "object" && typeof sound.title === "string" && sound.title !== "";

  function member(sound) {
    const item = sound && typeof sound === "object" ? sound : {};
    return {
      // The widget may name a page with http: the canonical form is https.
      permalink: creditLink(typeof item.permalink_url === "string" ? item.permalink_url.replace(/^http:\/\//, "https://") : null),
      title: creditText(item.title),
      uploader: creditText(item.user && item.user.username),
      // Counted in bytes, as the host counts it: one address over its limit would otherwise cost the whole listing.
      artwork: typeof item.artwork_url === "string" && item.artwork_url.isWellFormed?.() !== false && byteLength(item.artwork_url) <= 512 ? item.artwork_url : null,
      access: access(item),
    };
  }

  // The host drops an event over 512 KiB, so the listing is cut to fit under this before it is sent: the songs at the
  // end go first, and `total` still says how many the playlist has. Even 200 songs of the longest allowed text in
  // four-byte characters leave the first 100 well inside it.
  const maxListingBytes = 500000;
  function byteLength(text) {
    try {
      return unescape(encodeURIComponent(text)).length;
    } catch {
      return text.length * 3;
    }
  }
  function fit(members) {
    let bytes = 200; // the message around the songs
    const kept = [];
    for (const item of members) {
      bytes += byteLength(JSON.stringify(item)) + 1;
      if (bytes > maxListingBytes) break;
      kept.push(item);
    }
    return kept;
  }

  function list(command) {
    unlist();
    const listId = command.listId;
    const fail = () => {
      if (lister && lister.id === listId) unlist();
      emit("listFailed", { listId });
    };
    if (!window.SC?.Widget) {
      fail();
      return;
    }
    const frame = document.createElement("iframe");
    frame.id = `soundcloud-list-${listId}`;
    frame.title = "SoundCloud playlist";
    const source = new URL("https://w.soundcloud.com/player/");
    source.search = new URLSearchParams({
      url: command.permalink,
      auto_play: "false",
      show_artwork: "false",
      show_user: "false",
    });
    frame.src = source.href;
    document.body.append(frame);
    const widget = window.SC.Widget(frame);
    const events = window.SC.Widget.Events;
    const reading = { id: listId, widget, frame, events: [events.READY, events.ERROR] };
    reading.timeout = setTimeout(fail, listTimeout);
    lister = reading;
    const read = since => widget.getSounds(sounds => {
      if (lister !== reading) return;
      const late = performance.now() - since >= hydrateTime;
      const listed = Array.isArray(sounds) ? sounds : [];
      if (!late && (listed.length === 0 || !listed.slice(0, maxListed).every(hydrated))) {
        reading.poll = setTimeout(() => read(since), hydratePoll);
        return;
      }
      if (listed.length === 0) {
        fail();
        return;
      }
      const members = fit(listed.slice(0, maxListed).map(member));
      unlist();
      emit("members", { listId, total: listed.length, members });
    });
    widget.bind(events.READY, () => {
      if (lister === reading) read(performance.now());
    });
    widget.bind(events.ERROR, () => {
      if (lister === reading) fail();
    });
  }

  function receive(command) {
    if (command.type === "output") {
      output = { seq: command.seq, device: command.device };
      sendOutput();
      // The song that fades out goes along. Only the current one answers for the device.
      if (tail) sendOutput(tail);
      return;
    }
    if (command.type === "list") {
      list(command);
      return;
    }
    if (command.type === "load") {
      load(command);
      return;
    }
    if (command.type === "prepare") {
      prepare(command);
      return;
    }
    if (command.type === "tail") {
      startTail();
      return;
    }
    if (command.type === "tailVolume") {
      tail?.widget.setVolume(command.permille / 10);
      return;
    }
    if (command.type === "tailEnd") {
      endTail();
      return;
    }
    if (command.type === "clear") {
      unload();
      forget();
      return;
    }
    if (!current) return;
    // Only an answer from the player itself counts. While it loads, its own time limit speaks for it.
    if (command.type === "check") {
      if (current.ready) current.check();
      return;
    }
    if (current.ready) apply(current, command);
    else if (command.type === "volume") current.volume = command.permille;
    else {
      current.queue = current.queue.filter(item =>
        command.type === "seek" ? item.type !== "seek" : item.type === "seek"
      );
      current.queue.push(command);
    }
  }

  Object.defineProperty(window, "__bananaSoundCloudCommand", { value: receive });
  document.addEventListener("DOMContentLoaded", () => {
    emit("bridgeReady");
  }, { once: true });
})();
