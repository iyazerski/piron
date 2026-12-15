import { icon } from "../ui/icons.js";
import { glyph, h, haptic, isIOS, isStandalone, itemRow, sheet, toast } from "../ui/components.js";
import {
  NOT_LINKED, currentSubscription, disablePush, enablePush, loadLinks, post, pushSupported, refreshPush,
} from "../data/transport.js";
import { macState, stateText, store, versions } from "../data/store.js";
import { pasteLinkSheet } from "./auth.js";
import { showSignIn } from "../navigation.js";

const INSTALL_DISMISSED = "piron.installDismissed";
let installPrompt = null;
const installListeners = new Set();
const notifyInstall = () => installListeners.forEach(fn => fn());
window.addEventListener("beforeinstallprompt", e => {
  e.preventDefault();
  installPrompt = e;
  notifyInstall();
});
window.addEventListener("appinstalled", () => {
  installPrompt = null;
  localStorage.setItem(INSTALL_DISMISSED, "1");
  notifyInstall();
});
async function promptInstall() {
  if (!installPrompt) return;
  const event = installPrompt;
  installPrompt = null;
  notifyInstall();
  await event.prompt();
  const choice = await event.userChoice.catch(() => null);
  if (choice?.outcome === "accepted") localStorage.setItem(INSTALL_DISMISSED, "1");
}

export function installBanner() {
  const el = h("div", { class: "install-banner hide" });
  const render = () => {
    const dismissed = localStorage.getItem(INSTALL_DISMISSED) === "1";
    if (isStandalone() || dismissed || (!installPrompt && !isIOS())) {
      el.classList.add("hide");
      el.replaceChildren();
      return;
    }
    el.classList.remove("hide");
    const dismiss = h("button", { class: "dismiss", "aria-label": "Dismiss", onclick: () => {
      haptic(4);
      localStorage.setItem(INSTALL_DISMISSED, "1");
      render();
    } }, icon("close"));
    if (installPrompt) {
      el.replaceChildren(
        h("img", { src: "/icon-192.png", alt: "" }),
        h("div", { class: "copy" },
          h("div", { class: "title" }, "Install Piron app"),
          h("div", { class: "sub" }, "Open from your home screen without browser tabs.")),
        h("button", { class: "btn solid", onclick: async () => { haptic(8); await promptInstall(); render(); } }, "Install"),
        dismiss,
      );
    } else {
      el.replaceChildren(
        h("img", { src: "/icon-192.png", alt: "" }),
        h("div", { class: "copy" },
          h("div", { class: "title" }, "Add Piron to Home Screen"),
          h("div", { class: "sub" }, "Tap Share, then Add to Home Screen for full-screen mode and notifications.")),
        dismiss,
      );
    }
  };
  installListeners.add(render);
  render();
  return { el, stop: () => installListeners.delete(render) };
}

export function settingsSheet() {
  haptic(5);
  sheet((close, fill) => {
    const toggle = h("span", { class: "switch" });
    const testRow = itemRow({ iconName: "bell", label: "Send a test notification", cls: "hide", onclick: async () => {
      try {
        const sub = await currentSubscription();
        await post("/push/test", { endpoint: sub.endpoint });
        toast({ title: "Test sent", body: "Lock your phone to see it arrive.", kind: "done", timeout: 2600 });
      } catch (e) { toast({ title: "Test failed", body: e.message, kind: "error" }); }
    } });
    const pushRow = itemRow({ iconName: "bell", label: "Notifications", sub: "When a chat finishes, needs you, or fails", extra: toggle, onclick: async () => {
      haptic(8);
      const on = toggle.classList.contains("on");
      try {
        if (on) await disablePush(); else await enablePush();
      } catch (e) { toast({ title: "Couldn't change notifications", body: e.message, kind: "error", timeout: 6000 }); }
      syncPush();
    } });
    const pushNote = h("div", { class: "note" });
    async function syncPush() {
      if (!pushSupported()) {
        pushRow.disabled = true;
        pushNote.textContent = isIOS() && !isStandalone()
          ? "Add Piron to your Home Screen (Share → Add to Home Screen), then open it from there to enable notifications."
          : "This browser can't get notifications. Install Piron to your home screen, then try again.";
        return;
      }
      const on = !!(await currentSubscription()) && Notification.permission === "granted";
      toggle.classList.toggle("on", on);
      testRow.classList.toggle("hide", !on);
      pushNote.textContent = "Your computer stays quiet while you use it, and notifies you once it has had no keyboard or mouse input for 2 minutes.";
    }
    syncPush();

    const installSection = !isStandalone() && installPrompt
      ? [h("div", { class: "group" }, itemRow({
        iconName: "home", label: "Install Piron app", sub: "Add to your home screen as a standalone app",
        onclick: async () => { haptic(8); close(); await promptInstall(); },
      }))]
      : !isStandalone() && isIOS()
        ? [h("div", { class: "note" }, "For full-screen mode and notifications on iPhone, tap Share → Add to Home Screen.")]
        : [];

    const macRows = (store.machines || []).map(m => itemRow({
      iconName: "laptop", label: m.name,
      sub: stateText(m),
      value: glyph("dot", { ready: "var(--tone-done)", offline: "var(--tertiary)", unlinked: "var(--tone-input)" }[macState(m)]),
      extra: icon("chevRight", "chev"),
      onclick: () => fill(macPage(m, close)),
    }));
    const linkRow = itemRow({
      iconName: "plus", label: "Link a computer", sub: "Paste a pairing link from Piron Settings",
      onclick: pasteLinkSheet,
    });
    return [
      h("h2", {}, "Settings"),
      ...installSection,
      h("div", { class: "group" }, pushRow, testRow), pushNote,
      h("div", { class: "group" }, ...macRows, linkRow),
      h("div", { class: "note" }, "To link a computer, open Piron's Settings → Phone on it, choose Link phone, and scan the QR code or copy the link."),
      h("div", { class: "group" }, itemRow({ iconName: "logout", label: "Sign out", cls: "danger", onclick: async () => {
        await post("/auth/logout").catch(() => {});
        close();
        showSignIn();
      } })),
    ];
  });
}

function macPage(m, close) {
  const state = macState(m);
  const sub = { ready: versions(m), offline: "Offline. Open Piron on it.", unlinked: NOT_LINKED }[state];
  return [
    h("h2", {}, m.name),
    h("div", { class: "note", style: { marginTop: "-8px" } }, sub),
    state === "unlinked" ? h("div", { class: "group" }, itemRow({
      iconName: "key", label: "Paste pairing link", sub: "Finish linking this phone",
      onclick: pasteLinkSheet,
    })) : "",
    h("div", { class: "group" }, itemRow({ iconName: "trash", label: "Remove this computer", cls: "danger", onclick: async () => {
      if (!confirm(`Remove ${m.name}? It disconnects now. To add it again, link this phone from its Settings.`)) return;
      try {
        await post("/api/machines/remove", { id: m.id });
        await Seal.forget(m.id);
        await loadLinks();
        refreshPush();
        close();
        toast({ title: `${m.name} removed`, kind: "done" });
      }
      catch (e) { toast({ title: "Couldn't remove it", body: e.message, kind: "error" }); }
    } })),
  ];
}
