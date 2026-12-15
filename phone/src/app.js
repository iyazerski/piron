import { toast } from "./ui/components.js";
import { loadLinks, post, refreshPush } from "./data/transport.js";
import { loadMachines, settle } from "./data/store.js";
import { chatHash, current, go, route, showSignIn } from "./navigation.js";

if ("serviceWorker" in navigator) {
  navigator.serviceWorker.register("/sw.js").catch(e => console.warn("service worker:", e));
  navigator.serviceWorker.addEventListener("message", ({ data }) => {
    if (data?.type === "open") go(new URL(data.url, location.origin).hash || "#/");
    if (data?.type === "notice") {
      const n = data.notice;
      settle(n);
      current?.refresh?.();
      const target = n.machine && n.chat ? chatHash(n.machine, n.chat) : null;
      if (data.shown || (target && location.hash === target)) return;
      toast({ title: n.title, body: n.body, kind: n.kind, timeout: 6000, onclick: target ? () => go(target) : null });
    }
  });
}

(async () => {
  if (!Uint8Array.fromBase64 || !Uint8Array.prototype.toBase64) {
    document.getElementById("app").textContent = "Update your browser to use Piron on this phone.";
    return;
  }
  try { await loadLinks(); }
  catch (e) { toast({ title: "Couldn't read this phone's links", body: e.message, kind: "error", timeout: 8000 }); }
  if (location.hash.startsWith("#/pair/")) return route();
  try {
    const { signedIn, hasPasskey } = await post("/auth/status");
    if (!signedIn) return showSignIn(hasPasskey);
    if (location.hash.startsWith("#/new")) await loadMachines();
  } catch {
  }
  route();
  refreshPush();
})();
