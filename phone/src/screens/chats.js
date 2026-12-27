import { icon, modelMark } from "../ui/icons.js";
import { dark, glyph, h, haptic, reconcile, solidOnScroll, tile } from "../ui/components.js";
import { NOT_LINKED, poller } from "../data/transport.js";
import {
  chatTitle, isStale, loadChats, loadMachines, macState, seen, selectedMac, statusOf, store,
} from "../data/store.js";
import { pasteLinkSheet } from "./auth.js";
import { installBanner, settingsSheet } from "./settings.js";
import { chatHash, go, offlineBanner } from "../navigation.js";

function ago(when) {
  const t = Date.parse(when);
  if (!t) return "";
  const s = Math.max(0, (Date.now() - t) / 1000);
  if (s < 60) return "now";
  if (s < 3600) return `${Math.floor(s / 60)}m`;
  if (s < 86400) return `${Math.floor(s / 3600)}h`;
  if (s < 604800) return `${Math.floor(s / 86400)}d`;
  return `${Math.floor(s / 604800)}w`;
}

function macNote(m) {
  if (macState(m) === "offline") {
    return h("div", { class: "offline-note" }, h("span", {}, h("b", {}, `${m.name} is offline.`),
      " It may be asleep, or its engine isn't running: open Piron on it."));
  }
  if (macState(m) === "unlinked") {
    return h("div", { class: "offline-note" },
      h("span", {}, NOT_LINKED),
      h("button", { class: "btn", onclick: pasteLinkSheet }, "Paste link"));
  }
  if (store.failed.has(m.id)) {
    return h("div", { class: "offline-note" }, h("span", {}, h("b", {}, `${m.name} isn't answering.`), " Retrying…"));
  }
  return null;
}

const listState = { query: "", filter: "all", scroll: 0 };

const RECENT_MS = 15 * 60 * 1000;
const FILTERS = [
  { id: "all", label: "All", keeps: () => true, empty: "No chats yet" },
  { id: "working", label: "Working", keeps: c => statusOf(c) === "working", empty: "No chat is working" },
  { id: "done", label: "Done", keeps: c => statusOf(c) === "idle" && seen.unseen(c), empty: "No finished chats to look at" },
  { id: "recent", label: "Recent", keeps: c => Date.now() - Date.parse(c.lastMessageAt || c.createdAt) <= RECENT_MS,
    empty: "No chats active in the last 15 minutes" },
];
const collapsed = new Set(JSON.parse(localStorage.getItem("piron.collapsed") || "[]"));
const GROUP_CHATS = 5;
const shownMore = new Map();

