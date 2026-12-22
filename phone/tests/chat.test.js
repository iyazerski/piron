import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { mountPhone } from "./harness.js";

function bootMac(phone) {
  phone.links.set("mac", phone.link);
  phone.store.machines = [{ id: "mac", name: "Mac", status: { online: true } }];
  phone.route();
}

test("changed files opens the selected folded diff, not a matching basename", async () => {
  const patch = "diff --git a/src/lib.rs b/src/lib.rs\n@@ -1,401 +0,0 @@\n" + "-line\n".repeat(401)
    + "diff --git a/tests/lib.rs b/tests/lib.rs\n@@ -1 +1,400 @@\n-old\n" + "+line\n".repeat(400)
    + "diff --git a/new file.txt b/new file.txt\n--- /dev/null\n+++ b/new file.txt\t\n@@ -0,0 +1 @@\n+added\n";
  const phone = await mountPhone({
    url: "https://relay.example/#/m/mac/chat/test/changes/1",
    fetch: async (path, options, { openCall, reply }) => {
      if (path.startsWith("/api/watch/")) return new Promise(() => {});
      const { data } = await openCall(options);
      return reply(data, { ok: { patch } });
    },
  });
  try {
    bootMac(phone);
    const { document } = phone;
    await phone.waitFor(() => document.querySelector(".dfile"));
    const [first, second] = document.querySelectorAll(".dfile");
    expect(second.open).toBe(false);
    document.querySelector('[aria-label="Show changed files"]').click();
    expect([...document.querySelectorAll(".sheet summary")].map(el => el.textContent)).toEqual(["src", "tests"]);
    const target = document.querySelector('[aria-label="tests/lib.rs"]');
    expect(target.querySelector(".plus").textContent).toBe("+400");
    expect(target.querySelector(".minus").textContent).toBe("−1");
    expect(document.querySelector('[aria-label="src/lib.rs"] .plus')).toBeNull();
    expect(document.querySelector('[aria-label="new file.txt"] .plus').textContent).toBe("+1");
    expect(document.querySelector('[aria-label="new file.txt"] .minus')).toBeNull();
    expect(first.querySelector(".plus")).toBeNull();
    target.click();
    expect(first.open).toBe(false);
    expect(second.open).toBe(true);
    expect(second.querySelectorAll(".dl")).toHaveLength(401);
  } finally {
    await phone.close();
  }
});

test("a chat its Mac can't open shows why without asking again at once", async () => {
  let watches = 0;
  const phone = await mountPhone({
    url: "https://relay.example/#/m/mac/chat/test",
    fetch: async (path, options, { openCall, reply }) => {
      if (path.startsWith("/api/watch/")) {
        watches++;
        return new Response('data: {"error":"no such chat"}\n\n');
      }
      const { data } = await openCall(options);
      return reply(data, { ok: {} });
    },
  });
  try {
    bootMac(phone);
    const banner = () => [...phone.document.querySelectorAll(".offline:not(.hide)")].map(el => el.textContent);
    await phone.waitFor(() => banner().includes("no such chat"));
    await Bun.sleep(600);
    expect(watches).toBe(1);
    expect(banner()).toEqual(["no such chat"]);
  } finally {
    await phone.close();
  }
});

