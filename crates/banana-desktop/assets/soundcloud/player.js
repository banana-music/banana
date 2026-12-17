(() => {
  "use strict";
  if (location.href !== "https://banana-soundcloud.localhost/") return;

  const maxTime = 7 * 24 * 60 * 60 * 1000;
  let current;

  function emit(type, fields = {}) {
    window.ipc.postMessage(JSON.stringify({ type, ...fields }));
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
    const player = { widget, frame, events: [], ready: false, queue: [], volume: command.volume };
    current = player;
    const publish = (type, fields) => emit(type, { loadId: command.loadId, ...fields });
    const duration = () => widget.getDuration(value => {
      if (current === player) withTime(value, durationMs => publish("duration", { durationMs }));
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
    player.timeout = setTimeout(() => fail("widgetTimeout"), 12000);
    let lastProgress = -Infinity;
    bind(events.PLAY_PROGRESS, data => {
      if (!player.ready) return;
      const now = performance.now();
      if (now - lastProgress < 200) return;
      withTime(data?.currentPosition, positionMs => {
        lastProgress = now;
        publish("progress", { positionMs });
      });
    });
    bind(events.READY, () => {
      if (player.ready) return;
      player.ready = true;
      clearTimeout(player.timeout);
      widget.setVolume(player.volume);
      publish("ready");
      duration();
      for (const queued of player.queue.splice(0)) apply(player, queued);
    });
    bind(events.PLAY, () => {
      if (!player.ready) return;
      lastProgress = -Infinity;
      publish("play");
      duration();
    });
    bind(events.PAUSE, () => {
      if (player.ready) publish("pause");
    });
    bind(events.FINISH, () => {
      if (player.ready) publish("finish");
    });
    bind(events.SEEK, () => {
      lastProgress = -Infinity;
    });
    bind(events.ERROR, () => fail("widgetError"));
  }

  function apply(player, command) {
    switch (command.type) {
      case "play": player.widget.play(); break;
      case "pause": player.widget.pause(); break;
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
