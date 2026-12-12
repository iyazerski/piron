import { call, links, post } from "./transport.js";

export function chatTitle(c) {
  return c.title || c.firstPrompt?.trim().split("\n")[0] || "Untitled chat";
}

export const statusOf = chat => (chat?.status || "idle").split(" ")[0];
export const isStale = chat => /stale/.test(chat?.status || "");

export const store = { machines: null, chats: null, loaded: new Set(), failed: new Set() };
export const machineName = id => store.machines?.find(m => m.id === id)?.name || "Mac";
export const severalMacs = () => (store.machines?.length || 0) > 1;

export const macState = m => !m.status.online ? "offline" : links.has(m.id) ? "ready" : "unlinked";
export const stateText = m => ({ ready: versions(m), offline: "Offline", unlinked: "Not linked on this phone" })[macState(m)];
export const ready = () => (store.machines || []).filter(m => macState(m) === "ready");
export const versions = m => `Piron ${m.status.version}`;
function batteryText(m) {
  const b = m.status.battery;
  if (!b) return null;
  const state = { charging: ", charging", plugged: ", plugged in" }[b.state] || "";
  return `Battery ${b.percent}%${state}`;
}
export const withBattery = (m, text) => [text, batteryText(m)].filter(Boolean).join(" · ");

export function selectedMac() {
  const machines = store.machines || [];
  return machines.find(m => m.id === localStorage.getItem("piron.mac")) || ready()[0] || machines[0] || null;
}

export async function loadMachines() {
  store.machines = (await post("/api/machines")).machines;
}

// Only a Mac's newest load may land: an answer that was slow must not replace a newer one.
const listing = new Map();
export async function loadChats(m) {
  if (!m) { store.chats = []; return; }
  let fresh = [];
  if (macState(m) === "ready") {
    const mine = {};
    listing.set(m.id, mine);
    let chats;
    try {
      ({ chats } = await call(m.id, "list_chats", { limit: 200 }));
    } catch (e) {
      if (listing.get(m.id) === mine) store.failed.add(m.id);
      throw e;
    }
    if (listing.get(m.id) !== mine) return;
    fresh = chats.map(c => ({ ...c, machine: m.id }));
  }
  store.failed.delete(m.id);
  const when = c => Date.parse(c.lastMessageAt || c.createdAt) || 0;
  store.chats = [...(store.chats || []).filter(c => c.machine !== m.id), ...fresh].sort((a, b) => when(b) - when(a));
  store.loaded.add(m.id);
  seen.prime(fresh);
}

// A notice is sent once the chat settles, so the list need not wait for its next poll.
const NOTICE_STATUS = { finished: "idle", failed: "errored", interrupted: "interrupted", input: "awaitingInput" };
export function settle(notice) {
  const chat = store.chats?.find(c => c.machine === notice.machine && c.id === notice.chat);
  if (chat && NOTICE_STATUS[notice.kind]) chat.status = NOTICE_STATUS[notice.kind];
}

export const seen = {
  map: JSON.parse(localStorage.getItem("piron.seen") || "null"),
  save() { localStorage.setItem("piron.seen", JSON.stringify(this.map)); },
  prime(chats) {
    this.map ||= {};
    let changed = false;
    for (const c of chats) if (!(c.id in this.map)) { this.map[c.id] = c.lastMessageAt; changed = true; }
    if (changed) this.save();
  },
  mark(chat) {
    if (!this.map || !chat?.lastMessageAt || this.map[chat.id] === chat.lastMessageAt) return;
    this.map[chat.id] = chat.lastMessageAt;
    this.save();
  },
  unseen(chat) {
    const at = this.map?.[chat.id];
    return !!at && !!chat.lastMessageAt && Date.parse(chat.lastMessageAt) > Date.parse(at);
  },
};