test("Codemode keeps helper code out of headers and shows nested calls", async () => {
  const subject = 'define("verify", async () => tools.background_job({action:"start",title:"Test",command:"cargo test",timeout_seconds:300}))';
  const script = { kind: "tool", name: "codemode", state: "done" };
  const phone = await mountPhone({
    url: "https://relay.example/#/m/mac/chat/test",
    fetch: async (path, options, { openCall, reply, watch }) => {
      if (path.startsWith("/api/watch/")) return watch(path, options, {
        reset: true, chat: { id: "test", name: "Tools", cwd: "/tmp", status: "idle" },
        ids: ["a"], turnChanges: [], queued: [], olderRemaining: 0,
        messages: [{ id: "a", role: "assistant", status: "complete", parts: [
          { ...script, id: "d", subject, calls: [] },
          { ...script, id: "list", subject: "return use()", calls: [] },
          { ...script, id: "u", calls: [{ name: "background_job", state: "done", subject: "cargo test" }] },
        ] }],
      });
      const { data } = await openCall(options);
      return reply(data, { ok: {} });
    },
  });
  try {
    bootMac(phone);
    const { document } = phone;
    await phone.waitFor(() => document.querySelector(".tools"));
    document.querySelector(".tools > button").click();
    const [definition, list, call] = document.querySelectorAll(".tools .nested");
    expect(definition.querySelector("button").textContent).toBe("Codemode");
    definition.querySelector("button").click();
    expect(definition.querySelector(".script").textContent).toBe(subject);
    expect(list.querySelector("button").textContent).toBe("Codemode");
    expect(call.querySelector("button").textContent).toBe("Codemode");
    expect(call.querySelector(".children .verb").textContent).toBe("Background");
    expect(call.querySelector(".children .arg").textContent).toBe("· cargo test");
  } finally {
    await phone.close();
  }
});

test("phone streams mono PCM, flushes the last samples and appends the transcript", async () => {
  const calls = [];
  const first = Promise.withResolvers();
  let stopped = false;
  const phone = await mountPhone({
    url: "https://relay.example/#/m/mac/chat/test",
    setup({ window }) {
      const track = { stop() { stopped = true; } };
      Object.defineProperty(window.navigator, "mediaDevices", { value: {
        getUserMedia: async () => ({ getTracks: () => [track], getAudioTracks: () => [track] }),
      } });

      // Run the actual worklet with a synthetic microphone, including a partial final block.
      const { port1, port2 } = new MessageChannel();
      let Processor;
      window.AudioContext = class {
        constructor({ sampleRate }) { this.sampleRate = sampleRate; }
        resume() {}
        close() { port1.close(); port2.close(); }
        audioWorklet = {
          addModule: path => runInNewContext(readFileSync(new URL("../src" + path, import.meta.url), "utf8"), {
            sampleRate: this.sampleRate,
            AudioWorkletProcessor: class { port = port2; },
            registerProcessor(name, processor) { Processor = processor; },
          }),
        };
        createMediaStreamSource() {
          return { connect(node) {
            node.processor.process([[new Float32Array(32000).fill(0.5)]]);
            node.processor.process([[Float32Array.of(-1.1, 0, 1.1)]]);
          } };
        }
      };
      window.AudioWorkletNode = class {
        port = port1;
        processor = new Processor();
      };
    },
    fetch: async (path, options, { openCall, reply }) => {
      if (path.startsWith("/api/watch/")) return new Promise(() => {});
      const { data, request } = await openCall(options);
      if (request.tool.includes("dictation")) calls.push(request);
      if (request.tool === "dictation_audio") first.resolve();
      if (request.tool === "start_dictation") return reply(data, { ok: "recording" });
      if (request.tool === "finish_dictation") return reply(data, { ok: { text: "Fix Piron." } });
      return reply(data, { ok: {} });
    },
  });
  try {
    bootMac(phone);
    const input = phone.document.querySelector("textarea");
    input.value = "Now";
    const mic = phone.document.querySelector('[aria-label="Dictate"]');
    mic.click();
    await first.promise;
    mic.click();
    await phone.waitFor(() => input.value === "Now Fix Piron.");
    expect(stopped).toBe(true);
    const pcm = new Int16Array(32000).fill(16384);
    expect(calls).toEqual([
      { tool: "start_dictation", args: { chat: "test" } },
      { tool: "dictation_audio", args: { session: "recording", sequence: 0, data: new Uint8Array(pcm.buffer).toBase64() } },
      { tool: "dictation_audio", args: { session: "recording", sequence: 1, data: "AIAAAP9/" } },
      { tool: "finish_dictation", args: { session: "recording", sequence: 2, sampleRate: 16000 } },
    ]);
  } finally { await phone.close(); }
});

