import { expect, test } from "bun:test";
import { mountPhone } from "./harness.js";

for (const slow of ["hangs", "fails"]) {
  test(`a Mac that ${slow} doesn't hide the other Mac`, async () => {
    const online = { online: true, version: "1" };
    const workRequested = Promise.withResolvers();
    const phone = await mountPhone({
      setup: ({ window }) => window.localStorage.setItem("piron.mac", "vpn"),
      fetch: async (path, options, { reply }) => {
        if (path === "/api/machines") {
          return Response.json({ machines: [{ id: "vpn", name: "Work", status: online }, { id: "home", name: "Home", status: online }] });
        }
        if (path === "/api/call/vpn") {
          workRequested.resolve();
          return slow === "hangs" ? new Promise(() => {}) : Response.json({ error: "this Mac didn't answer in time" }, { status: 400 });
        }
        expect(path).toBe("/api/call/home");
        const { data } = JSON.parse(options.body);
        const chats = [{ id: "chat", title: "Build a clock", status: "idle", lastMessageAt: "2026-01-01T00:00:00Z" }];
        return reply(data, { ok: { chats } });
      },
    });
    try {
      phone.links.set("vpn", phone.link);
      phone.links.set("home", phone.link);
      phone.route();
      await workRequested.promise;
      if (slow === "fails") await phone.waitFor(() => phone.document.querySelector(".offline-note"));
      const tabs = [...phone.document.querySelectorAll(".mac-tab")];
      expect(tabs.map(t => t.textContent)).toEqual(["Work", "Home"]);
      const note = phone.document.querySelector(".offline-note")?.textContent;
      expect(note).toBe(slow === "fails" ? "Work isn't answering. Retrying…" : undefined);

      tabs[1].click();
      await phone.waitFor(() => phone.document.querySelector(".row .title"));
      expect(phone.document.querySelector(".row .title").textContent).toBe("Build a clock");
    } finally {
      await phone.close();
    }
  });
}

test("a notice settles its chat in the list before the next poll", async () => {
  let worker;
  const refreshed = Promise.withResolvers();
  let lists = 0;
  const phone = await mountPhone({
    setup: ({ window, context }) => {
      worker = new window.EventTarget();
      worker.register = () => Promise.resolve();
      context.navigator = { serviceWorker: worker };
    },
    fetch: async (path, options, { openCall, reply }) => {
      if (path === "/api/machines") return Response.json({ machines: [{ id: "mac", name: "Mac", status: { online: true } }] });
      const { data, request } = await openCall(options);
      expect(request.tool).toBe("list_chats");
      // Later polls never answer, so only the notice can change the row.
      if (lists++) {
        refreshed.resolve();
        return new Promise(() => {});
      }
      const chats = [{ id: "chat", title: "Build a clock", status: "working", lastMessageAt: "2026-01-01T00:00:00Z" }];
      return reply(data, { ok: { chats } });
    },
  });
  try {
    phone.links.set("mac", phone.link);
    phone.route();
    const corner = () => phone.document.querySelector(".row .corner");
    await phone.waitFor(corner);
    expect(corner().textContent).toBe("Working");

    const notice = { kind: "finished", machine: "mac", chat: "chat", title: "Build a clock", body: "Done" };
    worker.dispatchEvent(new phone.window.MessageEvent("message", { data: { type: "notice", notice, shown: true } }));

    await refreshed.promise;
    expect(corner().textContent).not.toBe("Working");
    expect(phone.document.querySelector(".row.live")).toBeNull();
    expect(lists).toBe(2);
    expect(phone.document.querySelector(".toast")).toBeNull();
  } finally {
    await phone.close();
  }
});

test("beforeinstallprompt shows a one-tap install banner and hides once accepted", async () => {
  const phone = await mountPhone({
    fetch: async path => path === "/api/machines" ? Response.json({ machines: [] }) : new Promise(() => {}),
  });
  try {
    phone.route();
    expect(phone.document.querySelector(".install-banner")?.classList.contains("hide")).toBe(true);

    let prompted = false;
    const event = new phone.window.Event("beforeinstallprompt", { cancelable: true });
    event.prompt = async () => { prompted = true; };
    event.userChoice = Promise.resolve({ outcome: "accepted" });
    phone.window.dispatchEvent(event);

    const banner = phone.document.querySelector(".install-banner");
    expect(event.defaultPrevented).toBe(true);
    expect(banner?.classList.contains("hide")).toBe(false);
    banner.querySelector(".btn").click();
    await new Promise(resolve => setImmediate(resolve));
    expect(prompted).toBe(true);
    expect(banner.classList.contains("hide")).toBe(true);
    expect(phone.window.localStorage.getItem("piron.installDismissed")).toBe("1");
  } finally {
    await phone.close();
  }
});

test("Settings keeps the pairing form open and rejects links from another relay", async () => {
  const phone = await mountPhone({
    setup: ({ window }) => {
      // Browsers deliver Back asynchronously, unlike happy-dom.
      const back = window.history.back.bind(window.history);
      window.history.back = () => queueMicrotask(back);
    },
    fetch: async path => path === "/api/machines" ? Response.json({ machines: [] }) : new Promise(() => {}),
  });
  try {
    const { document, window } = phone;
    phone.route();
    document.querySelector('[aria-label="Settings"]').click();
    [...document.querySelectorAll(".item-row")].find(row => row.textContent.startsWith("Link a computer")).click();
    await Promise.resolve();
    const form = document.querySelector(".sheet:not(.out)");
    const input = form.querySelector("input");
    input.value = "https://other.example/#/pair/abc/xyz";
    form.querySelector("button").click();
    expect(document.querySelector(".toast").textContent).toContain("other.example");
    input.value = "https://relay.example/#/pair/abc/xyz";
    form.querySelector("button").click();
    await Promise.resolve();
    expect(window.location.hash).toBe("#/pair/abc/xyz");
    expect(document.querySelector(".signin h1").textContent).toBe("Link this phone");
  } finally {
    await phone.close();
  }
});
