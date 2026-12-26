// Asks the PoE2 Assistant app, which runs on this PC. Nothing is sent anywhere else.
const PORTS = [49187, 49188, 49189]; // the same as in rust/src/tradepage.rs
const VERSION = chrome.runtime.getManifest().version;
let port = null;

async function ask(path, body) {
  for (const p of port ? [port, ...PORTS.filter((p) => p !== port)] : PORTS) {
    try {
      const r = await fetch(`http://127.0.0.1:${p}/${path}`, { method: "POST", headers: { "X-PoE2-Assistant": VERSION }, body: JSON.stringify(body ?? {}), signal: AbortSignal.timeout(25000) });
      const answer = r.ok ? await r.json() : null;
      if (answer?.app) {
        port = p;
        return answer;
      }
    } catch (e) {
      // (it's there, but takes long: another port wouldn't help)
      if (e.name === "TimeoutError") return { state: "busy" };
    }
  }
  port = null;
  return { state: "off" };
}

// The app keeps this folder up to date. When it holds a newer version, start that one (once: it could be another folder).
async function renew(version) {
  if (!version || version === VERSION) return;
  const { tried } = await chrome.storage.local.get("tried");
  if (tried === version) return;
  await chrome.storage.local.set({ tried: version });
  chrome.runtime.reload();
}

chrome.runtime.onMessage.addListener((m, from, send) => {
  if (from.id !== chrome.runtime.id || !["hello", "item"].includes(m?.path)) return;
  ask(m.path, m.body).then((a) => {
    send(a);
    if (m.path === "hello") renew(a.extension);
  });
  return true;
});