test("disabled dictation keeps the mic visible without requesting permission", async () => {
  const phone = await mountPhone({
    url: "https://relay.example/#/m/mac/chat/test",
    fetch: async (path, options, { openCall, reply }) => {
      if (path.startsWith("/api/watch/")) return new Promise(() => {});
      const { data, request } = await openCall(options);
      return reply(data, request.tool === "start_dictation"
        ? { error: "Enable Dictation in Settings → General on your computer first." } : { ok: {} });
    },
  });
  try {
    bootMac(phone);
    const mic = phone.document.querySelector('[aria-label="Dictate"]');
    mic.click();
    await phone.waitFor(() => phone.document.body.textContent.includes("Settings → General"));
    expect(mic.disabled).toBe(false);
  } finally { await phone.close(); }
});

for (const [outcome, result] of [
  ["opens the chat", { ok: { chatId: "chat", text: "Build a clock" } }],
  ["restores a failed draft", { error: "pi couldn't start" }],
  ["restores unsent text in the created chat", { ok: { chatId: "chat", sendError: "model unavailable" } }],
]) {
  test(`new chat shows its first message while starting, then ${outcome}`, async () => {
    const creation = Promise.withResolvers();
    const calls = [];
    const phone = await mountPhone({
      url: "https://relay.example/#/new",
      fetch: async (path, options, { openCall, reply }) => {
        if (path.startsWith("/api/watch/")) return new Promise(() => {});
        expect(path).toBe("/api/call/mac");
        const { data, request } = await openCall(options);
        calls.push(request);
        const replies = { get_settings: {}, list_projects: { projects: [] }, list_models: { models: [] }, composer_info: {} };
        const result = request.tool === "create_chat" ? await creation.promise : { ok: replies[request.tool] };
        return reply(data, result);
      },
    });
    try {
      const { window, document } = phone;
      bootMac(phone);
      const view = document.querySelector(".view");
      const textarea = view.querySelector('[aria-label="Message"]');
      const send = view.querySelector('[aria-label="Send"]');
      textarea.value = "Build a clock";
      textarea.dispatchEvent(new window.Event("input"));
      send.click();

      expect(view.querySelector(".msg.user .bubble")?.textContent).toBe("Build a clock");
      expect(view.querySelector(".hero:not(.hide)")).toBeNull();
      expect(view.querySelector(".working:not(.hide)")?.textContent).toContain("Starting chat");
      expect(textarea.value).toBe("");
      expect(textarea.disabled).toBe(true);
      expect(send.disabled).toBe(true);
      send.click();

      // Wait for the routed view too: happy-dom fires hashchange after other mutations.
      const finished = phone.waitFor(() => result.error
        ? document.querySelector(".toast")
        : document.querySelector("#app .view:not(.leave)") !== view);
      creation.resolve(result);
      await finished;

      expect(calls.filter(c => c.tool === "create_chat")).toHaveLength(1);
      if (result.error) {
        expect(window.location.hash).toBe("#/new");
        expect(view.querySelector(".msg.user")).toBeNull();
        expect(view.querySelector(".working:not(.hide)")).toBeNull();
        expect(view.querySelector(".hero:not(.hide)")).not.toBeNull();
        expect(textarea.value).toBe("Build a clock");
        expect(textarea.disabled).toBe(false);
        expect(send.disabled).toBe(false);
        expect(document.querySelector(".toast").textContent).toContain("pi couldn't start");
      } else {
        expect(window.location.hash).toBe("#/m/mac/chat/chat");
        const opened = document.querySelector("#app .view:not(.leave)");
        expect(opened).not.toBe(view);
        if (result.ok.sendError) {
          expect(opened.querySelector('[aria-label="Message"]').value).toBe("Build a clock");
          expect(document.querySelector(".toast").textContent).toContain(result.ok.sendError);
        } else {
          expect(opened.querySelector(".msg.user .bubble")?.textContent).toBe("Build a clock");
        }
      }
    } finally {
      await phone.close();
    }
  });
}

