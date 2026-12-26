// Runs in the page itself: hands a copy of the listings the site loads to page.js. It never asks the site for anything, and it
// leaves out who sells an item and the keys for writing to them.
(() => {
  const listings = (url) => /\/api\/trade2\/fetch\//.test(url || "");
  const give = (r) => {
    const items = (Array.isArray(r?.result) ? r.result : []).filter((x) => x?.id && x.item).map((x) => ({ id: x.id, item: x.item, price: x.listing?.price ?? null }));
    if (items.length) window.postMessage({ poe2Assistant: "items", items }, location.origin);
  };

  const fetch_ = window.fetch;
  window.fetch = function (...args) {
    const answer = fetch_.apply(this, args);
    answer.then((r) => listings(r.url) && r.ok && r.clone().json().then(give)).catch(() => {});
    return answer;
  };

  const open_ = XMLHttpRequest.prototype.open;
  XMLHttpRequest.prototype.open = function (...args) {
    this.addEventListener("load", () => {
      try {
        if (!listings(this.responseURL) || this.status !== 200) return;
        if (this.responseType === "json") give(this.response);
        else if (this.responseType === "" || this.responseType === "text") give(JSON.parse(this.responseText));
      } catch {}
    });
    return open_.apply(this, args);
  };
})();
