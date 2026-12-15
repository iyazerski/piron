import { icon } from "./icons.js";

export const $ = (sel, root = document) => root.querySelector(sel);

export function glyph(kind, color) {
  const el = h("span", { class: `glyph ${kind}`, style: color ? { color } : null });
  if (kind === "spin") el.append(...Array.from({ length: 6 }, (_, i) => h("i", { style: { animationDelay: `${-[0, 1, 5, 2, 4, 3][i] / 6 * 0.75}s` } })));
  if (kind === "trail") el.append(...Array.from({ length: 9 }, (_, i) => {
    const row = Math.floor(i / 3), col = i % 3;
    return h("i", { style: { animationDelay: `${-(2 - row + Math.abs(col - 1)) / 4 * 0.75}s` } });
  }));
  if (kind === "check") el.append(icon("check"));
  return el;
}

export function h(tag, attrs = {}, ...children) {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs || {})) {
    if (value == null || value === false) continue;
    if (key.startsWith("on")) el.addEventListener(key.slice(2), value);
    else if (key === "html") el.innerHTML = value;
    // Custom properties (`--tone`) need setProperty; plain assignment drops them.
    else if (key === "style" && typeof value === "object") for (const [k, v] of Object.entries(value)) el.style.setProperty(k.replace(/[A-Z]/g, c => `-${c.toLowerCase()}`), v);
    else el.setAttribute(key, value === true ? "" : value);
  }
  for (const child of children.flat(Infinity)) {
    if (child == null || child === false) continue;
    el.append(child.nodeType ? child : String(child));
  }
  return el;
}