test("the project in the heading scopes file mentions in the first message", async () => {
  const sent = Promise.withResolvers();
  const searches = [];
  const phone = await mountPhone({
    url: "https://relay.example/#/new",
    fetch: async (path, options, { openCall, reply }) => {
      const { data, request } = await openCall(options);
      if (request.tool === "create_chat") {
        sent.resolve(request.args);
        return new Promise(() => {});
      }
      if (request.tool === "search_files") searches.push(request.args);
      const replies = {
        list_projects: { projects: [{ id: "/clock", name: "Clock" }] },
        list_models: { models: [] },
        search_files: ["src/My file.rs", "tests/my`test.rs"],
      };
      return reply(data, { ok: replies[request.tool] || {} });
    },
  });
  try {
    const { document, window } = phone;
    phone.store.chats = [{ machine: "mac", project: { id: "/clock" } }];
    bootMac(phone);
    await phone.waitFor(() => document.querySelector(".hero .project-chip")?.textContent.includes("Clock"));
    expect(document.querySelector(".hero").textContent).toBe("What are we building in Clock");
    expect(document.querySelector(".composer-foot .project-chip")).toBeNull();
    const field = document.querySelector('[aria-label="Message"]');
    expect(field.placeholder).toBe("Ask anything, @ for files, $ or / for skills");
    field.value = "Check @my now";
    field.setSelectionRange(9, 9);
    field.dispatchEvent(new window.Event("input"));
    field.dispatchEvent(new window.KeyboardEvent("keydown", { key: "Enter", cancelable: true }));
    await phone.waitFor(() => document.querySelector('[aria-label="Files"] [role="option"]'));
    expect(searches).toEqual([{ project: "/clock", query: "my" }]);
    const rows = document.querySelectorAll('[role="option"]');
    expect(rows[0].textContent).toContain("My file.rs");
    expect(rows[0].textContent).toContain("src/");
    rows[0].click();
    expect(field.value).toBe("Check @`src/My file.rs` now");
    expect(field.selectionStart).toBe(field.value.indexOf("now"));
    document.querySelector('[aria-label="Send"]').click();
    expect(await sent.promise).toMatchObject({ project: "/clock", prompt: "Check @`src/My file.rs` now" });
  } finally {
    await phone.close();
  }
});

test("chat completions ignore stale file matches and pick skills with / or $", async () => {
  const slow = Promise.withResolvers(), started = Promise.withResolvers();
  const phone = await mountPhone({
    url: "https://relay.example/#/m/mac/chat/test",
    fetch: async (path, options, { openCall, reply }) => {
      if (path.startsWith("/api/watch/")) return new Promise(() => {});
      const { data, request } = await openCall(options);
      if (request.tool === "search_files") {
        started.resolve(request.args);
        await slow.promise;
        return reply(data, { ok: ["old.rs"] });
      }
      if (request.tool === "list_skills") return reply(data, { ok: { skills: [
        { name: "preview", ref: "$preview" }, { name: "review", ref: "$review" },
      ] } });
      return reply(data, { ok: {} });
    },
  });
  try {
    const { document, window } = phone;
    bootMac(phone);
    const field = document.querySelector('[aria-label="Message"]');
    field.focus();
    const type = text => {
      field.value = text;
      field.dispatchEvent(new window.Event("input"));
    };
    type("Please @old");
    expect(await started.promise).toEqual({ chat: "test", query: "old" });
    type("Please /rev");
    const skill = () => document.querySelector('[aria-label="Skills"]:not(.hide) [role="option"]');
    await phone.waitFor(skill);
    slow.resolve();
    await Bun.sleep(20);
    expect(skill().textContent).toBe("review");
    skill().click();
    expect(field.value).toBe("Please $review ");
    type(field.value + "and $pre");
    await phone.waitFor(skill);
    field.dispatchEvent(new window.KeyboardEvent("keydown", { key: "Tab", cancelable: true }));
    expect(field.value).toBe("Please $review and $preview ");
    type("me@example.com https://example.com/review");
    expect(document.querySelector('[role="listbox"]:not(.hide)')).toBeNull();
  } finally {
    await phone.close();
  }
});

