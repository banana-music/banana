// Listen together, called "Mash" in everything a person reads: the player bar button and its panel, only in builds with
// the `listen-together` feature. Injected next to the bridge, so a build without it carries none of it. It is built from Banana's own parts (the bar's `.ctl` buttons, the menu
// surface, `.btn`, `.plfield`, the Up next row and the toast), and adds only the few layout rules those parts lack.
// It sends `listenTogether` frames and draws what `window.__bananaListen` hears.
// The file is a function of the page's origin and of whether this is a Mac; `panel_script` in listen.rs ends it with its call.
((origin, mac) => {
    "use strict";

    if (location.origin !== origin || window.top !== window) {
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
.ltpanel .lt-ask{margin:8px 0 0}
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
.ltpanel .lt-pic::after{content:"";position:absolute;right:0;bottom:0;width:10px;height:10px;border-radius:50%;background:#4CC38A;box-shadow:0 0 0 2px var(--s4)}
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
.ltpanel .lt-ib{flex:none;display:grid;place-items:center;width:32px;height:32px;border-radius:50%;color:var(--text)}
.ltpanel .lt-ib svg{width:19px;height:19px}
.ltpanel .lt-ib:hover,.ltpanel .lt-ib:focus-visible,.ltpanel .lt-ib[aria-expanded="true"]{background:var(--hover2);color:var(--accent-text);outline:none}
.ltpanel .uprow .tx{display:flex;flex-direction:column;flex:1;min-width:0}
.ltpanel .lt-hostrow{margin-top:8px}
.ltpanel .lt-hostrow .btn.lt-sync{flex:none;height:32px;padding:0 14px}
.ltpanel .lt-coderow{display:flex;align-items:center;gap:8px}
.ltpanel .lt-coderow .lt-code{min-width:0}
.ltpanel .lt-rules{margin-top:8px;padding:12px 0 4px;border-top:1px solid var(--b2)}
.ltpanel .lt-rules .mh{padding:0 0 2px}
.ltpanel .lt-rule{display:flex;align-items:center;gap:14px;height:44px;cursor:pointer}
.ltpanel .lt-rule>svg{flex:none;width:20px;height:20px;color:var(--text2)}
.ltpanel .lt-rulename{flex:1;min-width:0;font-size:14px;font-weight:600;color:var(--text)}
.ltpanel .lt-faces{display:flex;flex:none;padding-left:6px}
.ltpanel .lt-faces .lt-pic{width:24px;height:24px;margin-left:-6px;font-size:11px;box-shadow:0 0 0 2px var(--s4);overflow:hidden}
.ltpanel .lt-faces .lt-pic::after{content:none}
.ltpanel .lt-faces .lt-plus{background:var(--s6,var(--b3));color:var(--text)}
.ltpanel .lt-count{min-width:0;overflow:hidden;text-overflow:ellipsis}
.ltpanel .lt-more{margin-top:12px}
.ltpanel .lt-more .lt-friends{margin-top:10px}
.lt-pic img{width:100%;height:100%;object-fit:cover;border-radius:50%}
/* A guest playing a song of their own: the big cover shows their song on top and the host's below, each half the middle
   of its cover, with a small picture of each person in its corner. */
.lt-splitbox{position:relative}
.lt-split{position:absolute;inset:0;z-index:3;overflow:hidden;border-radius:inherit;pointer-events:none;container-type:size}
.lt-split .lt-half{position:absolute;left:0;right:0;height:50%;overflow:hidden}
.lt-split .lt-half.top{top:0}
.lt-split .lt-half.bot{bottom:0;pointer-events:auto}
.lt-split::after{content:"";position:absolute;z-index:1;left:0;right:0;top:calc(50% - 1px);height:2px;background:var(--lt-gap,var(--bg))}
#np .lt-split{--lt-gap:var(--np-bg)}
#sideCover .lt-split{--lt-gap:var(--side-bg)}
.lt-split .lt-av{z-index:2}
.lt-split .lt-half>.art{position:absolute!important;inset:auto!important;left:0!important;top:-50%!important;width:100%!important;height:200%!important;max-width:none!important;margin:0!important;border-radius:0!important;box-shadow:none!important;transform:none!important}
.lt-split .lt-half>.art>img,.lt-split .lt-half>.art>svg{position:absolute;inset:0;width:100%;height:100%;object-fit:cover}
.lt-split .lt-av{position:absolute;right:5cqw;width:13cqw;height:13cqw;min-width:18px;min-height:18px;font-size:max(9px,5.5cqw);box-shadow:0 0 0 max(2px,.6cqw) rgba(0,0,0,.4)}
.lt-split .lt-av.me{top:5cqw}
.lt-split .lt-av.host{bottom:5cqw}
.uprow.mashrow{cursor:default;gap:12px;align-items:center}
.uprow.mashrow .tx{flex:1;min-width:0}
.uprow.mashrow .lt-qpic{width:22px;height:22px;font-size:10px;margin-right:4px}
`;

    // macOS asks once, on the first Mash on one network; after a No only this switch helps.
    const SWITCH = "System Settings, Privacy & Security, Local Network, and turn on Banana.";
    // The error is the same without a connection, so no line says that macOS refused.
    const BLOCKED = "Banana can't reach the local network. Check your connection. If your Mac asks, press Allow. If not, open " + SWITCH;
    const reasons = {
        left: { host: "They left.", guest: "The host ended the Mash." },
        lost: "Lost the connection.",
        tooManyTries: "Too many wrong codes. Start again.",
        expired: "The code ran out. Start again.",
        notFound: "No Mash found. Check the code.",
        wrongCode: "That code didn't work.",
        portBusy: "Another Mash is open on this " + (mac ? "Mac." : "PC."),
        blocked: "Banana couldn't reach the local network. Check your connection. For local network access, open " + SWITCH,
        failed: "Couldn't start a Mash.",
    };
    const reasonText = (s) => {
        const said = reasons[s.reason];
        return typeof said === "object" ? said[s.role === "host" ? "host" : "guest"] : said || "The Mash ended.";
    };

    let nextId = 0x40000000;
    let status = { state: "off" };
    // Whether the host's status came yet: one sent while the page was still loading is dropped, and then the panel asks
    // again, or it would offer only this network. A Mac starts over the internet until then.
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

    // An open door with an arrow out of it: leaving a Mash, or ending it for the host.
    const DOOR = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M14 9V3H4v18h10v-6"/><path d="M4 3l6 2.5v16.5"/><path d="M13 12h8.5M18.5 9l3 3-3 3"/></svg>';
    const COPY = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>';
    // A list with a plus: add songs.
    const ADD_SONGS = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 6h12M3 12h12M3 18h8M18 15v6M15 18h6"/></svg>';
    // A person with a plus: invite more people.
    const INVITE = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="9" cy="8" r="3.5"/><path d="M2.5 20c.8-3.6 3.4-5.5 6.5-5.5s5.7 1.9 6.5 5.5"/><path d="M19 8v6M16 11h6"/></svg>';
    // Two sliders: the host's controls.
    const SLIDERS = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><path d="M4 7h9M17 7h3M4 17h3M11 17h9"/><circle cx="15" cy="7" r="2"/><circle cx="9" cy="17" r="2"/></svg>';
    const CHECK = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m5 12.5 4.5 4.5L19 7.5"/></svg>';
    // The host's controls are open, and the part to invite more people is open.
    let rulesOpen = false;
    let adding = false;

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
        if (status.state === "together" && Array.isArray(status.people) && status.people.length) {
            row.append(faces(status.people), ...buttons);
            return row;
        }
        const state = who();
        const line = el("span", "lt-who" + (state && state.on ? " on" : ""));
        line.insertAdjacentHTML("afterbegin", SMALL_ICON);
        line.append(el("span", "", state ? state.text : ""));
        row.append(line, ...buttons);
        return row;
    }

    // One person in the Mash: their picture, or the coloured initial.
    function personPic(p, cls) {
        const pic = el("span", "lt-pic " + colour(p.handle || p.name) + (cls ? " " + cls : ""), initial(p.name));
        pic.setAttribute("aria-hidden", "true");
        window.__bananaPic?.(pic, { handle: p.handle, name: p.name, pic: p.pic });
        return pic;
    }

    // Everybody in the Mash as small pictures, the host first; past five, four and a count.
    function faces(list) {
        const sorted = [...list].sort((a, b) => (b.host === true) - (a.host === true));
        const line = el("span", "lt-who on");
        const row = el("span", "lt-faces");
        row.setAttribute("aria-hidden", "true");
        const shown = sorted.length > 5 ? sorted.slice(0, 4) : sorted;
        for (const p of shown) row.append(personPic(p));
        if (sorted.length > shown.length) row.append(el("span", "lt-pic lt-plus", "+" + (sorted.length - shown.length)));
        // A host without a Banana account is just "Host".
        const names = sorted.map((p) => p.me ? (p.host ? "You (host)" : "You") : p.name + (p.host && !(p.name === "Host" && !p.handle) ? " (host)" : ""));
        line.title = names.join(", ");
        line.append(row, el("span", "lt-count", sorted.length === 1 ? "Just you" : sorted.length + " people"), el("span", "sr", ": " + names.join(", ")));
        return line;
    }

    function iconBtn(svg, name, onClick, expanded) {
        const node = el("button", "lt-ib");
        node.type = "button";
        node.innerHTML = svg;
        node.title = name;
        node.setAttribute("aria-label", name);
        if (expanded !== undefined) node.setAttribute("aria-expanded", String(expanded));
        node.addEventListener("click", onClick);
        return node;
    }

    // The code with a copy button right beside it, which copies exactly that code: the Mash's own, or the one for one more.
    function codeRow(code) {
        const row = el("div", "lt-coderow");
        const copy = iconBtn(COPY, "Copy code", async () => {
            try {
                await navigator.clipboard.writeText(code || "");
                copy.innerHTML = CHECK;
                copy.title = "Copied";
                copy.setAttribute("aria-label", "Copied");
                setTimeout(() => { copy.innerHTML = COPY; copy.title = "Copy code"; copy.setAttribute("aria-label", "Copy code"); }, 1500);
            } catch { /* the code stays on screen to read out */ }
        });
        copy.classList.add("lt-copy");
        row.append(el("div", "lt-code" + (code.length > 7 ? " long" : ""), code), copy);
        return row;
    }

    // The host's controls: "Guests can" add songs, invite people, each a row with the switch of the new Settings. On is the
    // rule "all" (every guest may), off is "host" (only the host). A click anywhere on the row flips it at once.
    function rulesMenu() {
        const now = status.rules || {};
        const box = el("div", "lt-rules");
        box.setAttribute("role", "group");
        box.setAttribute("aria-label", "Guests can");
        box.append(el("div", "mh", "Guests can"));
        const kit = M && M.kit;
        // Only the rules this side's Banana knows; a Mash core without one sends none for it. Inviting needs the internet.
        const shown = (key) => (now[key] === "host" || now[key] === "all") && (key !== "invite" || status.overInternet === true);
        for (const [key, head, face] of [["add", "Add songs", ADD_SONGS], ["invite", "Invite people", INVITE]].filter(([key]) => shown(key))) {
            if (!kit) break;
            const row = el("div", "lt-rule");
            row.innerHTML = face;
            row.append(el("span", "lt-rulename", head));
            row.insertAdjacentHTML("beforeend", kit.switchHtml("mash-" + key, { act: "mash-rule", data: { rule: key }, on: now[key] === "all", label: "Guests can " + head.toLowerCase() }));
            const sw = row.querySelector(".ksw");
            const flip = () => {
                const on = sw.getAttribute("aria-checked") !== "true";
                sw.setAttribute("aria-checked", String(on));
                const next = { do: "rules" };
                for (const k of ["add", "invite"]) if (now[k] === "host" || now[k] === "all") next[k] = k === key ? (on ? "all" : "host") : now[k];
                now[key] = next[key];
                send(next);
            };
            sw.addEventListener("click", (e) => { e.stopPropagation(); flip(); });
            row.addEventListener("click", flip);
            box.append(row);
        }
        return box;
    }

    // "Get a code" waits this long. The host's Banana gives the server at most 10 seconds to connect and 10 to answer, and
    // nobody is told when it gives up.
    const CODE_WAIT_MS = 20000;
    const NO_CODE = "No code came. Try again";
    let codeTimer = 0;
    let noCode = false;
    function askCode() {
        clearTimeout(codeTimer);
        noCode = false;
        codeTimer = setTimeout(() => {
            codeTimer = 0;
            // The host stopped guests from inviting meanwhile: there is no button to try again.
            if (!status.can || !status.can.invite) return;
            noCode = true;
            draw(false);
            say(NO_CODE);
        }, CODE_WAIT_MS);
        send({ do: "more" });
        draw(true);
    }
    // The code is here, or the Mash is over. A code that comes late shows like any other.
    function codeSettled() {
        clearTimeout(codeTimer);
        codeTimer = 0;
        noCode = false;
    }

    // More people while the Mash runs: a code for one more, and friends online to invite.
    function morePart() {
        const box = el("div", "lt-more");
        if (status.more) {
            box.append(el("div", "mh", "Code for one more"), codeRow(status.more));
        } else if (codeTimer) {
            box.append(el("p", "lt-line", "Getting a code…"));
        } else {
            if (noCode) box.append(el("p", "lt-line lt-warn", NO_CODE));
            box.append(btn("Get a code", "ghost wide", askCode));
        }
        box.append(...friendsPart());
        return box;
    }

    // A module of the page. Its whole address: on a Mac this script has none of its own that a path could start from.
    const page = (path) => import(origin + path);
    // Banana's own modules, for the cover, the toast and the zoom. Loaded once, when first needed.
    const load = () => mods || (mods = Promise.all([
        page("/js/state.js"), page("/js/player/cover.js"), page("/js/ui/toast.js"), page("/js/shellZoom.js"), page("/js/ui/art.js"), page("/js/logic/color.js"),
        page("/js/player/mashQueue.js"), page("/js/player/nowplaying.js"),
        page("/js/views/settingsKit.js"),
    ]).then(([state, cover, toast, zoom, art, color, mq, np, kit]) => (M = { state, cover, toast, zoom, art, color, mq, np, kit })));
    let M = null;
    // The page hears of Apple Music only from an app that has it. A Mac app without the helper hides it, Settings included.
    // Only a Mac asks: on Windows Settings always has its row.
    let apple = null;
    const askApple = async () => { if (mac && !apple) apple = await page("/js/apple.js").catch(() => null); };

    function send(payload) {
        const id = nextId;
        nextId = nextId >= 0x7fffffff ? 0x40000000 : nextId + 1;
        window.ipc.postMessage(JSON.stringify({ v: 1, id, sender: "ui", op: "listenTogether", payload }));
    }

    // Only the account script's build takes these; without it the page would say that Banana could not do that.
    function sendAccount(payload) {
        if (!window.__bananaAccount) return;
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
            window.__bananaPic?.(pic, f);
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
        window.__bananaPic?.(pic, invite);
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
        // This side's own copy may be tagged a little differently ("neon coast", "Song (feat. X)", an accent after its letter).
        const fold = (t) => String(t || "").normalize("NFC").toLowerCase().replace(/[^\p{L}\p{N}]+/gu, " ").trim();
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

    // The cover of the song heard with the host, kept for when the guest plays another one: the page shows only its own song then.
    let hostCover = null;
    const hostKey = (s) => String(s.title || "") + "\u0000" + String(s.artist || "");
    function keepCover() {
        const cur = M && M.state.curSong();
        if (!cur || status.state !== "together" || status.role === "host" || status.own === true || status.missing || !status.title) return;
        const fold = (t) => String(t || "").normalize("NFC").toLowerCase().replace(/[^\p{L}\p{N}]+/gu, " ").trim();
        // "Love Story" is not the host's "Love": the artist has to match as well.
        const same = (a, b) => !!a && !!b && (a.startsWith(b) || b.startsWith(a));
        if (same(fold(cur.title), fold(status.title)) && same(fold(M.state.artistName(cur)), fold(status.artist))) hostCover = { key: hostKey(status), src: M.art.songCover(cur.id) };
    }
    // What `artHtml` draws for the host's song: this side's file, else the cover kept above, else Banana's drawn one.
    function hostArt(m) {
        const hs = status.hostSong || {};
        const drawn = { cover: m.color.fallbackCover(hostKey(hs)) };
        const src = typeof hs.id === "string" ? m.art.songCover(hs.id) : null;
        if (src && (src.art || src.token)) return src;
        return hostCover && hostCover.key === hostKey(hs) ? hostCover.src : drawn;
    }

    // The host's song, while the guest plays one of their own: its cover, title and artist, and Sync, which goes back to it.
    function hostRow(m) {
        const hs = status.hostSong || {};
        const row = el("div", "uprow lt-hostrow");
        row.insertAdjacentHTML("afterbegin", m ? m.art.artHtml(hostArt(m)) : '<span class="art"></span>');
        const tx = el("span", "tx");
        tx.append(el("span", "tl db", hs.title || ""), el("span", "ar ellipsis db", hs.artist || ""));
        row.append(tx, btn("Sync", "primary lt-sync", () => send({ do: "sync" })));
        return row;
    }

    function content(m) {
        const host = status.role === "host";
        const parts = [];
        switch (status.state) {
            case "waiting": {
                // Over the internet the code comes once Banana's server gave the room.
                if (!status.code) {
                    parts.push(el("div", "mh", "Your code"), el("p", "lt-line", "Getting a code…"), ...friendsPart(), foot([iconBtn(DOOR, "End", () => send({ do: "leave" }))]));
                    break;
                }
                parts.push(el("div", "mh", "Your code"), codeRow(status.code));
                if (status.blocked) parts.push(el("p", "lt-line lt-warn", BLOCKED));
                if (typeof status.left === "number") parts.push(el("p", "lt-line lt-warn", `Wrong code tried. ${status.left} left.`));
                parts.push(...friendsPart(), foot([iconBtn(DOOR, "End", () => send({ do: "leave" }))]));
                break;
            }
            case "joining":
                parts.push(el("div", "mh", "Mash"));
                if (status.blocked) parts.push(el("p", "lt-line lt-warn", BLOCKED));
                parts.push(foot([btn("Cancel", "ghost", () => send({ do: "leave" }))]));
                break;
            case "together": {
                const can = status.can || {};
                const own = !host && status.own === true;
                parts.push(el("div", "mh", host ? "You're the host" : own ? "Playing your own song" : "Following the host"));
                if (status.title) parts.push(songRow(m));
                if (status.missing) parts.push(el("p", "lt-line lt-warn", missingText(host)));
                else if (status.untitled) parts.push(el("p", "lt-line lt-warn", "This song has no title of its own, so it isn't shared"));
                // The guest hears the same when the host plays nothing and when the host's song can't be shared.
                else if (status.unshared) parts.push(el("p", "lt-line lt-warn", host ? "This song can't be shared yet" : "The host has no song to share right now"));
                if (own && status.hostSong) parts.push(hostRow(m));
                if (adding && can.invite) parts.push(morePart());
                const buttons = [];
                if (can.invite) buttons.push(iconBtn(INVITE, "Add people", () => { adding = !adding; rulesOpen = false; draw(true); }, adding));
                const rules = status.rules || {};
                if (host && ["add", "invite"].some((k) => rules[k] === "host" || rules[k] === "all")) buttons.push(iconBtn(SLIDERS, "Host controls", () => { rulesOpen = !rulesOpen; draw(true).then(() => rulesOpen && panel.querySelector('.lt-rules .ksw')?.focus()); }, rulesOpen));
                buttons.push(iconBtn(DOOR, host ? "End" : "Leave", () => send({ do: "leave" })));
                if (host && rulesOpen) parts.push(rulesMenu());
                parts.push(foot(buttons));
                break;
            }
            default: {
                parts.push(el("div", "mh", "Mash"));
                parts.push(el("p", "lt-line lt-what", "Listen to the same songs with a friend"));
                if (status.state === "ended") parts.push(el("p", "lt-line lt-warn", reasonText(status)));
                // Over the internet when this build can, through Banana's server; this network stays one click away.
                if (mac && !heard) parts.push(btn("Start a Mash", "primary wide", () => send({ do: "host", over: "internet" })));
                else if (status.internet) {
                    parts.push(btn("Start a Mash", "primary wide", () => send({ do: "host", over: "internet" })),
                        btn("On this network only", "ghost wide", () => send({ do: "host" })));
                } else parts.push(btn("Start a Mash", "primary wide", () => send({ do: "host" })));
                // Before macOS asks, which it does for a Mash on this network, started here or joined with its code.
                if (mac) parts.push(el("p", "lt-line lt-ask", "If your Mac asks about the local network, press Allow."));
                parts.push(...friendsPart(), el("div", "lt-or"), joinForm());
            }
        }
        return parts;
    }

    // Why one side can't play the song. The host only hears that the guest can't; the guest reads why, so they can fix it.
    function missingText(host) {
        if (host) return "Your friend can't play this song";
        const name = {spotify: "Spotify", soundcloud: "SoundCloud", apple: "Apple Music"}[status.service] || null;
        const settings = status.why === "noService" || status.why === "signedOut";
        if (settings && mac && status.service === "apple" && !apple?.appleOn()) return "This copy of Banana doesn't have Apple Music";
        if (name && status.why === "noService") return "Turn on " + name + " in Settings. It starts with the next song";
        if (name && status.why === "signedOut") return "Sign in to " + name + " in Settings, then join again";
        if (name && status.why === "notHere") return "This song can't play here";
        if (name && status.why === "tooMany") return "The host is changing songs quickly. Banana waits a moment";
        if (name && status.why === "slowDown") return name + " asked Banana to slow down. Banana tries again later";
        if (name && status.why === "failed") return "Couldn't load this song";
        if (status.why === "noRecording") return "Couldn't find this version on your services";
        return "You don't have this song";
    }

    // The panel's only text field. A typed code lives nowhere else, and goes when a Mash starts or the panel closes.
    const codeField = () => panel && panel.querySelector("input");
    function dropCode() {
        const field = codeField();
        if (field) field.value = "";
    }

    // What the panel shows; it is drawn again only when this changes, so a typed code and the focus stay put.
    // Where Apple Music stands counts only beside a missing song, the one line that reads it.
    const drawKey = (m) => JSON.stringify([status.state, status.role, status.code, status.left, status.title, status.artist, status.internet,
        status.missing, status.why, status.service, status.missing && !!apple?.appleOn(), status.unshared, status.untitled, status.reason, status.blocked, mac && heard, status.connected,
        status.own, status.hostSong, status.people, status.rules, status.can, status.more, rulesOpen, adding, codeTimer > 0, noCode,
        // The song is drawn only in a running session; elsewhere a song change must not redraw the code field.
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
        const [m] = await Promise.all([load().catch(() => null), askApple()]);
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
        // A code in the field goes over to the new one, unless a link just brought another.
        const field = codeField();
        const code = field ? field.value : "";
        const caret = code && document.activeElement === field ? [field.selectionStart, field.selectionEnd, field.selectionDirection] : null;
        const nameOf = (b) => b.getAttribute("aria-label") || b.dataset.rule || (code && b.textContent) || null;
        const was = focusedInside ? nameOf(document.activeElement) : null;
        panel.replaceChildren(...content(m));
        const fresh = codeField();
        const kept = !!code && !!fresh && !fresh.dataset.offered;
        if (kept) fresh.value = code;
        syncSplit();
        place(m);
        // Focus goes into the panel: the panel itself after a link filled the code, so a key meant for the page can't press
        // Join; else where it was; else the code field when there is one, else the panel (Tab reaches its buttons). Beside a
        // kept code it is the panel too, unless the field had the focus.
        const filled = panel.querySelector('input[data-offered="1"]');
        const again = was && [...panel.querySelectorAll("button")].find((b) => nameOf(b) === was);
        if (filled) panel.focus();
        else if (kept && caret) {
            fresh.focus();
            fresh.setSelectionRange(...caret);
        } else if (again) again.focus();
        else if (focusedInside || force) ((!kept && fresh) || panel).focus();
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
        dropCode();
        drawn = "";
        rulesOpen = false;
        adding = false;
        noCode = false;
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
        } else if (status.blocked && !before.blocked) {
            text = BLOCKED;
        } else if (status.state === "ended" && before.state !== "ended" && ["left", "lost", "tooManyTries", "expired", "blocked"].includes(status.reason)) {
            text = reasonText(status);
        }
        if (text) say(text);
    }

    // Banana's toast while the panel is closed, a polite announcement while it is open.
    async function say(text) {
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

    // The guest's Up next shows the host's queue during a Mash, and its own again after.
    let queueKey = "null";
    async function mashView() {
        const m = await load().catch(() => null);
        if (!m) return;
        const guest = status.state === "together" && status.role !== "host";
        const list = guest && Array.isArray(status.queue) ? status.queue : null;
        const key = JSON.stringify([list, list && status.people]);
        if (key !== queueKey) {
            queueKey = key;
            m.mq.setMashQueue(list, status.people);
            m.np.onPlayerChange();
        }
        syncSplit();
    }

    // The big covers (Now playing, the sidebar and full screen) while a guest plays a song of their own: split in two.
    // The player bar and the mini player keep the guest's own cover, too small for two halves.
    let splitQueued = false;
    function syncSplit() {
        const m = M;
        const cur = m && m.state.curSong();
        const on = !!(m && cur && status.state === "together" && status.role !== "host" && status.own === true && status.hostSong);
        const targets = on ? [...document.querySelectorAll("#np .bigart:not(.coverfold):not(.song-ghost):not(.blank), #sideCover .art:not(.song-ghost), .fsart:not(.blank)")].filter((t) => !t.closest(".lt-split")) : [];
        for (const old of document.querySelectorAll(".lt-split")) {
            if (!targets.includes(old.parentElement)) { old.parentElement?.classList.remove("lt-splitbox"); old.remove(); }
        }
        if (!on) return;
        const people = Array.isArray(status.people) ? status.people : [];
        const me = people.find((p) => p.me) || { id: "me", name: "You" };
        const host = people.find((p) => p.host) || { id: "host", name: "Host" };
        const hs = status.hostSong;
        const theirs = hostArt(m);
        const key = JSON.stringify([cur.id, hs, theirs, me, host]);
        for (const t of targets) {
            const had = t.querySelector(":scope > .lt-split");
            if (had && had.dataset.key === key) continue;
            had?.remove();
            const split = el("span", "lt-split");
            split.setAttribute("aria-hidden", "true");
            split.dataset.key = key;
            const top = el("span", "lt-half top"), bot = el("span", "lt-half bot");
            bot.title = [hs.title, hs.artist].filter(Boolean).join(" \u00b7 ");
            top.innerHTML = m.art.artHtml(m.art.songCover(cur.id), "", { tint: false });
            bot.innerHTML = m.art.artHtml(theirs, "", { tint: false });
            split.append(top, bot, personPic(me, "lt-av me"), personPic(host, "lt-av host"));
            t.classList.add("lt-splitbox");
            t.append(split);
        }
    }
    // The covers are drawn again by the page at any time; the split goes back on the next frame.
    function queueSplit() {
        if (splitQueued) return;
        splitQueued = true;
        requestAnimationFrame(() => { splitQueued = false; syncSplit(); });
    }

    Object.defineProperty(window, "__bananaListen", {
        configurable: false,
        writable: false,
        value(next) {
            if (next && typeof next === "object" && typeof next.state === "string") {
                before = status;
                status = next;
                keepCover();
                heard = true;
                // Joining, or in a Mash: the typed code is used, even when this ends before the panel is drawn again.
                if (status.state !== "off" && status.state !== "ended") dropCode();
                if (status.more || status.state !== "together") codeSettled();
                const offer = next.offer;
                if (offer && typeof offer.n === "number" && offer.n !== lastOffer && typeof offer.code === "string" && /^[2-9A-HJ-NP-Z]{5}-[2-9A-HJ-NP-Z]{6}$/.test(offer.code)) {
                    lastOffer = offer.n;
                    offered = offer.code;
                    // Under the mini player or a dialog the code waits in the field for the next time the panel opens.
                    if (isOpen()) draw(true); else if (!covered()) open();
                } else draw(false);
                notify();
                // What became of the songs this guest added, for the page to say.
                if (next.added && (!before || !before.added || before.added.n !== next.added.n)) {
                    window.dispatchEvent(new CustomEvent("banana-mash-added", { detail: next.added }));
                }
                if (status.state !== "together") { rulesOpen = false; adding = false; }
                mashView();
                // Home's own reads of Spotify step back while the songs of someone else's session are looked up.
                const following = next.state === "together" && next.role !== "host";
                page("/js/addons.js").then((m) => m.followSession(following)).catch(() => {});
            }
        },
    });

    // One press adds at most this many songs, as many as a host takes from one guest in a minute (ADDS_PER_GUEST in listen.rs).
    // The others are only counted, so that the answer can say how many went in.
    const ADD_MOST = 10;
    function addSongs(songs) {
        const now = songs.slice(0, ADD_MOST), left = songs.length - now.length;
        now.forEach(({ local, ...song }, i) => send({ do: "add", song, ...(local ? { local } : {}), ...(i < now.length - 1 ? { follows: true } : left ? { left } : {}) }));
    }

    // The page's Add to queue asks this whether it is a guest in a Mash and may add, and hands it the songs.
    Object.defineProperty(window, "__bananaMash", {
        configurable: false,
        writable: false,
        value: Object.freeze({ status: () => status, add: addSongs }),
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
        // First in the row, before the volume. Full screen stays last.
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
                if (rulesOpen) {
                    rulesOpen = false;
                    draw(true).then(() => panel.querySelector('[aria-label="Host controls"]')?.focus());
                } else close(true);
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
        setInterval(() => { keepCover(); if (isOpen() && status.state === "together") draw(false); }, 1000);
        // The bar is drawn by the page after load and may be drawn again; the button goes back each time.
        new MutationObserver((records) => {
            seat();
            if (status.own === true || document.querySelector(".lt-split")) {
                if (records.some((r) => !(r.target instanceof Element && r.target.closest(".lt-split")))) queueSplit();
            }
        }).observe(document.body, { childList: true, subtree: true });
        seat();
        send({ do: "status" });
        setTimeout(() => { if (!heard) send({ do: "status" }); }, 2000);
    }

    if (document.readyState === "loading") {
        document.addEventListener("DOMContentLoaded", mount, { once: true });
    } else {
        mount();
    }
})
