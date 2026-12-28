import { expect, test } from "bun:test";
import { mountPhone } from "./harness.js";

for (const [name, outcomes, accepted] of [
  ["retry codes take precedence over display text", ["disconnected", "offline", "ok"], true],
  ["a first offline answer fails immediately", ["this Mac is offline"], false],
  ["a disconnect stays uncertain while the Mac is offline", ["this Mac went offline", "this Mac is offline", "ok"], true],
  ["a network failure stays uncertain while the Mac is offline", ["network", "this Mac is offline", "ok"], true],
  ["a proxy's gateway error stays uncertain", ["gateway", "ok"], true],
  ["a pending call keeps waiting while the Mac is offline", ["pending", "this Mac is offline", "ok"], true],
  ["a busy Mac has not accepted the call", ["this Mac is busy; try again", "this Mac is offline"], false],
]) {
  test(name, async () => {
    const calls = [];
    const phone = await mountPhone({
      setup: ({ context }) => { context.setTimeout = queueMicrotask; },
      fetch: async (path, options, { openCall, reply }) => {
        const { data, request } = await openCall(options);
        calls.push({ path, request });
        const outcome = outcomes[calls.length - 1] ?? "unexpected retry";
        if (outcome === "network") throw new TypeError("connection lost");
        if (outcome === "gateway") return new Response("Bad Gateway", { status: 502 });
        if (outcome === "pending") return reply(data, { pending: true });
        if (outcome === "ok") return reply(data, { ok: { delivery: "run" } });
        if (["disconnected", "offline"].includes(outcome)) return Response.json({ code: outcome, error: "Unavailable" }, { status: 400 });
        return Response.json({ error: outcome }, { status: 503 });
      },
    });
    try {
      phone.links.set("mac", phone.link);
      const sending = phone.call("mac", "send_message", { text: "hello" });
      if (accepted) {
        expect(await sending).toEqual({ delivery: "run" });
      } else {
        await expect(sending).rejects.toThrow("This computer is offline");
      }
    } finally {
      await phone.close();
    }
    expect(calls).toHaveLength(outcomes.length);
    const { op } = calls[0].request;
    expect(op).toMatch(/.+/);
    for (const { path, request } of calls) {
      expect(path).toBe("/api/call/mac");
      expect(request).toMatchObject({ op, tool: "send_message", args: { text: "hello" } });
    }
  });
}
