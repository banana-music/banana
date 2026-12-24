// The Banana account in the page, only in builds with the `accounts` feature. It adds the "Banana account" group to
// Settings > Accounts, tells the host about likes and unlikes made in Banana, and puts likes from the website in
// Banana's own lists. It never sends a like to Apple Music, Spotify or SoundCloud: a like from the website goes through
// setLiked or the Apple like list directly, never through the click that also asks Apple.
(() => {
    "use strict";
    if (window.__bananaAccount) return;

    let status = { available: false, state: "signedOut" };
    let mods = null;
    let nextId = 0x50000000;
    // The like lists as last seen: key -> what the site may hear of the song (null until the library has it).
    let snap = null;
    const applied = new Set();

    const load = () => mods || (mods = Promise.all([
        import("/js/state.js"), import("/js/actions.js"),
    ]).then(([state, actions]) => ({ state, actions })));

    function send(payload) {
        const id = nextId;
        nextId = nextId >= 0x5fffffff ? 0x50000000 : nextId + 1;
        window.ipc.postMessage(JSON.stringify({ v: 1, id, sender: "ui", op: "account", payload }));
    }

    const text = (v) => (typeof v === "string" ? v : "");
    const ms = (v) => (Number.isFinite(v) && v > 0 ? Math.min(Math.round(v), 86400000) : null);
    const at = (v) => (Number.isFinite(v) && v > 0 ? Math.round(v) : null);

    // What the site may hear of a song from the library: title, artist, album, length, and a service's public id.
    function describe(s, st) {
        if (!s || !text(s.title) || !text(st.artistName(s))) return null;
        const id = s.identity || {};
        let source = "pc", ref;
        if (id.catalog !== undefined) { source = "apple"; ref = String(id.catalog); }
        // A song uploaded to your own Apple Music library may be titled after its file: it never goes.
        else if (id.libraryUpload !== undefined) return null;
        else if (id.soundcloud !== undefined || id.soundCloud !== undefined) { source = "soundcloud"; ref = String(id.soundcloud ?? id.soundCloud); }
        else if (id.spotify !== undefined) { source = "spotify"; ref = String(id.spotify).split(":").pop(); }
        else if (id.addon !== undefined) {
            if (id.addon?.source !== "spotify") return null;
            source = "spotify"; ref = String(id.addon.id).split(":").pop();
        } else if (id.local === undefined) return null;
        const out = { title: s.title, artist: st.artistName(s), album: text(st.albumTitle(s)), lengthMs: ms(s.durationMs), source };
        if (ref) out.ref = ref;
        // The host checks a PC song's title against its file by this id, and sends neither the id nor a title that
        // came from the file name.
        if (source === "pc" && id.local !== undefined) out.local = String(id.local);
        return out;
    }

    function likesNow(m) {
        const { store, Lib } = m.state;
        const out = new Map();
        for (const id of store.likes) out.set("p:" + id, describe(Lib.songs.get(id), m.state));
        for (const [cat, r] of Object.entries(store.appleLikes)) {
            out.set("a:" + cat, r && text(r.title) && text(r.artist) ? { title: r.title, artist: r.artist, album: text(r.album), lengthMs: ms(r.durationMs), source: "apple", ref: cat, at: at(r.likedAt) } : null);
        }
        for (const [link, r] of Object.entries(store.scLikes)) {
            out.set("s:" + link, r && text(r.title) && text(r.artist) ? { title: r.title, artist: r.artist, album: "", lengthMs: ms(r.durationMs), source: "soundcloud", ref: link, at: at(r.likedAt) } : null);
        }
        return out;
    }

    function sendChanges(doWhat, changes, extra = {}) {
        for (let i = 0; i < changes.length || (i === 0 && doWhat === "old"); i += 50) {
            send({ do: doWhat, ...extra, changes: changes.slice(i, i + 50) });
            if (doWhat === "old") { doWhat = "likes"; extra = {}; }
        }
    }

    // The Apple Music and SoundCloud like lists keep their newest likes only: a full list drops its oldest one by
    // itself. Such a drop is not the listener's unlike, so it must not reach the website.
    function trimmed(key, song, now, cap) {
        const kind = key.slice(0, 2);
        if (kind !== "a:" && kind !== "s:") return false;
        let count = 0, oldest = Infinity;
        for (const [k, s] of now) {
            if (!k.startsWith(kind)) continue;
            count += 1;
            if (s && s.at && s.at < oldest) oldest = s.at;
        }
        return count >= cap && (!song.at || song.at <= oldest);
    }

    // Likes and unlikes made in Banana since the last look. Only keys that come and go count, so a library that
    // finishes loading sends nothing.
    async function watchLikes() {
        if (status.state !== "signedIn" || !status.sync) { snap = null; return; }
        const m = await load().catch(() => null);
        if (!m) return;
        const now = likesNow(m);
        if (!snap) { snap = now; return; }
        const cap = Number(m.state.APPLE_LIKES_MAX) || 500;
        const changes = [];
        for (const [key, song] of now) if (!snap.has(key) && song) changes.push({ ...song, liked: true, at: song.at || Date.now() });
        for (const [key, song] of snap) if (!now.has(key) && song && !trimmed(key, song, now, cap)) changes.push({ ...song, liked: false, at: Date.now() });
        const before = snap;
        snap = new Map([...now].map(([key, song]) => [key, song ?? before.get(key) ?? null]));
        if (changes.length) sendChanges("likes", changes);
    }

    const fold = (t) => String(t || "").toLowerCase().replace(/[^\p{L}\p{N}]+/gu, " ").trim();
    const firstArtist = (a) => fold(String(a || "").split(/,|&|;| feat| ft\./i)[0]);

    // One look-up of the PC's songs by title and first artist, built once for each batch.
    function pcIndex(state) {
        const index = new Map();
        for (const x of state.Lib.songs.values()) {
            if (!x.identity || x.identity.local === undefined) continue;
            const k = fold(x.title) + "\u001f" + firstArtist(state.artistName(x));
            const list = index.get(k);
            if (list) list.push(x); else index.set(k, [x]);
        }
        return index;
    }

    // The streamed list a like belongs in: Apple Music by catalog id, SoundCloud by link.
    function putInList(state, list, key, like, s) {
        const has = !!list[key];
        if (like.liked && !has) {
            const rec = { title: s.title, artist: s.artist, durationMs: s.lengthMs || 0, likedAt: state.nextAppleLikeAt(list) };
            list[key] = list === state.store.appleLikes ? { catalog: key, album: text(s.album), ...rec } : rec;
            state.trimAppleLikes(list);
        } else if (!like.liked && has) delete list[key];
        else return;
        if (list === state.store.appleLikes) state.ensureAppleLikeSongs(); else state.ensureScLikeSongs();
        state.save();
    }

    // A like from the website goes in Banana's own lists, and nowhere else. Every like handed over is answered: put in
    // place, or with no place on this PC, so none waits in the host for good.
    async function applyIncoming(list) {
        if (!list.length) return;
        const m = await load().catch(() => null);
        if (!m || !m.state.Lib.data) return;
        const { state, actions } = m;
        const done = [];
        let index = null;
        for (const like of list) {
            const seen = like.songId + ":" + !!like.liked;
            if (applied.has(seen)) continue;
            const s = like.song || {};
            const own = typeof like.key === "string" ? like.key : "";
            let key = null;
            if (own.startsWith("soundcloud:")) {
                const link = own.slice("soundcloud:".length);
                putInList(state, state.store.scLikes, link, like, s);
                key = "s:" + link;
            } else if (s.source === "apple" && s.ref) {
                putInList(state, state.store.appleLikes, s.ref, like, s);
                actions.drawHearts(s.ref);
                key = "a:" + s.ref;
            } else if (own.startsWith("spotify:")) {
                const id = own.slice("spotify:".length);
                const found = [...state.store.likes].map((x) => state.Lib.songs.get(x)).find((x) => x && x.identity && x.identity.addon
                    && x.identity.addon.source === "spotify" && String(x.identity.addon.id).split(":").pop() === id);
                if (found && !like.liked) { actions.setLiked(found.id, false); key = "p:" + found.id; }
            } else {
                index = index || pcIndex(state);
                const found = (index.get(fold(s.title) + "\u001f" + firstArtist(s.artist)) || [])
                    .find((x) => !s.lengthMs || !x.durationMs || Math.abs(x.durationMs - s.lengthMs) <= 3000);
                if (found) { actions.setLiked(found.id, !!like.liked); key = "p:" + found.id; }
            }
            if (key && snap) { if (like.liked) snap.set(key, describe(state.Lib.songs.get(key.slice(2)), state) || snap.get(key) || null); else snap.delete(key); }
            applied.add(seen);
            done.push(like.songId);
        }
        if (done.length) send({ do: "applied", ids: done });
    }

    // ---------- Settings > Accounts ----------
    const css = `
.acct-banana .srow .acts{display:flex;gap:8px;flex:none}
.acct-banana .acctbtn.primary{background:var(--accent);border-color:var(--accent);color:var(--on-accent,#1A1505)}
`;
    function el(tag, cls, t) { const n = document.createElement(tag); if (cls) n.className = cls; if (t !== undefined) n.textContent = t; return n; }
    function btn(label, what, primary) { const b = el("button", "btn ghost acctbtn" + (primary ? " primary" : ""), label); b.type = "button"; b.dataset.acct = what; return b; }
    function row(label, desc, controls, id) {
        const r = el("div", "srow acctrow");
        const l = el("div", "l");
        const lt = el("div", "lt", label); lt.id = "lbl-acct-" + id;
        l.append(lt);
        if (desc) { const d = el("div", "ld", desc); d.id = "dsc-acct-" + id; l.append(d); }
        r.append(l);
        if (controls.length === 1) r.append(controls[0]);
        else if (controls.length) { const a = el("div", "acts"); a.append(...controls); r.append(a); }
        return r;
    }
    const plays = (n) => n + (n === 1 ? " play" : " plays");
    function syncLine() {
        if (!status.sync) return "Sync is paused";
        if (status.historyPaused) return "History is paused on the website";
        let line = status.problem === "offline" ? "Couldn't reach the website. Trying again soon"
            : status.waitingPlays > 0 ? "Waiting to send " + plays(status.waitingPlays) : "Sync is on";
        if (status.droppedPlays > 0) line += ". " + plays(status.droppedPlays) + " couldn't be kept";
        return line;
    }
    function groupRows() {
        const rows = [];
        if (status.state === "waiting") {
            const r = row("Banana account", "Finish in your browser.", [btn("Cancel", "cancel")], "main");
            // Only test builds against a server on this PC send it: they open no browser, the test does.
            if (typeof status.connectUrl === "string") r.dataset.connectUrl = status.connectUrl;
            rows.push(r);
        } else if (status.state === "signedIn") {
            const who = status.name ? "Signed in as " + status.name + (status.handle ? " (@" + status.handle + ")" : "") : "Signed in";
            rows.push(row("Banana account", who, [btn("Sign out", "signOut")], "main"));
            const s = el("button", "switch");
            s.setAttribute("role", "switch");
            s.setAttribute("aria-checked", String(!!status.sync));
            s.setAttribute("aria-labelledby", "lbl-acct-sync");
            s.setAttribute("aria-describedby", "dsc-acct-sync");
            s.dataset.acct = "sync";
            rows.push(row("Sync", syncLine(), [s], "sync"));
            if (status.askOld) {
                rows.push(row("Also add the songs you already like?", "Banana sends their title, artist, album, length, when you liked them, and a streamed song's link. Plays from before today stay on this PC.", [btn("Add them", "addOld", true), btn("Not now", "notOld")], "old"));
            }
        } else {
            const problem = { signInFailed: "Couldn't sign in. Try again.", signedOutOnSite: "Signed out on the website.", tooOld: "Update Banana to use your account." }[status.problem];
            rows.push(row("Banana account", problem || "See your plays and likes on the Banana website. Banana sends the songs you play and like, never your files, folders, searches or other sign-ins.", [btn("Sign in", "signIn", true)], "main"));
        }
        return rows;
    }
    function drawGroup() {
        const tab = document.querySelector("#tab-accounts");
        const panel = document.querySelector("#settings #setPanel");
        const old = panel && panel.querySelector(".acct-banana");
        if (!status.available || !panel || !tab || tab.getAttribute("aria-selected") !== "true") { old?.remove(); return; }
        const g = el("section", "sgroup acct-banana");
        g.setAttribute("aria-label", "Banana account");
        g.append(el("h3", "", "Banana account"));
        const card = el("div", "scard");
        card.append(...groupRows());
        g.append(card);
        const focused = old && old.contains(document.activeElement) ? document.activeElement.dataset.acct : null;
        if (old) old.replaceWith(g); else panel.prepend(g);
        if (focused) g.querySelector('[data-acct="' + focused + '"]')?.focus({ preventScroll: true });
    }
    async function onClick(event) {
        const b = event.target.closest && event.target.closest("[data-acct]");
        if (!b || !b.closest(".acct-banana")) return;
        event.stopPropagation();
        const what = b.dataset.acct;
        if (what === "signIn" || what === "cancel" || what === "signOut") send({ do: what });
        else if (what === "sync") send({ do: "sync", on: b.getAttribute("aria-checked") !== "true" });
        else if (what === "notOld") send({ do: "old", on: false });
        else if (what === "addOld") {
            const m = await load().catch(() => null);
            const all = m ? [...likesNow(m).values()].filter(Boolean).map((s) => ({ ...s, liked: true, at: s.at || Date.now() })) : [];
            sendChanges("old", all, { on: true });
        }
    }

    Object.defineProperty(window, "__bananaAccount", {
        configurable: false,
        writable: false,
        value(next) {
            if (!next || typeof next !== "object" || typeof next.state !== "string") return;
            status = next;
            // Only test builds send it.
            if (Array.isArray(next.testHeard)) document.documentElement.dataset.accountHeard = next.testHeard.join(",");
            drawGroup();
            if (Array.isArray(next.likesIn)) applyIncoming(next.likesIn);
        },
    });

    function start() {
        const sheet = new CSSStyleSheet();
        sheet.replaceSync(css);
        document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
        document.addEventListener("click", onClick, true);
        // Settings draws its panel again on every change; the group goes back in each time.
        const dialog = document.querySelector("#settings");
        let asked = 0;
        // A status sent before the page finished loading is dropped by the window, so the page asks again when
        // Settings opens without one.
        const ask = () => { if (!status.available && Date.now() - asked > 2000) { asked = Date.now(); send({ do: "status" }); } };
        if (dialog) new MutationObserver(() => { if (!dialog.querySelector(".acct-banana")) { drawGroup(); ask(); } }).observe(dialog, { childList: true, subtree: true });
        send({ do: "status" });
        setTimeout(() => send({ do: "status" }), 2000);
        send({ do: "tz", minutes: Math.max(-840, Math.min(840, -new Date().getTimezoneOffset())) });
        setInterval(watchLikes, 1500);
        setInterval(() => send({ do: "tz", minutes: Math.max(-840, Math.min(840, -new Date().getTimezoneOffset())) }), 3600000);
    }
    if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start, { once: true });
    else start();
})();
