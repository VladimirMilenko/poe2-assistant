// Shows under every listing's price what the item would do for your character, and in a corner how many are worth a look.
(() => {
  const ROW = ".resultset .row[data-id]";
  const seen = new Map(); // listing → its item and price, as the site loaded them
  const answers = new Map(); // listing → the app's answer
  let made = null; // the character the answers are for
  let app = { state: "asking" };
  let asking = false;
  let closed = false;
  let later = 0;

  addEventListener("message", (e) => {
    if (e.source !== window || e.data?.poe2Assistant !== "items") return;
    for (const x of e.data.items) seen.set(x.id, x);
    while (seen.size > 600) seen.delete(seen.keys().next().value);
    soon();
  });

  // ───────── asking the app ─────────
  async function ask(path, body) {
    try {
      return await chrome.runtime.sendMessage({ path, body });
    } catch {
      // the extension was updated or removed while this page was open
      return { state: chrome.runtime?.id ? "off" : "gone" };
    }
  }
  const rows = () => [...document.querySelectorAll(ROW)];
  // what's on screen first
  function next() {
    const open = rows().filter((r) => seen.has(r.dataset.id) && !answers.has(r.dataset.id));
    const near = (r) => {
      const b = r.getBoundingClientRect();
      return b.bottom > 0 && b.top < innerHeight;
    };
    return open.find(near) ?? open[0];
  }
  function take(a) {
    if (!a || a.state === "busy") return;
    app = a;
    // new gear, a level, another build: what was said before no longer holds
    if (a.made && a.made !== made) {
      if (made) answers.clear();
      made = a.made;
    }
  }
  async function work() {
    if (asking || document.hidden || app.state === "gone" || !next()) return;
    asking = true;
    clearTimeout(later);
    try {
      if (app.state !== "ready") take(await ask("hello"));
      for (let row; app.state === "ready" && !document.hidden && (row = next()); ) {
        const id = row.dataset.id;
        const a = await ask("item", seen.get(id));
        take(a);
        if (a?.answer) answers.set(id, a.answer);
        else if (app.state === "ready") break; // busy: again in a moment
        draw();
      }
    } finally {
      asking = false;
    }
    draw();
    if (next() && app.state !== "gone") later = setTimeout(work, app.state === "off" ? 10000 : 4000);
  }
  // back from the game or the app: is it still the same character?
  document.addEventListener("visibilitychange", async () => {
    if (document.hidden || asking || !rows().length) return;
    take(await ask("hello"));
    draw();
    work();
  });

  // ───────── drawing ─────────
  const CSS = `
    :host { all: initial; }
    * { box-sizing: border-box; margin: 0; }
    div, p, button { font: 13px/18px "Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif; color: #b9b2a6; overflow-wrap: anywhere; text-align: left; }
    .card { background: #16130f; border: 1px solid #2f2920; border-left: 3px solid #5b5449; border-radius: 8px; padding: 8px 12px; }
    .up { border-left-color: #79cf8b; } .later { border-left-color: #f09a5c; }
    .top { display: flex; flex-wrap: wrap; align-items: baseline; gap: 0 8px; }
    .head { font-size: 15px; line-height: 20px; font-weight: 600; color: #f1ebdf; }
    .up .head { color: #79cf8b; } .later .head { color: #f09a5c; }
    .best { color: #e9cb93; font-weight: 600; }
    .good { color: #79cf8b; } .bad { color: #f07167; }
    .changes { display: flex; flex-wrap: wrap; gap: 0 12px; }
    .corner { position: fixed; left: 16px; bottom: 16px; z-index: 9999; max-width: min(380px, calc(100vw - 32px)); display: flex; align-items: center; gap: 12px; background: #16130f; border: 1px solid #3a3226; border-radius: 12px; padding: 8px 8px 8px 16px; box-shadow: 0 8px 24px #0008; }
    .corner p { flex: 1; color: #f1ebdf; }
    button { flex: none; cursor: pointer; border: 0; border-radius: 8px; padding: 6px 12px; background: #2b251c; color: #f1ebdf; }
    button:hover { background: #3a3226; } button:focus-visible { outline: 2px solid #e9cb93; }
    .x { background: none; padding: 6px 10px; }`;
  const el = (tag, cls, text) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    return e;
  };
  // our own corner of the page: the site's styles stay out, and ours stay in
  function host(name) {
    const h = document.createElement(name);
    const root = h.attachShadow({ mode: "open" });
    root.append(el("style", "", CSS));
    h.show = (what, content) => {
      if (h.what === what) return;
      h.what = what;
      root.replaceChildren(root.firstChild, ...content());
    };
    return h;
  }

  function card(a, best) {
    const d = el("div", `card ${a.tone}`);
    const top = el("div", "top");
    top.append(el("div", "head", a.head));
    if (best) top.append(el("div", "best", "Best buy here"));
    d.append(top);
    if (a.good.length + a.bad.length) {
      const c = el("div", "changes");
      c.append(...a.good.map((t) => el("div", "good", t)), ...a.bad.map((t) => el("div", "bad", t)));
      d.append(c);
    }
    d.append(...a.notes.map((t) => el("p", "", t)));
    return d;
  }

  const drawn = new WeakMap(); // row → our card in it
  function draw() {
    const all = rows();
    const of = (r) => answers.get(r.dataset.id);
    // only with something to choose from, and prices that can be compared
    const ups = all.filter((r) => of(r)?.tone === "up");
    const best = ups.filter((r) => of(r).worth != null).sort((x, y) => of(y).worth - of(x).worth)[0];
    for (const r of all) {
      const a = of(r);
      let h = drawn.get(r);
      if (!a?.head) {
        h?.remove();
        continue;
      }
      if (!h) {
        h = host("poe2-assistant-item");
        h.style.cssText = "display:block;clear:both;margin:8px 0;";
        drawn.set(r, h);
      }
      const crown = r === best && ups.length > 1;
      h.show(`${made} ${r.dataset.id} ${crown}`, () => [card(a, crown)]);
      const place = r.querySelector(".right .details") ?? r.querySelector(".right") ?? r;
      if (h.parentNode !== place) place.append(h);
    }
    corner(all, ups);
  }

  let pill = null;
  function corner(all, ups) {
    const waiting = all.filter((r) => seen.has(r.dataset.id) && !answers.has(r.dataset.id)).length;
    const told = all.filter((r) => answers.get(r.dataset.id)?.head).length;
    const n = (k, w) => `${k} ${w}${k === 1 ? "" : "s"}`;
    let text = null;
    let act = null;
    if (!all.length || app.state === "asking") text = null;
    else if (app.state === "gone") [text, act] = ["PoE2 Assistant's extension was updated. Load this page again to use it.", ["Reload", () => location.reload()]];
    else if (app.state === "off") text = "PoE2 Assistant isn't answering. Start the app, and turn on “On the trade site” in its Setup.";
    else if (app.state !== "ready") text = app.text;
    else if (waiting) text = `Trying them on: ${waiting} to go`;
    else if (ups.length) [text, act] = [`${n(ups.length, "upgrade")} among these ${told}${app.who ? ` for your ${app.who}` : ""}`, ["Show the best", toBest]];
    else if (told) text = `No upgrades among these ${told}${app.who ? ` for your ${app.who}` : ""}`;
    if (!text || closed) {
      pill?.remove();
      return;
    }
    pill ??= host("poe2-assistant-corner");
    pill.show(text, () => {
      const d = el("div", "corner");
      d.setAttribute("role", "status");
      d.append(el("p", "", text));
      if (act) {
        const b = el("button", "", act[0]);
        b.onclick = act[1];
        d.append(b);
      }
      const x = el("button", "x", "✕");
      x.title = "Hide";
      x.onclick = () => {
        closed = true;
        draw();
      };
      d.append(x);
      return [d];
    });
    if (!pill.isConnected) document.body.append(pill);
  }
  // (worked out when it's pressed: the list may have been sorted anew since)
  function toBest() {
    const w = (r) => answers.get(r.dataset.id)?.worth ?? -1;
    const best = rows().filter((r) => answers.get(r.dataset.id)?.tone === "up").sort((x, y) => w(y) - w(x))[0];
    best?.scrollIntoView({ behavior: "smooth", block: "center" });
  }

  let timer = 0;
  function soon() {
    if (timer) return;
    timer = setTimeout(() => {
      timer = 0;
      if (!document.body) return;
      draw();
      work();
    }, 120);
  }
  new MutationObserver(soon).observe(document, { childList: true, subtree: true, attributes: true, attributeFilter: ["data-id"] });
})();
