// Listen together: the small panel of builds with the `listen-together` feature. Injected next to the bridge, so normal
// builds carry none of it. It sends `listenTogether` frames and draws what `window.__bananaListen` hears.
(() => {
    "use strict";

    if (location.origin !== "https://banana.localhost" || window.top !== window) {
        return;
    }

    const css = `
.lt-open{position:fixed;right:20px;bottom:calc(var(--bar,88px) + 16px);z-index:60;display:flex;align-items:center;gap:8px;
  padding:8px 14px;border-radius:999px;border:1px solid var(--chip-line);background:var(--s4);color:var(--text);
  font:600 13px var(--ui);cursor:pointer;box-shadow:var(--shadow)}
.lt-open:hover{background:var(--s5)}
.lt-open:focus-visible,.lt-card button:focus-visible,.lt-card input:focus-visible{outline:2px solid var(--ring);outline-offset:2px}
.lt-dot{width:8px;height:8px;border-radius:50%;background:var(--accent);display:none}
.lt-open.on .lt-dot{display:block}
.lt-card{position:fixed;right:20px;bottom:calc(var(--bar,88px) + 64px);z-index:61;width:280px;padding:16px;border-radius:14px;
  border:1px solid var(--b2);background:var(--s3);color:var(--text);font:13px/1.45 var(--ui);box-shadow:var(--shadow)}
.lt-card[hidden]{display:none}
.lt-card h2{margin:0 0 10px;font:700 15px var(--display)}
.lt-card p{margin:0 0 10px;color:var(--text2)}
.lt-card .lt-code{font:700 28px var(--display);letter-spacing:.08em;color:var(--accent-text);margin:4px 0 8px;user-select:all}
.lt-card .lt-song{color:var(--text);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.lt-card .lt-warn{color:var(--accent-text)}
.lt-row{display:flex;gap:8px}
.lt-card input{flex:1;min-width:0;padding:8px 10px;border-radius:8px;border:1px solid var(--field-line);background:var(--field);
  color:var(--text);font:600 14px var(--ui);text-transform:uppercase;letter-spacing:.06em}
.lt-card input::placeholder{color:var(--placeholder);text-transform:none;letter-spacing:0}
.lt-card button{padding:8px 14px;border-radius:8px;border:1px solid var(--chip-line);background:var(--chip-bg);color:var(--text);
  font:600 13px var(--ui);cursor:pointer}
.lt-card button.lt-main{background:var(--accent);border-color:var(--accent);color:var(--on-accent)}
.lt-sep{height:1px;background:var(--b2);margin:14px 0}
@media (prefers-reduced-motion:no-preference){.lt-open,.lt-card button{transition:background var(--t-fast,.14s)}}
`;

    const reasons = {
        left: { host: "They left.", guest: "The host ended the session." },
        lost: "Lost the connection.",
        tooManyTries: "Too many wrong codes. Start again.",
        expired: "The code ran out. Start again.",
        notFound: "No session found on this network.",
        wrongCode: "That code didn't work.",
        portBusy: "Another session is open on this PC.",
        failed: "Couldn't open a session.",
    };

    let nextId = 0x40000000;
    let status = { state: "off" };
    let open = false;
    let button;
    let card;

    function send(payload) {
        const id = nextId;
        nextId = nextId >= 0x7fffffff ? 0x40000000 : nextId + 1;
        window.ipc.postMessage(JSON.stringify({ v: 1, id, sender: "ui", op: "listenTogether", payload }));
    }

    function el(tag, className, text) {
        const node = document.createElement(tag);
        if (className) {
            node.className = className;
        }
        if (text !== undefined) {
            node.textContent = text;
        }
        return node;
    }

    function action(label, payload, main) {
        const node = el("button", main ? "lt-main" : "", label);
        node.type = "button";
        node.addEventListener("click", () => send(payload));
        return node;
    }

    function render() {
        if (!card) {
            return;
        }
        button.classList.toggle("on", status.state === "waiting" || status.state === "together");
        button.setAttribute("aria-expanded", String(open));
        card.hidden = !open;
        card.replaceChildren(el("h2", "", status.state === "together" ? "Listening together" : "Listen together"));
        const host = status.role === "host";
        switch (status.state) {
            case "waiting":
                card.append(el("div", "lt-code", status.code || ""), el("p", "", "Waiting for someone to join"));
                if (typeof status.left === "number") {
                    card.append(el("p", "lt-warn", `Wrong code tried. ${status.left} left.`));
                }
                card.append(action("End", { do: "leave" }));
                break;
            case "joining":
                card.append(el("p", "", "Joining…"), action("Cancel", { do: "leave" }));
                break;
            case "together":
                if (status.title) {
                    card.append(el("p", "lt-song", status.artist ? `${status.title} · ${status.artist}` : status.title));
                }
                if (status.missing) {
                    card.append(el("p", "lt-warn", host ? "They don't have this song" : "You don't have this song"));
                } else if (status.unshared) {
                    card.append(el("p", "lt-warn", "This song can't be shared yet"));
                }
                card.append(action(host ? "End" : "Leave", { do: "leave" }));
                break;
            case "ended": {
                const said = reasons[status.reason];
                const text = typeof said === "object" ? said[host ? "host" : "guest"] : said;
                card.append(el("p", "", text || "The session ended."), action("OK", { do: "leave" }));
                break;
            }
            default: {
                const form = el("form", "lt-row");
                const input = el("input");
                input.placeholder = "Code";
                input.maxLength = 7;
                input.autocomplete = "off";
                input.spellcheck = false;
                input.setAttribute("aria-label", "Code");
                const join = el("button", "", "Join");
                join.type = "submit";
                form.append(input, join);
                form.addEventListener("submit", (event) => {
                    event.preventDefault();
                    if (input.value.trim()) {
                        send({ do: "join", code: input.value });
                    }
                });
                card.append(action("Start a session", { do: "host" }, true), el("div", "lt-sep"), form);
            }
        }
    }

    Object.defineProperty(window, "__bananaListen", {
        configurable: false,
        writable: false,
        value(next) {
            if (next && typeof next === "object" && typeof next.state === "string") {
                status = next;
                render();
            }
        },
    });

    function mount() {
        const sheet = new CSSStyleSheet();
        sheet.replaceSync(css);
        document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
        button = el("button", "lt-open");
        button.type = "button";
        button.setAttribute("aria-haspopup", "dialog");
        button.append(el("span", "lt-dot"), el("span", "", "Listen together"));
        button.addEventListener("click", () => {
            open = !open;
            render();
        });
        card = el("section", "lt-card");
        card.setAttribute("role", "dialog");
        card.setAttribute("aria-label", "Listen together");
        document.body.append(button, card);
        render();
        send({ do: "status" });
    }

    if (document.readyState === "loading") {
        document.addEventListener("DOMContentLoaded", mount, { once: true });
    } else {
        mount();
    }
})();
