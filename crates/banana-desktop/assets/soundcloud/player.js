(() => {
  "use strict";
  if (location.href !== "https://banana-soundcloud.localhost/") return;

  const maxTime = 7 * 24 * 60 * 60 * 1000;
  let current;

  function emit(type, fields = {}) {
    window.ipc.postMessage(JSON.stringify({ type, ...fields }));
  }

  // Credit text is literal and bounded: whole code points, at most 120.
  function creditText(value) {
    return typeof value === "string" ? Array.from(value.trim()).slice(0, 120).join("") : "";
  }

  // Only a canonical public page is linked; anything else credits the playlist page.
  function creditLink(value) {
    return typeof value === "string" && /^https:\/\/soundcloud\.com\/[A-Za-z0-9_-]+\/[A-Za-z0-9_-]+$/.test(value)
      ? value
      : null;
  }

  function withTime(value, send) {
    if (typeof value === "number" && Number.isFinite(value) && value >= 0 && value <= maxTime) {
      send(Math.round(value));
    }
  }

  function unload() {
    if (!current) return;
    const previous = current;
    current = undefined;
    clearTimeout(previous.timeout);
    clearTimeout(previous.playTimeout);
    for (const event of previous.events) previous.widget.unbind(event);
    previous.frame.remove();
  }

  function load(command) {
    unload();
    if (!window.SC?.Widget) {
      emit("error", { loadId: command.loadId, reason: "widgetUnavailable" });
      return;
    }

    const frame = document.createElement("iframe");
    frame.id = `soundcloud-${command.loadId}`;
    frame.title = "SoundCloud player";
    frame.allow = "autoplay; encrypted-media";
    const source = new URL("https://w.soundcloud.com/player/");
    source.search = new URLSearchParams({
      url: command.permalink,
      auto_play: "false",
      show_artwork: "false",
      show_user: "false",
      single_active: "true",
    });
    frame.src = source.href;
    document.body.append(frame);

    const widget = window.SC.Widget(frame);
    const events = window.SC.Widget.Events;
    const playlist = new URL(command.permalink).pathname.split("/")[2] === "sets";
    const player = { widget, frame, events: [], ready: false, queue: [], volume: command.volume };
    current = player;
    const publish = (type, fields) => emit(type, { loadId: command.loadId, ...fields });
    const duration = () => widget.getDuration(value => {
      if (current === player) withTime(value, durationMs => {
        player.durationMs = durationMs;
        publish("duration", { durationMs });
      });
    });
    const bind = (event, handle) => {
      player.events.push(event);
      widget.bind(event, data => {
        if (current === player) handle(data);
      });
    };

    const fail = reason => {
      unload();
      publish("error", { reason });
    };
    player.fail = fail;
    // A song that waits for the network is not paused. One that stopped by itself is, and counts as quiet.
    player.check = () => widget.isPaused(paused => {
      if (current === player && paused === false) publish("alive");
    });
    player.timeout = setTimeout(() => fail("widgetTimeout"), 12000);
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
      widget.setVolume(player.volume);
      publish("ready");
      if (playlist) {
        widget.getSounds(sounds => {
          if (current === player && Array.isArray(sounds)) player.soundCount = sounds.length;
        });
      }
      duration();
      for (const queued of player.queue.splice(0)) apply(player, queued);
    });
    bind(events.PLAY, () => {
      if (!player.ready) return;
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
        publish("progress", { positionMs });
      });
    });
    bind(events.ERROR, () => fail("widgetError"));
  }

  function apply(player, command) {
    switch (command.type) {
      case "play":
        clearTimeout(player.playTimeout);
        player.playTimeout = setTimeout(() => player.fail("widgetTimeout"), 12000);
        player.widget.play();
        break;
      case "pause":
        clearTimeout(player.playTimeout);
        player.widget.pause();
        break;
      case "seek": player.widget.seekTo(command.positionMs); break;
      case "volume": player.widget.setVolume(command.percent); break;
    }
  }

  function receive(command) {
    if (command.type === "load" || command.type === "clear") {
      if (command.type === "clear") unload();
      else load(command);
      return;
    }
    if (!current) return;
    // Only an answer from the player itself counts. While it loads, its own time limit speaks for it.
    if (command.type === "check") {
      if (current.ready) current.check();
      return;
    }
    if (current.ready) apply(current, command);
    else if (command.type === "volume") current.volume = command.percent;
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
