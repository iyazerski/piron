import { showSignIn } from "../navigation.js";

export const net = { online: true, listeners: new Set() };
function setOnline(online) {
  if (net.online === online) return;
  net.online = online;
  net.listeners.forEach(fn => fn(online));
}

class ApiError extends Error {}

// Bound stalled connections even when the relay cannot deliver its own timeout.
const REQUEST_TIMEOUT = 40000;

// Delivery is unknown after a network or relay failure, unlike a computer's explicit refusal.
class LostError extends Error {}

export async function post(path, body = {}) {
  let res;
  try {
    res = await fetch(path, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body), signal: AbortSignal.timeout(REQUEST_TIMEOUT) });
  } catch {
    setOnline(false);
    throw new LostError("Can't reach the relay");
  }
  setOnline(true);
  const data = await res.json().catch(() => null);
  if (res.status === 401 && !path.startsWith("/auth/")) { showSignIn(); throw new ApiError("Sign in first"); }
  // A proxy in front of the relay answers these without a body, e.g. while the relay restarts.
  if (!res.ok && data?.error == null && [502, 503, 504].includes(res.status)) throw new LostError("Can't reach the relay");
  if (!res.ok && path.startsWith("/api/call/")) {
    const code = data?.code ?? legacyCodes.get(data?.error);
    if (Object.hasOwn(callErrors, code)) throw Object.assign(new LostError(callErrors[code]), { code });
  }
  if (!res.ok) throw new ApiError(data?.error || `HTTP ${res.status}`);
  if (data == null) throw new LostError("Can't reach the relay");
  return data;
}
export let links = new Map();
export async function loadLinks() { links = new Map((await Seal.links()).map(l => [l.machine, l])); }
export const NOT_LINKED = "This phone can't open this computer's chats yet. Open Piron's Settings → Phone on it, choose Link phone, and scan the QR code or copy the link.";

// Reuse operation ids across retries so a lost reply cannot repeat a mutation.
const ONCE = new Set(["send_message", "create_chat", "respond_to_input", "edit_queued_message", "delete_queued_message", "steer_queued_message", "resume_queue"]);
const ONCE_PATIENCE = 3 * 60_000;
const callErrors = {
  offline: "This computer is offline",
  disconnected: "This computer went offline",
  timeout: "This computer didn't answer in time",
  busy: "This computer is busy; try again",
};
// Older relays return only the protocol 7 message.
const legacyCodes = new Map([
  ["this Mac is offline", "offline"], ["this Mac went offline", "disconnected"],
  ["this Mac didn't answer in time", "timeout"], ["this Mac is busy; try again", "busy"],
]);

export async function call(machine, tool, args = {}) {
  if (!ONCE.has(tool)) {
    const reply = await callSealed(machine, { tool, args });
    if (reply.pending) throw new ApiError("The computer didn't answer in time");
    return reply.ok;
  }
  const op = crypto.randomUUID();
  const until = Date.now() + ONCE_PATIENCE;
  for (let tries = 0, reached = false; ; tries++) {
    try {
      const reply = await callSealed(machine, { tool, args, op });
      if (!reply.pending) return reply.ok;
      reached = true;
    } catch (e) {
      const never = !reached && e.code === "offline";
      if (!(e instanceof LostError) || never || Date.now() > until) throw e;
      if (e.code !== "busy") reached = true;
    }
    if (Date.now() > until) throw new ApiError("The computer is still on it. Check the chat in a moment.");
    await new Promise(r => setTimeout(r, Math.min(500 * 2 ** tries, 8000)));
  }
}

// Keep relay/network failures (LostError) separate from authenticated computer refusals (ApiError).
async function callSealed(machine, call) {
  const link = links.get(machine);
  if (!link) throw new ApiError(NOT_LINKED);
  const { data, nonce } = await Seal.seal(link.key, Seal.aad.call(), JSON.stringify(call));
  const { sealed } = await post(`/api/call/${encodeURIComponent(machine)}`, { phone: link.phone, data });
  const reply = JSON.parse(await Seal.open(link.key, Seal.aad.reply(nonce), sealed));
  if ("error" in reply) throw new ApiError(reply.error);
  return reply;
}

export function chatStream(machine, chat) {
  return async () => {
    const link = links.get(machine);
    if (!link) throw new ApiError(NOT_LINKED);
    const { data, nonce } = await Seal.seal(link.key, Seal.aad.watch(), JSON.stringify({ chat }));
    let n = 0;
    return {
      path: `/api/watch/${encodeURIComponent(machine)}?phone=${encodeURIComponent(link.phone)}&data=${data}`,
      // The relay's own errors, like an offline computer, aren't sealed.
      decode: async event => (event.error ? event : JSON.parse(await Seal.open(link.key, Seal.aad.frame(nonce, n++), event.sealed))),
    };
  };
}