test("a slow Mac can't replace the new chat's project after switching Macs", async () => {
  const slow = Promise.withResolvers();
  const phone = await mountPhone({
    url: "https://relay.example/#/new",
    fetch: async (path, options, { openCall, reply }) => {
      const { data, request } = await openCall(options);
      if (request.tool !== "list_projects") return reply(data, { ok: {} });
      if (path === "/api/call/work") {
        await slow.promise;
        return reply(data, { ok: { projects: [] } });
      }
      return reply(data, { ok: { projects: [{ id: "/clock", name: "Clock" }] } });
    },
  });
  try {
    const { document } = phone;
    phone.store.machines = ["work", "home"].map(id => ({ id, name: id, status: { online: true } }));
    for (const m of phone.store.machines) phone.links.set(m.id, phone.link);
    phone.store.chats = [{ machine: "home", project: { id: "/clock" } }];
    phone.route();
    document.querySelector(".project-chip").click();
    [...document.querySelectorAll(".item-row")].find(row => row.textContent === "home").click();
    const selected = () => document.querySelector(".project-chip").textContent;
    await phone.waitFor(() => selected().includes("Clock"));
    slow.resolve();
    await Bun.sleep(20);
    expect(selected()).toContain("Clock");
  } finally {
    await phone.close();
  }
});

test("an idle chat refreshes the ring when the desktop changes the window", async () => {
  const frame = {
    chat: { id: "test", cwd: "/tmp", status: "idle" },
    ids: [], messages: [], queued: [], turnChanges: [], olderRemaining: 0,
  };
  let limit = 128000;
  const changed = Promise.withResolvers();
  const phone = await mountPhone({
    url: "https://relay.example/#/m/mac/chat/test",
    fetch: async (path, options, { openCall, reply, watch }) => {
      if (path.startsWith("/api/watch/")) return watch(path, options, { ...frame, reset: true }, changed.promise);
      const { data, request } = await openCall(options);
      const ok = request.tool === "composer_info" ? { contextUsage: { tokens: 182900, window: limit } } : {};
      return reply(data, { ok });
    },
  });
  try {
    const ring = () => phone.document.querySelector(".ctx")?.textContent;
    bootMac(phone);
    await phone.waitFor(() => ring() === "143%");
    limit = 300000;
    changed.resolve({ ...frame, contextWindowChanged: true });
    await phone.waitFor(() => ring() === "61%");
    expect(phone.document.querySelector(".ctx").style.color).toBe("var(--secondary)");
  } finally {
    await phone.close();
  }
});

