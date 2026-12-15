import { icon } from "./ui/icons.js";
import { $, h } from "./ui/components.js";
import { net } from "./data/transport.js";
import { pairView, signInView } from "./screens/auth.js";
import { listView } from "./screens/chats.js";
import { changesView, detailsView } from "./chat/details.js";
import { chatView } from "./chat/view.js";

export let current = null;

const safeDecode = s => { try { return decodeURIComponent(s); } catch { return s; } };

export function route() {
  const hash = location.hash || "#/";
  const parts = hash.split("/").map(safeDecode);
  const previous = current;
  let view;
  const fromList = previous?.kind === "list" || (previous?.kind === "new" && previous.fromList);
  if (parts[1] === "pair") view = pairView(parts[2], parts[3]);
  else if (parts[1] === "new") view = chatView(null, null, fromList);
  else if (parts[1] === "m" && parts[3] === "chat" && parts[5] === "details") view = detailsView(parts[2], parts[4], !!previous, previous?.fromList ?? previous?.chatFromList);
  else if (parts[1] === "m" && parts[3] === "chat" && parts[5] === "changes") view = changesView(parts[2], parts[4], parts[6], !!previous, previous?.fromList ?? previous?.chatFromList);
  else if (parts[1] === "m" && parts[3] === "chat") view = chatView(parts[2], parts[4], ["changes", "details"].includes(previous?.kind) ? previous.chatFromList : fromList);
  else view = listView();
  current = view;
  if (previous) {
    previous.destroy();
    previous.el.classList.add("leave");
    setTimeout(() => previous.el.remove(), 220);
    view.el.classList.add("enter");
    if (view.kind === "list" || (view.kind === "chat" && ["changes", "details"].includes(previous.kind))) view.el.classList.add("back");
  }
  $("#app").append(view.el);
  view.mounted?.();
}
window.addEventListener("hashchange", route);
  // Chrome may stop blurring behind glass while a completed entry animation is retained.
document.addEventListener("animationend", ({ target: el }) => {
  if (el.classList.contains("out") || el.classList.contains("leave")) return;
  if (el.classList.contains("enter")) el.classList.remove("enter", "back");
  else if (el.classList.contains("new")) el.classList.remove("new");
  else if (el.matches(".sheet, .scrim, .toast")) el.style.animation = "none";
});
export const go = hash => { if (location.hash !== hash) location.hash = hash; };
export const chatHash = (machine, chat) => `#/m/${encodeURIComponent(machine)}/chat/${encodeURIComponent(chat)}`;

export function showSignIn(hasPasskey) {
  if (current?.kind === "signin") return;
  current?.destroy();
  $("#app").replaceChildren();
  current = signInView(hasPasskey);
  $("#app").append(current.el);
}

export function offlineBanner(text = "Can't reach the relay. Retrying…") {
  const el = h("div", { class: "offline glass hide" }, icon("alert"), text);
  const show = online => el.classList.toggle("hide", online);
  net.listeners.add(show);
  show(net.online);
  return { el, stop: () => net.listeners.delete(show) };
}