// Never overlap refreshes: a late result must not overwrite newer state.
export function poller(fn, interval) {
  let timer = null, stopped = false, failures = 0, running = false, again = false;
  const tick = async () => {
    if (running) { again = true; return; }
    clearTimeout(timer);
    if (stopped) return;
    running = true;
    try {
      do {
        again = false;
        if (!document.hidden) {
          try { await fn(); failures = 0; } catch (e) { failures++; if (failures === 1) console.warn(e); }
        }
      } while (again && !stopped);
    } finally {
      running = false;
      if (!stopped) timer = setTimeout(tick, Math.min(interval() * 2 ** Math.min(failures, 3), 20000));
    }
  };
  const wake = () => { if (!document.hidden) tick(); };
  document.addEventListener("visibilitychange", wake);
  tick();
  return { now: tick, stop() { stopped = true; clearTimeout(timer); document.removeEventListener("visibilitychange", wake); } };
}

const STALL_TIMEOUT = 40000;

export function eventStream(connect, onEvent, onDown) {
  let ctl = null, timer = null, stopped = false, failures = 0;
  const open = async () => {
    clearTimeout(timer);
    if (stopped || document.hidden || ctl) return;
    const mine = ctl = new AbortController();
    let stall = null, refused = false;
    const alive = () => { clearTimeout(stall); stall = setTimeout(() => mine.abort(), STALL_TIMEOUT); };
    try {
      let stream;
      try { stream = await connect(); }
      catch (e) { refused = true; onDown(e.message); return; }
      const { path, decode } = stream;
      alive();
      const res = await fetch(path, { signal: mine.signal, headers: { Accept: "text/event-stream" } });
      setOnline(true);
      if (res.status === 401) { stopped = true; showSignIn(); return; }
      if (!res.ok) {
        refused = true;
        const data = await res.json().catch(() => null);
        onDown(data?.error || `HTTP ${res.status}`);
        return;
      }
      const reader = res.body.pipeThrough(new TextDecoderStream()).getReader();
      let buffer = "";
      for (;;) {
        const { value, done } = await reader.read();
        if (done) break;
        alive();
        buffer += value;
        let end;
        while ((end = buffer.indexOf("\n\n")) >= 0) {
          const data = buffer.slice(0, end).split("\n").filter(l => l.startsWith("data:")).map(l => l.slice(5).trimStart()).join("\n");
          buffer = buffer.slice(end + 2);
          if (!data) continue;
          const event = await decode(JSON.parse(data));
          // An error ends the stream, so wait longer before asking again.
          refused = Boolean(event.error);
          if (!refused) { failures = 0; onDown(null); }
          onEvent(event);
        }
      }
    } catch (e) {
      if (e.name !== "AbortError") { refused = true; setOnline(false); }
    } finally {
      clearTimeout(stall);
      if (ctl === mine) ctl = null;
      if (refused) failures++;
      if (!stopped) timer = setTimeout(open, refused ? Math.min(1000 * 2 ** Math.min(failures, 4), 15000) : 300);
    }
  };
  const wake = () => (document.hidden ? ctl?.abort() : open());
  document.addEventListener("visibilitychange", wake);
  open();
  return {
    now: open,
    stop() { stopped = true; clearTimeout(timer); ctl?.abort(); document.removeEventListener("visibilitychange", wake); },
  };
}

export const { b64 } = Seal;

export const pushSupported = () => "serviceWorker" in navigator && "PushManager" in window && "Notification" in window && window.isSecureContext;

export async function currentSubscription() {
  if (!pushSupported()) return null;
  const reg = await navigator.serviceWorker.ready;
  return reg.pushManager.getSubscription();
}

export async function enablePush() {
  const permission = await Notification.requestPermission();
  if (permission !== "granted") throw new Error("Notifications are blocked for this site. Allow them in the browser's site settings.");
  const reg = await navigator.serviceWorker.ready;
  const { publicKey } = await post("/push/key");
  const key = b64.decode(publicKey);
  let sub = await reg.pushManager.getSubscription();
  // A subscription made with another key (a reset relay) can't be reused.
  const subKey = sub?.options.applicationServerKey && new Uint8Array(sub.options.applicationServerKey);
  if (subKey && (subKey.length !== key.length || !subKey.every((b, i) => b === key[i]))) {
    await sub.unsubscribe();
    sub = null;
  }
  sub ||= await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: key });
  await post("/push/subscribe", subscription(sub));
  return sub;
}

const subscription = sub => ({ ...sub.toJSON(), phones: [...links.values()].map(l => l.phone) });

export function refreshPush() {
  currentSubscription()
    .then(sub => sub && Notification.permission === "granted" && post("/push/subscribe", subscription(sub)))
    .catch(() => {});
}

export async function disablePush() {
  const sub = await currentSubscription();
  if (!sub) return;
  await post("/push/unsubscribe", { endpoint: sub.endpoint }).catch(() => {});
  await sub.unsubscribe();
}