test("chat details show PR states, the context used, and the provider's usage limits", async () => {
  const details = {
    compactions: 0,
    pullRequests: [
      { url: "https://github.com/acme/repo/pull/7", label: "acme/repo #7", state: "merged" },
      { url: "https://bitbucket.org/acme/web/pull-requests/3", label: "acme/web #3", state: null },
    ],
    spent: { tokens: 2_000_000, cost: 0.5 }, changes: null,
    contextUsage: { tokens: 1500, window: 10000 },
    quota: [
      { label: "5h", used: 0.12, resetsAt: Date.now() + 3 * 3600_000 + 60_000 },
      { label: "Week", used: 0.8, resetsAt: Date.now() + 5 * 86400_000, spent: 160, limit: 200 },
    ],
  };
  const phone = await mountPhone({
    url: "https://relay.example/#/m/mac/chat/test/details",
    fetch: async (path, options, { openCall, reply }) => {
      if (path.startsWith("/api/watch/")) return new Promise(() => {});
      const { data, request } = await openCall(options);
      return reply(data, { ok: request.tool === "chat_details" ? details : {} });
    },
  });
  try {
    const { document } = phone;
    const drawn = phone.waitFor(() => document.querySelector(".limit"));
    bootMac(phone);
    await drawn;
    expect([...document.querySelectorAll(".pr-link")].map(a => [a.textContent, a.querySelector(".pr-state")?.getAttribute("class")]))
      .toEqual([["acme/repo #7", "i pr-state merged"], ["acme/web #3", undefined]]);
    const limits = [...document.querySelectorAll(".limit")];
    expect(limits.map(l => [...l.querySelectorAll(".limit-head span")].map(s => s.textContent))).toEqual([["5h", "12% used"], ["Week", "$160.00 of $200.00"]]);
    expect(limits[0].querySelector("p").textContent).toBe("Resets in 3h");
    expect(limits[1].querySelector("p").textContent).toStartWith("Resets ");
    expect(limits[1].querySelector(".meter > div").style.width).toBe("80%");
    expect(limits[1].querySelector(".meter > div").style.background).toBe("var(--warning)");
    expect([...document.querySelectorAll(".chat-details h2")].at(-1).textContent).toBe("Current session");
    expect([...document.querySelectorAll(".chat-details p")].at(-1).textContent).toBe("0 compactions · 1.5k/10k context · $0.50");
  } finally {
    await phone.close();
  }
});

test("user and agent skill mentions share styling without becoming links on the phone", async () => {
  const source = "Use $review and $team:lint: with **$bold_skill**, $5 and `$literal` and [site $linked](https://example.org).\n\n```\n$block\n```";
  const calls = [];
  const phone = await mountPhone({
    url: "https://relay.example/#/m/mac/chat/test",
    fetch: async (path, options, { openCall, reply, watch }) => {
      if (path.startsWith("/api/watch/")) {
        return watch(path, options, {
          reset: true, chat: { id: "test", name: "Skills", cwd: "/tmp", status: "idle" },
          ids: ["user", "assistant"], turnChanges: [], queued: [], olderRemaining: 0,
          messages: ["user", "assistant"].map(role => ({
            id: role, role, status: "complete", createdAt: 0, endedAt: 0,
            parts: [{ kind: "text", text: source }],
          })),
        });
      }
      const { data, request } = await openCall(options);
      calls.push(request.tool);
      const replies = { get_settings: {}, list_models: { models: [] }, composer_info: {} };
      return reply(data, { ok: replies[request.tool] });
    },
  });
  try {
    const { window, document } = phone;
    const drawn = phone.waitFor(() => document.querySelector(".msg.assistant .skill-mention"));
    bootMac(phone);
    await drawn;
    for (const role of ["user", "assistant"]) {
      const message = document.querySelector(`.msg.${role}`);
      const mentions = [...message.querySelectorAll(".skill-mention")];
      expect(mentions.map(node => node.textContent)).toEqual(["$review", "$team:lint", "$bold_skill"]);
      expect(message.querySelector("code").textContent).toBe("$literal");
      expect(message.querySelector("pre code").textContent).toBe("$block");
      expect(message.querySelector("a").textContent).toBe("site $linked");
      expect(mentions.every(node => node.tagName === "SPAN" && !node.hasAttribute("tabindex"))).toBe(true);
      const before = calls.length;
      mentions[0].click();
      expect(calls).toHaveLength(before);
      expect(window.location.hash).toBe("#/m/mac/chat/test");
    }
  } finally {
    await phone.close();
  }
});