export const esc = s => String(s).replace(/[&<>"']/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
export const haptic = (ms = 8) => navigator.vibrate?.(ms);

export function ring(fraction, color) {
  const r = 6.25, c = 2 * Math.PI * r;
  const wrap = document.createElement("span");
  wrap.innerHTML = `<svg class="ring" viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="${r}" fill="none" stroke="currentColor" stroke-opacity=".2" stroke-width="1.6"/>`
    + (fraction > 0 ? `<circle cx="8" cy="8" r="${r}" fill="none" stroke="${color}" stroke-width="1.6" stroke-linecap="round" stroke-dasharray="${c * Math.min(fraction, 1)} ${c}" transform="rotate(-90 8 8)"/>` : "") + "</svg>";
  return wrap.firstChild;
}

const TONES_DARK = ["#94a3b8", "#93c5fd", "#c4b5fd", "#fda4af", "#fcd34d", "#6ee7b7", "#5eead4", "#fdba74"];
const TONES_LIGHT = ["#475569", "#2563eb", "#7c3aed", "#be123c", "#a16207", "#047857", "#0f766e", "#c2410c"];
export const dark = matchMedia("(prefers-color-scheme: dark)");
function toneIndex(path) {
  let hash = 2166136261;
  for (const b of new TextEncoder().encode(path)) hash = Math.imul(hash ^ b, 16777619) >>> 0;
  return hash % 8;
}
export function tile(project) {
  const index = project ? toneIndex(project.path || project.name) : 6;
  const tone = (dark.matches ? TONES_DARK : TONES_LIGHT)[index];
  return h("span", { class: "tile", style: { "--tone": tone } }, (project?.name || "Home").trim()[0]?.toUpperCase() || "?");
}

const TOAST_GLYPH = {
  done: ["check", "var(--tone-done)"], finished: ["check", "var(--tone-done)"], input: ["dot", "var(--tone-input)"],
  error: ["dot", "var(--tone-failed)"], failed: ["dot", "var(--tone-failed)"], interrupted: ["dot", "var(--tone-failed)"], info: ["dot", "var(--tertiary)"], test: ["dot", "var(--accent)"],
};

export function toast({ title, body = "", kind = "info", onclick, timeout = 3800 }) {
  const [g, color] = TOAST_GLYPH[kind] || TOAST_GLYPH.info;
  const el = h("div", { class: "toast glass", onclick: () => { onclick?.(); dismiss(); } },
    glyph(g, color), h("div", {}, h("div", { class: "tt" }, title), body && h("div", { class: "tb" }, body)));
  const dismiss = () => { el.style.animation = ""; el.classList.add("out"); setTimeout(() => el.remove(), 260); };
  $("#toasts").append(el);
  if ($("#toasts").children.length > 3) $("#toasts").firstChild.remove();
  setTimeout(dismiss, timeout);
}

let openSheetClose = null;
function openOverlay(panel, { delay, keepFirst = false, onClose, build }) {
  // The new overlay takes the open one's history entry, so Back still closes one.
  const replacing = Boolean(openSheetClose);
  openSheetClose?.(true);
  const root = $("#sheet-root");
  const scrim = h("div", { class: "scrim", onclick: () => close() });
  let closed = false;
  const close = (fromHistory = false) => {
    if (closed) return;
    closed = true;
    openSheetClose = null;
    onClose?.();
    for (const el of [scrim, panel]) { el.style.animation = ""; el.classList.add("out"); }
    setTimeout(() => { scrim.remove(); panel.remove(); }, delay);
    if (!fromHistory && history.state?.sheet) history.back();
  };
  const fill = content => {
    const items = [content].flat().filter(c => c != null && c !== false);
    panel.replaceChildren(...(keepFirst ? [panel.firstChild, ...items] : items));
  };
  fill(build(close, fill));
  root.append(scrim, panel);
  if (replacing) history.replaceState({ sheet: true }, "");
  else history.pushState({ sheet: true }, "");
  openSheetClose = close;
  return close;
}
export function sheet(build) {
  const panel = h("div", { class: "sheet glass", role: "dialog" }, h("div", { class: "grab" }));
  const close = openOverlay(panel, { delay: 230, keepFirst: true, build });
  let startY = null;
  panel.addEventListener("touchstart", e => { if (panel.scrollTop <= 0) startY = e.touches[0].clientY; }, { passive: true });
  panel.addEventListener("touchmove", e => {
    if (startY == null) return;
    panel.style.transform = `translateY(${Math.max(0, e.touches[0].clientY - startY)}px)`;
  }, { passive: true });
  panel.addEventListener("touchend", e => {
    if (startY == null) return;
    const dy = e.changedTouches[0].clientY - startY;
    startY = null;
    panel.style.transition = "transform .3s var(--ease)";
    panel.style.transform = "";
    setTimeout(() => (panel.style.transition = ""), 300);
    if (dy > 110) close();
  });
  return close;
}
export function popover(anchor, cls, build) {
  const panel = h("div", { class: `${cls} glass`, role: "dialog" });
  const rect = anchor?.getBoundingClientRect?.();
  if (rect && rect.height > 0 && window.innerHeight > 0) {
    panel.style.bottom = `${Math.max(12, Math.round(window.innerHeight - rect.top + 8))}px`;
    const width = Math.min(296, window.innerWidth - 24);
    const left = Math.max(12, Math.min(rect.left, window.innerWidth - width - 12));
    panel.style.left = `${Math.round(left)}px`;
    panel.style.right = "auto";
    panel.style.margin = "0";
  }
  const onKey = e => { if (e.key === "Escape") close(); };
  const close = openOverlay(panel, { delay: 180, onClose: () => window.removeEventListener("keydown", onKey), build });
  window.addEventListener("keydown", onKey);
  return close;
}
window.addEventListener("popstate", () => openSheetClose?.(true));

export function itemRow({ iconName, lead, label, sub, value, onclick, cls = "", extra }) {
  return h(onclick ? "button" : "div", { class: `item-row ${cls}`, onclick },
    lead || (iconName && icon(iconName)), h("div", { class: "label" }, label, sub && h("div", { class: "sub" }, sub)),
    value != null && h("span", { class: "value" }, value), extra);
}

export function solidOnScroll(scroll, bar, at = 8) {
  const update = () => bar.classList.toggle("solid", scroll.scrollTop > at);
  scroll.addEventListener("scroll", update, { passive: true });
  return update;
}

export const isStandalone = () => matchMedia("(display-mode: standalone)").matches || navigator.standalone === true;
export const isIOS = () => /iPhone|iPad|iPod/i.test(navigator.userAgent || "") || (/Macintosh/i.test(navigator.userAgent || "") && navigator.maxTouchPoints > 1);

export function reconcile(parent, nodes) {
  nodes.forEach((node, i) => {
    if (parent.children[i] !== node) parent.insertBefore(node, parent.children[i] || null);
  });
  while (parent.children.length > nodes.length) parent.lastElementChild.remove();
}