export function listView() {
  const bar = h("div", { class: "bar floating" }, h("div", { class: "bar-card" },
    h("div", { class: "circle" }),
    h("div", { class: "grow" }, h("div", { class: "t fade" }, "Chats")),
    h("button", { class: "circle glass", "aria-label": "New chat", onclick: () => { haptic(); go("#/new"); } }, icon("plus")),
    h("button", { class: "circle glass", "aria-label": "Settings", onclick: settingsSheet }, icon("more"))));
  const macs = h("div", { class: "macs" });
  const input = h("input", { type: "search", placeholder: "Search", value: listState.query, enterkeyhint: "search" });
  const filters = h("div", { class: "filters", role: "radiogroup", "aria-label": "Show" });
  const install = installBanner();
  const rows = h("div", {}, Array.from({ length: 7 }, () => h("div", { class: "skeleton" })));
  const scroll = h("div", { class: "scroll" },
    h("div", { class: "list-head" }, h("h1", {}, "Chats"), macs),
    h("label", { class: "search" }, icon("search"), input),
    filters, install.el, rows, h("div", { style: { height: "calc(var(--bottom) + 30px)" } }));
  const offline = offlineBanner();
  const el = h("div", { class: "view" }, scroll, bar, offline.el);
  const updateBar = solidOnScroll(scroll, bar, 40);
  scroll.addEventListener("scroll", () => (listState.scroll = scroll.scrollTop), { passive: true });
  input.addEventListener("input", () => { listState.query = input.value; draw(); });

  const known = new Map();
  const moreButtons = new Map();
  let painted = store.loaded.has(selectedMac()?.id);

  function row(c, withProject) {
    const s = statusOf(c), unseen = s === "idle" && seen.unseen(c);
    const sig = JSON.stringify([chatTitle(c), s, isStale(c), unseen, ago(c.lastMessageAt || c.createdAt), c.project?.id, c.model, withProject]);
    const old = known.get(c.machine + c.id);
    if (old?.sig === sig) return old.el;
    const corner = s === "working" ? [glyph("pulse"), h("span", { style: { color: "var(--tone-working)" } }, isStale(c) ? "Offline?" : "Working")]
      : s === "awaitingInput" ? [glyph("dot", "var(--tone-input)"), h("span", { style: { color: "var(--tone-input)" } }, "Input")]
      : s === "errored" ? [glyph("dot", "var(--tone-failed)"), h("span", { style: { color: "var(--tone-failed)" } }, "Failed")]
      : s === "interrupted" ? [glyph("dot", "var(--tone-failed)"), h("span", { style: { color: "var(--tone-failed)" } }, "Interrupted")]
      : unseen ? [glyph("check", "var(--tone-done)"), h("span", { style: { color: "var(--tone-done)" } }, "Done")]
      : [ago(c.lastMessageAt || c.createdAt)];
    const el = h("a", { class: `row${unseen ? " unseen" : ""}${s !== "idle" ? " live" : ""}${old || !painted ? "" : " new"}`, href: chatHash(c.machine, c.id) },
      h("span", { class: "mark" }, modelMark(c.model)),
      h("span", { class: "title" }, chatTitle(c)),
      h("span", { class: "corner" }, corner),
      withProject && h("span", { class: "meta" }, h("span", {}, tile(c.project), c.project?.name || "No project")));
    el.addEventListener("click", () => haptic(5));
    known.set(c.machine + c.id, { sig, el });
    return el;
  }

  function section(key, project, items) {
    const live = items.some(c => statusOf(c) === "working");
    return h("button", { class: `section${collapsed.has(key) ? " collapsed" : ""}`, onclick: () => {
      collapsed.has(key) ? collapsed.delete(key) : collapsed.add(key);
      localStorage.setItem("piron.collapsed", JSON.stringify([...collapsed]));
      haptic(4);
      draw();
    } }, tile(project), h("span", { class: "name" }, project?.name || "No project"),
      h("span", { class: "n" }, items.length),
      live && glyph("pulse"), icon("chevDown", "chev"));
  }

  function moreButton(key) {
    if (!moreButtons.has(key)) {
      moreButtons.set(key, h("button", { class: "more-row", onclick: () => {
        haptic(4);
        shownMore.set(key, (shownMore.get(key) || GROUP_CHATS) + GROUP_CHATS);
        draw();
      } }, "Show more"));
    }
    return moreButtons.get(key);
  }

  function pick(id) {
    if (id === selectedMac()?.id) return;
    haptic(5);
    localStorage.setItem("piron.mac", id);
    painted = store.loaded.has(id);
    known.clear();
    draw();
    scroll.scrollTop = 0;
    // The old poll may still wait on a slow computer; the new one must not.
    poll.stop();
    poll = poller(refresh, () => 4000);
  }

  function draw() {
    const machines = store.machines;
    const sel = selectedMac();
    if (machines) {
      macs.replaceChildren(...machines.map(m => {
        const state = macState(m);
        const tone = state === "ready" ? "var(--tone-done)" : state === "offline" ? "var(--tertiary)" : "var(--tone-input)";
        return h("button", { class: `mac-tab${m === sel ? " on" : ""}`, "aria-pressed": String(m === sel), onclick: () => pick(m.id) },
          glyph("dot", tone), m.name);
      }));
    }
    if (!machines || (sel && !store.loaded.has(sel.id) && !store.failed.has(sel.id))) {
      if (!rows.querySelector(".skeleton")) rows.replaceChildren(...Array.from({ length: 7 }, () => h("div", { class: "skeleton" })));
      return;
    }
    filters.replaceChildren(...FILTERS.map(f => h("button", {
      class: f.id === listState.filter ? "on" : "", role: "radio", "aria-checked": String(f.id === listState.filter),
      onclick: () => { if (f.id === listState.filter) return; haptic(4); listState.filter = f.id; draw(); },
    }, f.label)));
    const filter = FILTERS.find(f => f.id === listState.filter);
    const all = (store.chats || []).filter(c => c.machine === sel?.id);
    const chats = all.filter(filter.keeps);
    const nodes = [];
    if (!machines.length) {
      nodes.push(h("div", { class: "empty" }, "No computers linked yet. Tap ", icon("more", ""), " to add one."));
    }
    const note = sel && macNote(sel);
    if (note) nodes.push(note);
    const q = listState.query.trim().toLowerCase();
    if (q) {
      const hits = chats.filter(c => `${chatTitle(c)} ${c.project?.name || ""} ${c.lastMessagePreview || ""}`.toLowerCase().includes(q));
      nodes.push(...hits.map(c => row(c, true)));
      if (!hits.length) nodes.push(h("div", { class: "empty" }, "No chats match your search"));
    } else {
      const groups = new Map();
      for (const c of chats) {
        const key = `${c.machine}/${c.project?.id || "home"}`;
        if (!groups.has(key)) groups.set(key, { project: c.project, items: [] });
        groups.get(key).items.push(c);
      }
      for (const [key, g] of groups) {
        nodes.push(section(key, g.project, g.items));
        if (collapsed.has(key)) continue;
        const limit = filter.id === "all" ? shownMore.get(key) || GROUP_CHATS : Infinity;
        nodes.push(...g.items.slice(0, limit).map(c => row(c, false)));
        if (g.items.length > limit) nodes.push(moreButton(key));
      }
      if (!chats.length && !note && machines.length) nodes.push(h("div", { class: "empty" }, all.length ? filter.empty : "No chats yet"));
    }
    reconcile(rows, nodes);
    painted = true;
  }

  // Show the computers before waiting on one of them.
  const refresh = async () => {
    try { await loadMachines(); draw(); await loadChats(selectedMac()); } finally { draw(); }
  };
  let poll = poller(refresh, () => 4000);
  const redraw = () => { known.clear(); draw(); };
  dark.addEventListener("change", redraw);
  return {
    kind: "list",
    el,
    mounted() { draw(); scroll.scrollTop = listState.scroll; updateBar(); },
    refresh() { draw(); poll.now(); },
    destroy() { poll.stop(); offline.stop(); install.stop(); dark.removeEventListener("change", redraw); },
  };
}