test("model selector opens the effort card, drills into searchable models, and updates reasoning", async () => {
  const models = [
    { id: "anthropic/claude-sonnet-4-5", label: "Claude Sonnet 4.5", reasoningLevels: ["off", "low", "medium", "high", "xhigh"] },
    { id: "openai/gpt-5", label: "GPT-5", reasoningLevels: ["low", "medium", "high"] },
    { id: "bifrost/fast", reasoningLevels: ["off"] },
  ];
  let current = { model: "anthropic/claude-sonnet-4-5", reasoning: "medium" };
  const modelCalls = [];
  const phone = await mountPhone({
    url: "https://relay.example/#/m/mac/chat/test",
    fetch: async (path, options, { openCall, reply, watch }) => {
      if (path.startsWith("/api/watch/")) {
        return watch(path, options, {
          reset: true, chat: { id: "test", name: "Models", cwd: "/tmp", status: "idle" },
          ids: [], turnChanges: [], queued: [], olderRemaining: 0, messages: [],
        });
      }
      const { data, request } = await openCall(options);
      if (request.tool === "set_chat_model") {
        modelCalls.push(request.args);
        current = {
          model: request.args.model || current.model,
          reasoning: request.args.reasoning || current.reasoning,
        };
      }
      const replies = {
        get_settings: {},
        list_models: { models, default: models[0].id, defaultReasoning: "medium" },
        composer_info: current,
        set_chat_model: current,
      };
      return reply(data, { ok: replies[request.tool] });
    },
  });
  try {
    const { window, document } = phone;
    const chipReady = phone.waitFor(() => document.querySelector(".model-chip .name")?.textContent === "Claude Sonnet 4.5");
    bootMac(phone);
    await chipReady;

    const cardReady = phone.waitFor(() => document.querySelector('#sheet-root input[type="range"]'));
    document.querySelector(".model-chip").click();
    await cardReady;

    expect(document.querySelector("#sheet-root .model-card-name").textContent).toBe("Claude Sonnet 4.5");
    expect(document.querySelector("#sheet-root .model-card-effort").textContent).toBe("Medium");
    expect(document.querySelectorAll("#sheet-root .pill-dots span")).toHaveLength(5);

    const slider = document.querySelector('#sheet-root input[type="range"]');
    expect(slider.value).toBe("2");

    slider.value = "4";
    slider.dispatchEvent(new window.Event("input"));
    expect(document.querySelector("#sheet-root .model-card-effort").textContent).toBe("X-High");
    expect(modelCalls).toHaveLength(0);

    const saved = phone.waitFor(() => document.querySelector(".model-chip .lvl")?.textContent === "X-High");
    slider.dispatchEvent(new window.Event("change"));
    await saved;
    expect(modelCalls).toEqual([{ chat: "test", reasoning: "xhigh" }]);

    document.querySelector("#sheet-root .model-card-head").click();
    const rows = [...document.querySelectorAll("#sheet-root .item-row")];
    expect(rows.map(r => [r.querySelector(".label").firstChild.textContent, r.querySelector(".sub")?.textContent])).toEqual([
      ["Claude Sonnet 4.5", "anthropic"],
      ["GPT-5", "openai"],
      ["fast", "bifrost"],
    ]);

    const search = document.querySelector("#sheet-root .model-search");
    search.value = "openai";
    search.dispatchEvent(new window.Event("input"));
    expect([...document.querySelectorAll("#sheet-root .item-row .sub")].map(n => n.textContent)).toEqual(["openai"]);

    search.value = "no-such-model";
    search.dispatchEvent(new window.Event("input"));
    expect(document.querySelector("#sheet-root .item-row")).toBeNull();
    expect(document.querySelector("#sheet-root .note")?.textContent).toBe("No matching models");

    search.value = "openai";
    search.dispatchEvent(new window.Event("input"));
    const switched = phone.waitFor(() => document.querySelector("#sheet-root .model-card-name")?.textContent === "GPT-5");
    document.querySelector("#sheet-root .item-row").click();
    await switched;
    expect(document.querySelectorAll("#sheet-root .pill-dots span")).toHaveLength(3);
  } finally {
    await phone.close();
  }
});
