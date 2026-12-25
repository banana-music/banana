// Listen together, called "Mash" in everything a person reads: the player bar button and its panel, only in builds with
// the `listen-together` feature. Injected next to the bridge, so a build without it carries none of it. It is built from Banana's own parts (the bar's `.ctl` buttons, the menu
// surface, `.btn`, `.plfield`, the Up next row and the toast), and adds only the few layout rules those parts lack.
// It sends `listenTogether` frames and draws what `window.__bananaListen` hears.
(() => {
    "use strict";

    if (location.origin !== "https://banana.localhost" || window.top !== window) {
        return;
    }

    // A person with a note, in the stroke of the bar's other icons (icons.js: 24 box, 1.8 stroke, round ends).
    const ICON = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="9" cy="8" r="3.5"/><path d="M2.5 20c.8-3.6 3.4-5.5 6.5-5.5 1.3 0 2.5.3 3.5 1"/><path d="M18 20.5V13l4-1"/><circle cx="16.3" cy="20.5" r="1.7"/></svg>';

    const css = `
#ltBtn .dot{transform:scale(0)}
#ltBtn.live .dot{transform:scale(1)}
.ltpanel{width:320px;padding:14px 16px 16px;cursor:default}
.ltpanel:focus{outline:none}
.ltpanel{anchor-name:--listen}
@media (max-width:1440px){html:not(.mini-mode) body:has(.ltpanel:not([hidden]))>.toast{bottom:min(max(anchor(--listen top),anchor(--note top,0px)) + 12px,var(--ui-view-h,100vh) - 84px)}}
.ltpanel .mh{padding:0 0 8px}
.ltpanel .lt-code{margin:2px 0 4px;font:700 34px/1.15 var(--display);letter-spacing:.1em;color:var(--text);user-select:all;font-variant-numeric:tabular-nums}
.ltpanel .lt-code.long{font-size:25px;letter-spacing:.06em}
.ltpanel .btn.wide+.btn.wide{margin-top:8px}
.ltpanel .lt-line{margin:0 0 4px;font-size:13px;line-height:18px;color:var(--text2)}
.ltpanel .lt-warn{color:var(--accent-text)}
.ltpanel .lt-what{margin:-4px 0 12px}
.ltpanel .lt-warn+.btn{margin-top:8px}
.ltpanel .uprow{min-height:56px;margin:4px 0 2px;cursor:default;gap:12px}
.ltpanel .uprow .art{width:56px;height:56px;border-radius:6px}
.ltpanel .uprow .tl{font-size:15px;line-height:19px}
.ltpanel .uprow .ar{font-size:13px;line-height:18px}
.ltpanel .lt-foot{display:flex;align-items:center;gap:8px;margin-top:14px;padding-top:14px;border-top:1px solid var(--b2)}
.ltpanel .lt-who{display:flex;align-items:center;gap:8px;flex:1;min-width:0;font-size:13px;color:var(--text2);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.ltpanel .lt-who svg{flex:none;width:16px;height:16px}
.ltpanel .lt-who.on{color:var(--text)}
.ltpanel .lt-who.on svg{color:var(--accent-text)}
.ltpanel .btn{height:36px;padding:0 16px;font-size:14px}
.ltpanel .btn.wide{width:100%}
.ltpanel .lt-or{height:1px;margin:14px 0 12px;background:var(--b2)}
.ltpanel .lt-join{display:flex;gap:8px}
.ltpanel .lt-join .plfield{flex:1;min-width:0;margin:0}
.ltpanel .lt-join .btn{height:auto}
.ltpanel .lt-join input{text-transform:uppercase;letter-spacing:.08em;font-weight:600}
.ltpanel .lt-join input::placeholder{text-transform:none;letter-spacing:0;font-weight:400}
.ltpanel .lt-friends{margin-top:14px;padding-top:12px;border-top:1px solid var(--b2)}
.ltpanel .lt-friends .lt-line{margin:2px 0 0}
.ltpanel .lt-flist{max-height:232px;overflow-y:auto;margin:0 -8px;display:flex;flex-direction:column;gap:2px}
.ltpanel .lt-flist::-webkit-scrollbar{width:4px}
.ltpanel .lt-flist::-webkit-scrollbar-thumb{background:var(--b3);border-radius:4px}
.ltpanel .lt-frow{display:flex;align-items:center;gap:10px;min-height:48px;padding:4px 6px 4px 8px;border-radius:10px}
.ltpanel .lt-frow:hover{background:var(--hover2)}
.lt-pic{flex:none;position:relative;display:grid;place-items:center;width:32px;height:32px;border-radius:50%;font:600 13px/1 var(--ui);color:#1A1505}
.ltpanel .lt-pic::after{content:"";position:absolute;right:-1px;bottom:-1px;width:10px;height:10px;border-radius:50%;background:#4CC38A;box-shadow:0 0 0 2px var(--s4)}
.lt-pic.c1{background:#EA6C86}.lt-pic.c2{background:#7C93EE}.lt-pic.c3{background:#58B59F}.lt-pic.c4{background:#F0903F}
.lt-pic.c5{background:#C88BD6}.lt-pic.c6{background:#5BAFD3}.lt-pic.c7{background:#FFD23F}.lt-pic.c8{background:#EE5A4F}
.ltpanel .lt-ftx{flex:1;min-width:0;display:flex;flex-direction:column}
.ltpanel .lt-fn{font:600 14px/18px var(--ui);color:var(--text);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.ltpanel .lt-fh{font-size:12px;line-height:16px;color:var(--text2);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.ltpanel .lt-add{flex:none;display:grid;place-items:center;width:32px;height:32px;border-radius:50%;color:var(--text)}
.ltpanel .lt-add svg{width:18px;height:18px}
.ltpanel .lt-add:hover,.ltpanel .lt-add:focus-visible{background:var(--hover2);color:var(--accent-text);outline:none}
.ltpanel .lt-add[aria-disabled="true"]{opacity:.35;cursor:default}
.ltpanel .lt-add[aria-disabled="true"]:hover{background:none;color:var(--text)}
.ltpanel .lt-invited{flex:none;padding-right:6px;font-size:12px;color:var(--accent-text)}
.mashcard{position:fixed;top:12px;left:50%;z-index:61;display:flex;align-items:center;gap:12px;width:max-content;max-width:min(460px,calc(100vw - 16px));padding:10px 10px 10px 12px;border-radius:14px;background:var(--s5);border:1px solid var(--b2);box-shadow:var(--shadow);transform:translateX(-50%);animation:ltCardIn var(--t) var(--ease)}
.mashcard .mc-t{flex:1;min-width:0;font-size:14px;line-height:18px;color:var(--text)}
.mashcard .btn{flex:none;height:32px;padding:0 14px;font-size:13px}
.mashcard .mc-t{display:flex;min-width:0;white-space:nowrap}
.mashcard .mc-n{min-width:0;overflow:hidden;text-overflow:ellipsis}
.mashcard .mc-r{flex:none}
.mashcard.short .mc-r{display:none}
/* The mini player has no free place but the seek bar's row, as for Banana's own notice: the card takes it, and gives it
   to a notice for the few seconds one shows, so neither hides the other's buttons. */
html.mini-mode:has(.mashcard:not([hidden])) .mini .prog{visibility:hidden}
html.mini-mode .mashcard{position-anchor:--mini-prog;position-visibility:always;top:calc(anchor(top) - 4px);left:anchor(left);right:anchor(right);bottom:auto;height:calc(anchor-size(height) + 8px);width:auto;max-width:none;box-sizing:border-box;gap:0;padding:0 0 0 10px;border-radius:8px;transform:none;animation:none}
html.mini-mode:has(#toast:not([hidden])) .mashcard{visibility:hidden}
html.mini-mode .mashcard .lt-pic{display:none}
html.mini-mode .mashcard .mc-t{font-size:12px;line-height:16px;padding-right:6px}
html.mini-mode .mashcard .btn{align-self:stretch;height:auto;padding:0 9px;font-size:12px;border-radius:0;border-width:0 0 0 1px}
html.mini-mode .mashcard .btn:last-child{border-radius:0 8px 8px 0}
@keyframes ltCardIn{from{opacity:0;transform:translate(-50%,-6px)}to{opacity:1;transform:translateX(-50%)}}
:root.reduce-motion .mashcard{animation:none}
`;

    const reasons = {
        left: { host: "They left.", guest: "The host ended the Mash." },
        lost: "Lost the connection.",
        tooManyTries: "Too many wrong codes. Start again.",
        expired: "The code ran out. Start again.",
        notFound: "No Mash found. Check the code.",
        wrongCode: "That code didn't work.",
        portBusy: "Another Mash is open on this PC.",
        failed: "Couldn't start a Mash.",
    };
    const reasonText = (s) => {
        const said = reasons[s.reason];
        return typeof said === "object" ? said[s.role === "host" ? "host" : "guest"] : said || "The Mash ended.";
    };

    let nextId = 0x40000000;
    let status = { state: "off" };
    // Whether the host's status came yet: one sent while the page was still loading is dropped, and then the panel asks
    // again, or it would offer only this network.
    let heard = false;
    // A code a link brought: it fills the join field once, and the listener still presses Join.
    let offered = null;
    let lastOffer = 0;
    let before = status;
    let button = null;
    let panel = null;
    let drawn = "";
    let mods = null;
    let said = null;
    // Mash, from the account script: friends online, who is invited, and the invites that came. None while signed out,
    // with Sync off, or in a build without accounts.
    let mash = null;
    let card = null;
    let cardFor = null;
    // Invites answered here with Join or Not now: a status already on its way may still list one.
    const answered = new Set();
    const PLUS = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M12 5v14M5 12h14"/></svg>';
    // The same colour and initial as each friend has in the Friends panel.
    const colour = (handle) => { let h = 0; for (const c of String(handle)) h = (h * 31 + c.charCodeAt(0)) >>> 0; return "c" + (h % 8 + 1); };
    const initial = (name) => (Array.from(String(name).trim())[0] || "?").toUpperCase();

    const SMALL_ICON = ICON.replace('viewBox', 'width="16" height="16" viewBox');
    const people = (n) => n === 0 ? "No one connected" : n === 1 ? "1 person connected" : `${n} people connected`;
    // The connection as the session knows it now. Only paired, open links count; nothing is shown that is not true now.
    function who() {
        const host = status.role === "host";
        if (status.state === "joining") return { text: "Joining…", on: false };
        if (status.state === "waiting") return { text: people(0), on: false };
        if (status.state === "together") {
            return host ? { text: people(status.connected || 0), on: (status.connected || 0) > 0 } : { text: "Connected to the host", on: true };
        }
        return null;
    }
    // The row at the bottom of a running session: who is connected, then its buttons.
    function foot(buttons) {
        const row = el("div", "lt-foot");
        const state = who();
        const line = el("span", "lt-who" + (state && state.on ? " on" : ""));
        line.insertAdjacentHTML("afterbegin", SMALL_ICON);
        line.append(el("span", "", state ? state.text : ""));
        row.append(line, ...buttons);
        return row;
    }

    // Banana's own modules, for the cover, the toast and the zoom. Loaded once, when first needed.
    const load = () => mods || (mods = Promise.all([
        import("/js/state.js"), import("/js/player/cover.js"), import("/js/ui/toast.js"), import("/js/shellZoom.js"), import("/js/ui/art.js"), import("/js/logic/color.js"),
    ]).then(([state, cover, toast, zoom, art, color]) => ({ state, cover, toast, zoom, art, color })));

    function send(payload) {
        const id = nextId;
        nextId = nextId >= 0x7fffffff ? 0x40000000 : nextId + 1;
        window.ipc.postMessage(JSON.stringify({ v: 1, id, sender: "ui", op: "listenTogether", payload }));
    }

    function sendAccount(payload) {
        const id = nextId;
        nextId = nextId >= 0x7fffffff ? 0x40000000 : nextId + 1;
        window.ipc.postMessage(JSON.stringify({ v: 1, id, sender: "ui", op: "account", payload }));
    }

    function el(tag, className, text) {
        const node = document.createElement(tag);
        if (className) node.className = className;
        if (text !== undefined) node.textContent = text;
        return node;
    }

    function btn(label, kind, onClick) {
        const node = el("button", "btn " + kind, label);
        node.type = "button";
        node.addEventListener("click", onClick);
        return node;
    }

    const isOpen = () => !!panel && !panel.hidden;
    const live = () => status.state === "waiting" || status.state === "together";

    function joinForm() {
        const form = el("form", "lt-join");
        const field = el("div", "plfield");
        const input = el("input");
        input.type = "text";
        input.placeholder = "Code";
        // `ABC-DEF` on this network, `K7MQ4-XP2RT9` over the internet, or a pasted link with it after `#`; the host
        // takes the code out of it.
        input.maxLength = 64;
        input.autocomplete = "off";
        input.spellcheck = false;
        input.setAttribute("aria-label", "Code");
        field.append(input);
        if (offered) { input.value = offered; input.dataset.offered = "1"; offered = null; }
        const join = el("button", "btn ghost", "Join");
        join.type = "submit";
        form.append(field, join);
        form.addEventListener("submit", (event) => {
            event.preventDefault();
            if (input.value.trim()) send({ do: "join", code: input.value });
        });
        return form;
    }

    // Friends online, each with a + that invites them; one friend per Mash, so the others wait while one is invited.
    // They sit in a slot of their own, drawn again by itself when only they change, so a typed code, the list's scroll
    // and the focus stay put.
    function friendsPart() {
        const slot = el("div", "lt-fslot");
        slot.append(...friendsBox());
        return [slot];
    }

    function drawFriends() {
        const slot = isOpen() && panel.querySelector(".lt-fslot");
        if (!slot) return;
        const top = slot.querySelector(".lt-flist")?.scrollTop || 0;
        const active = document.activeElement;
        const had = active && slot.contains(active) ? active.dataset.handle || "" : null;
        slot.replaceChildren(...friendsBox());
        const list = slot.querySelector(".lt-flist");
        if (list) list.scrollTop = top;
        if (had !== null) {
            const again = [...slot.querySelectorAll(".lt-add")].find((b) => b.dataset.handle === had);
            (again || panel).focus();
        }
    }

    function friendsBox() {
        if (!mash || !Array.isArray(mash.online)) return [];
        const box = el("div", "lt-friends");
        box.append(el("div", "mh", "Friends online"));
        if (!mash.online.length) {
            if (mash.loaded) box.append(el("p", "lt-line", "None of your friends are online"));
            return [box];
        }
        const list = el("div", "lt-flist");
        list.setAttribute("role", "list");
        list.setAttribute("aria-label", "Friends online");
        const busy = mash.invited.length > 0;
        for (const f of mash.online) {
            const row = el("div", "lt-frow");
            row.setAttribute("role", "listitem");
            const pic = el("span", "lt-pic " + colour(f.handle), initial(f.name));
            pic.setAttribute("aria-hidden", "true");
            const tx = el("span", "lt-ftx");
            tx.append(el("span", "lt-fn", f.name), el("span", "lt-fh", "@" + f.handle));
            row.append(pic, tx);
            if (mash.invited.includes(f.handle)) {
                row.append(el("span", "lt-invited", "Invited"));
            } else {
                const add = el("button", "lt-add");
                add.type = "button";
                add.innerHTML = PLUS;
                add.dataset.handle = f.handle;
                add.title = "Invite " + f.name;
                add.setAttribute("aria-label", "Invite " + f.name);
                if (busy) add.setAttribute("aria-disabled", "true");
                add.addEventListener("click", () => { if (!busy) sendAccount({ do: "mashInvite", handle: f.handle }); });
                row.append(add);
            }
            list.append(row);
        }
        box.append(list);
        return [box];
    }

    // An invite that came: a small card at the top, over the player but clear of its controls, with Join and Not now.
    function drawCard() {
        const invite = mash && Array.isArray(mash.invites) ? mash.invites.find((i) => !answered.has(i.id)) || null : null;
        if (!invite) {
            card?.remove();
            card = null;
            cardFor = null;
            return;
        }
        if (cardFor === invite.id && card && card.isConnected) return;
        card?.remove();
        cardFor = invite.id;
        const text = invite.name + " invites you to a Mash";
        card = el("div", "mashcard");
        card.setAttribute("role", "group");
        card.setAttribute("aria-label", text);
        const pic = el("span", "lt-pic " + colour(invite.handle), initial(invite.name));
        pic.setAttribute("aria-hidden", "true");
        const id = invite.id;
        const gone = () => { card?.remove(); card = null; };
        const join = btn("Join", "primary", () => {
            answered.add(id);
            sendAccount({ do: "mashJoin", id });
            gone();
            if (!covered()) open();
        });
        const later = btn("Not now", "ghost", () => { answered.add(id); sendAccount({ do: "mashNotNow", id }); gone(); });
        // Who invites matters most: without room for the whole line, the rest of it goes from view (it stays in the label
        // and on hover), and only then is the name cut. Both buttons stay whole.
        const line = el("span", "mc-t");
        line.title = text;
        line.append(el("span", "mc-n", invite.name), el("span", "mc-r", "\u00a0invites you to a Mash"));
        card.append(pic, line, join, later);
        const message = document.querySelector("body > #toast");
        if (message) message.before(card); else document.body.append(card);
        fitCard();
        said.textContent = "";
        setTimeout(() => { said.textContent = text; }, 50);
    }

    function fitCard() {
        const line = card && card.querySelector(".mc-t");
        if (!line) return;
        card.classList.remove("short");
        const name = line.querySelector(".mc-n");
        // The name shrinks before the line overflows, so a cut name also means no room.
        if (line.scrollWidth > line.clientWidth || name.scrollWidth > name.clientWidth) card.classList.add("short");
    }

    function songRow(m) {
        const row = el("div", "uprow");
        const cur = m && m.state.curSong();
        // This side's own copy may be tagged a little differently ("neon coast", "Song (feat. X)").
        const fold = (t) => String(t || "").toLowerCase().replace(/[^\p{L}\p{N}]+/gu, " ").trim();
        const a = fold(cur && cur.title), b = fold(status.title);
        const mine = cur && !status.missing && a && b && (a.startsWith(b) || b.startsWith(a));
        // The cover comes from Banana's own cover code: this side's copy of the song, with the page's colours from it.
        // Without a copy here, Banana's own drawn cover for that title stands in, as for any song without artwork.
        const drawn = m ? m.art.artHtml({ cover: m.color.fallbackCover((status.title || "") + "\u0000" + (status.artist || "")) }) : '<span class="art"></span>';
        row.insertAdjacentHTML("afterbegin", mine ? m.cover.coverArt(cur) : drawn);
        const tx = el("span", "tx");
        tx.append(el("span", "tl db", status.title || ""), el("span", "ar ellipsis db", status.artist || ""));
        row.append(tx);
        return row;
    }

    function content(m) {
        const host = status.role === "host";
        const parts = [];
        switch (status.state) {
            case "waiting": {
                // Over the internet the code comes once Banana's server gave the room.
                if (!status.code) {
                    parts.push(el("div", "mh", "Your code"), el("p", "lt-line", "Getting a code…"), ...friendsPart(), foot([btn("End", "ghost", () => send({ do: "leave" }))]));
                    break;
                }
                parts.push(el("div", "mh", "Your code"), el("div", "lt-code" + (status.code.length > 7 ? " long" : ""), status.code));
                if (typeof status.left === "number") parts.push(el("p", "lt-line lt-warn", `Wrong code tried. ${status.left} left.`));
                const copy = btn("Copy", "ghost", async () => {
                    try {
                        await navigator.clipboard.writeText(status.code || "");
                        copy.textContent = "Copied";
                        setTimeout(() => { copy.textContent = "Copy"; }, 1500);
                    } catch { /* the code stays on screen to read out */ }
                });
                parts.push(...friendsPart(), foot([copy, btn("End", "ghost", () => send({ do: "leave" }))]));
                break;
            }
            case "joining":
                parts.push(el("div", "mh", "Mash"), foot([btn("Cancel", "ghost", () => send({ do: "leave" }))]));
                break;
            case "together": {
                parts.push(el("div", "mh", host ? "You're the host" : "Following the host"));
                if (status.title) parts.push(songRow(m));
                if (status.missing) parts.push(el("p", "lt-line lt-warn", missingText(host)));
                else if (status.untitled) parts.push(el("p", "lt-line lt-warn", "This song has no title of its own, so it isn't shared"));
                // The guest hears the same when the host plays nothing and when the host's song can't be shared.
                else if (status.unshared) parts.push(el("p", "lt-line lt-warn", host ? "This song can't be shared yet" : "The host has no song to share right now"));
                parts.push(foot([btn(host ? "End" : "Leave", "ghost", () => send({ do: "leave" }))]));
                break;
            }
            default: {
                parts.push(el("div", "mh", "Mash"));
                parts.push(el("p", "lt-line lt-what", "Listen to the same songs with a friend"));
                if (status.state === "ended") parts.push(el("p", "lt-line lt-warn", reasonText(status)));
                // Over the internet when this build can, through Banana's server; this network stays one click away.
                if (status.internet) {
                    parts.push(btn("Start a Mash", "primary wide", () => send({ do: "host", over: "internet" })),
                        btn("On this network only", "ghost wide", () => send({ do: "host" })));
                } else parts.push(btn("Start a Mash", "primary wide", () => send({ do: "host" })));
                parts.push(...friendsPart(), el("div", "lt-or"), joinForm());
            }
        }
        return parts;
    }

    // Why one side can't play the song. The host only hears that the guest can't; the guest reads why, so they can fix it.
    function missingText(host) {
        if (host) return "Your friend can't play this song";
        const name = {spotify: "Spotify", soundcloud: "SoundCloud", apple: "Apple Music"}[status.service] || null;
        if (name && status.why === "noService") return "Turn on " + name + " in Settings. It starts with the next song";
        if (name && status.why === "signedOut") return "Sign in to " + name + " in Settings, then join again";
        if (name && status.why === "notHere") return "This song can't play here";
        if (name && status.why === "tooMany") return "The host is changing songs quickly. Banana waits a moment";
        if (name && status.why === "slowDown") return name + " asked Banana to slow down. Banana tries again later";
        if (name && status.why === "failed") return "Couldn't load this song";
        if (status.why === "noRecording") return "Couldn't find this version on your services";
        return "You don't have this song";
    }

    // What the panel shows; it is drawn again only when this changes, so a typed code and the focus stay put.
    const drawKey = (m) => JSON.stringify([status.state, status.role, status.code, status.left, status.title, status.artist, status.internet,
        status.missing, status.why, status.service, status.unshared, status.untitled, status.reason, status.connected,
        // The song is drawn only in a running session; elsewhere a song change must not redraw (and empty) the code field.
        status.state === "together" ? m && m.state.curSong()?.id : null,
        // Whether friends show at all; what they show is drawn by drawFriends alone.
        !!mash]);

    function place(m) {
        if (!isOpen() || !button) return;
        // Under the page's zoom, rectangles are in visual pixels and left/top in CSS pixels (the same sum as menu.js).
        const z = (m && m.zoom.zoomFactor(m.state.store.settings.zoom)) || 1;
        const r = button.getBoundingClientRect();
        // Above the whole bar, so it never covers the play button in a narrow window.
        const bar = document.querySelector("#bar")?.getBoundingClientRect() || r;
        const vw = innerWidth / z;
        const w = panel.offsetWidth, h = panel.offsetHeight;
        const x = Math.min(Math.max(8, r.right / z - w), vw - w - 8);
        const y = Math.max(8, bar.top / z - 8 - h);
        panel.style.left = x + "px";
        panel.style.top = y + "px";
        panel.style.transformOrigin = (r.left / z + r.width / z / 2 - x) + "px 100%";
    }

    async function draw(force) {
        const m = await load().catch(() => null);
        if (button) {
            button.classList.toggle("on", live());
            button.classList.toggle("live", live());
            label();
        }
        if (!panel || panel.hidden) return;
        const key = drawKey(m);
        if (!force && key === drawn) return;
        drawn = key;
        const focusedInside = panel.contains(document.activeElement);
        panel.replaceChildren(...content(m));
        place(m);
        // Focus goes into the panel: the panel itself after a link filled the code, so a key meant for the page can't press
        // Join; else the code field when there is one, else the panel (Tab reaches its buttons).
        const filled = panel.querySelector('input[data-offered="1"]');
        if (filled) panel.focus();
        else if (focusedInside || force) (panel.querySelector("input") || panel).focus();
    }

    // Something the panel can't show above: the mini player, or a dialog.
    const covered = () => document.documentElement.classList.contains("mini-mode") || !!document.querySelector("dialog[open]");

    async function open() {
        if (!panel) return;
        if (!heard) send({ do: "status" });
        sendAccount({ do: "mashPopup", on: true });
        panel.hidden = false;
        button.setAttribute("aria-expanded", "true");
        await draw(true);
    }

    function close(refocus) {
        if (!isOpen()) return;
        const inside = panel.contains(document.activeElement);
        panel.hidden = true;
        drawn = "";
        sendAccount({ do: "mashPopup", on: false });
        button.setAttribute("aria-expanded", "false");
        if (refocus || inside) button.focus();
    }

    // With the panel closed, the things the listener must not miss come as Banana's normal toast.
    // Joins, leaves and a missing song: Banana's toast while the panel is closed, a polite announcement while it is open
    // (the toast is a status region itself, so a message is never said twice).
    async function notify() {
        const host = status.role === "host";
        let text = null;
        if (host && status.state === "together" && (status.connected || 0) > (before.state === "together" ? before.connected || 0 : 0)) {
            text = "Someone joined";
        } else if (!host && status.state === "together" && before.state !== "together") {
            text = "Connected to the host";
        } else if (status.state === "together" && status.missing && !(before.missing && before.title === status.title)) {
            text = missingText(host);
        } else if (status.state === "ended" && before.state !== "ended" && ["left", "lost", "tooManyTries", "expired"].includes(status.reason)) {
            text = reasonText(status);
        }
        if (!text) return;
        if (isOpen()) {
            said.textContent = "";
            setTimeout(() => { said.textContent = text; }, 50);
            return;
        }
        const m = await load().catch(() => null);
        if (m) m.toast.toast(text);
    }

    // The button names the state too, so it is clear with the panel closed.
    function label() {
        const state = who();
        const name = state ? "Mash, " + state.text.replace(/…$/, "").replace(/^\w/, (c) => c.toLowerCase()) : "Mash";
        if (button) {
            button.title = name;
            button.setAttribute("aria-label", name);
        }
    }

    Object.defineProperty(window, "__bananaListen", {
        configurable: false,
        writable: false,
        value(next) {
            if (next && typeof next === "object" && typeof next.state === "string") {
                before = status;
                status = next;
                heard = true;
                const offer = next.offer;
                if (offer && typeof offer.n === "number" && offer.n !== lastOffer && typeof offer.code === "string" && /^[2-9A-HJ-NP-Z]{5}-[2-9A-HJ-NP-Z]{6}$/.test(offer.code)) {
                    lastOffer = offer.n;
                    offered = offer.code;
                    // Under the mini player or a dialog the code waits in the field for the next time the panel opens.
                    if (isOpen()) draw(true); else if (!covered()) open();
                } else draw(false);
                notify();
                // The host's answer to a song this guest added, for the page to say.
                if (next.added && (!before || !before.added || before.added.n !== next.added.n)) {
                    window.dispatchEvent(new CustomEvent("banana-mash-added", { detail: next.added }));
                }
                // Home's own reads of Spotify step back while the songs of someone else's session are looked up.
                const following = next.state === "together" && next.role !== "host";
                import("/js/addons.js").then((m) => m.followSession(following)).catch(() => {});
            }
        },
    });

    // The page's Add to queue asks this whether it is a guest in a Mash and may add.
    Object.defineProperty(window, "__bananaListenStatus", {
        configurable: false,
        writable: false,
        value: () => status,
    });

    function seat() {
        const right = document.querySelector("#bar .right");
        const mute = right && right.querySelector("#muteBtn");
        if (!mute || (button && button.isConnected)) return;
        if (!button) {
            button = el("button", "ctl tg");
            button.id = "ltBtn";
            button.type = "button";
            button.title = "Mash";
            button.setAttribute("aria-label", "Mash");
            button.setAttribute("aria-haspopup", "dialog");
            button.setAttribute("aria-expanded", "false");
            button.setAttribute("aria-controls", "ltPanel");
            button.innerHTML = ICON + '<span class="dot"></span>';
            button.addEventListener("click", () => (isOpen() ? close(true) : open()));
        }
        // Between the Now playing (queue) button and the volume, like its neighbours.
        right.insertBefore(button, mute);
        draw(false);
    }

    function mount() {
        const sheet = new CSSStyleSheet();
        sheet.replaceSync(css);
        document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
        panel = el("div", "menu ltpanel");
        panel.id = "ltPanel";
        panel.hidden = true;
        panel.tabIndex = -1;
        panel.setAttribute("role", "dialog");
        panel.setAttribute("aria-label", "Mash");
        said = el("div", "sr");
        said.setAttribute("aria-live", "polite");
        // Before Banana's message, which stands above the open panel in a small window: it can only be placed by something
        // that comes earlier in the page.
        const message = document.querySelector("body > #toast");
        if (message) message.before(panel, said); else document.body.append(panel, said);
        document.addEventListener("keydown", (event) => {
            // The mini player or a dialog over the panel takes its own Escape.
            if (event.key === "Escape" && isOpen() && !covered()) {
                event.stopPropagation();
                close(true);
            }
        }, true);
        document.addEventListener("pointerdown", (event) => {
            if (isOpen() && !panel.contains(event.target) && !(button && button.contains(event.target))) close(false);
        }, true);
        addEventListener("resize", () => { fitCard(); load().then(place).catch(() => {}); });
        document.addEventListener("banana-mash", (event) => {
            mash = event.detail && typeof event.detail === "object" ? event.detail : null;
            drawCard();
            draw(false);
            drawFriends();
        });
        // The list of friends is read only while the pop-up shows in a window that shows.
        document.addEventListener("visibilitychange", () => { if (isOpen()) sendAccount({ do: "mashPopup", on: document.visibilityState !== "hidden" }); });
        // "Start a Mash" in the Friends panel: the pop-up shows the code and who is invited.
        document.addEventListener("banana-mash-show", () => { if (!covered() && !isOpen()) open(); });
        // The mini player has no room for the panel, so the panel goes when it comes.
        new MutationObserver(() => { if (isOpen() && document.documentElement.classList.contains("mini-mode")) close(false); })
            .observe(document.documentElement, { attributes: true, attributeFilter: ["class"] });
        // The song in the panel follows the player while it is open.
        setInterval(() => { if (isOpen() && status.state === "together") draw(false); }, 1000);
        // The bar is drawn by the page after load and may be drawn again; the button goes back each time.
        new MutationObserver(seat).observe(document.body, { childList: true, subtree: true });
        seat();
        send({ do: "status" });
        setTimeout(() => { if (!heard) send({ do: "status" }); }, 2000);
    }

    if (document.readyState === "loading") {
        document.addEventListener("DOMContentLoaded", mount, { once: true });
    } else {
        mount();
    }
})();
