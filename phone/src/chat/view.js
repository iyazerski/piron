import { catalog, levelsOf, reasoningName, shortModel } from "../data/models.js";
import { chatTitle, machineName, ready, seen, selectedMac, severalMacs, statusOf, store } from "../data/store.js";
import { call, chatStream, eventStream } from "../data/transport.js";
import { chatHash, go, offlineBanner } from "../navigation.js";
import { $, glyph, h, haptic, itemRow, reconcile, ring, sheet, tile, toast } from "../ui/components.js";
import { icon, modelMark } from "../ui/icons.js";
import { messageComposer } from "./composer.js";
import { copyText } from "./markdown.js";
import { errorBlock, messageRenderer, textOf } from "./messages.js";
import { openModelPicker } from "./model-picker.js";
import { messageQueue } from "./queue.js";

const prefs = {
  get: () => { try { return JSON.parse(localStorage.getItem("piron.new") || "{}"); } catch { return {}; } },
  set: value => localStorage.setItem("piron.new", JSON.stringify(value)),
};

function newDraft() {
  const online = ready();
  const saved = prefs.get();
  const machine = (online.find(m => m.id === selectedMac()?.id) || online.find(m => m.id === saved.machine) || online[0])?.id || null;
  return { machine, project: saved.project ?? null, model: saved.model || "", reasoning: saved.reasoning || "", projects: [] };
}

let handoff = null;

export function chatView(machine, id, fromList) {
  const isDraft = !id;
  const draft = isDraft ? newDraft() : null;
  if (isDraft) machine = draft.machine;
  const cached = store.chats?.find(c => c.id === id && c.machine === machine);
  const titleEl = h("div", { class: "t" }, isDraft ? "New chat" : cached ? chatTitle(cached) : " ");
  const subEl = h("div", { class: "s" }, " ");
  const bar = h("div", { class: "bar floating" }, h("div", { class: "bar-card glass" },
    h("button", { class: "circle", "aria-label": "Back", onclick: () => { haptic(5); fromList ? history.back() : go("#/"); } }, icon("back")),
    h("div", { class: "grow" }, titleEl, subEl),
    !isDraft && h("a", { class: "circle", "aria-label": "Chat details", href: `${chatHash(machine, id)}/details` }, icon("info")),
    isDraft ? h("div", { class: "circle" }) : h("button", { class: "circle", "aria-label": "More", onclick: () => menu() }, icon("more"))));
  const older = h("button", { class: "older hide", onclick: () => loadEarlier() }, "Load earlier messages");
  const started = !isDraft && handoff?.chat === id ? handoff.text : null;
  if (started) handoff = null;
  const msgs = h("div", { class: `msgs${isDraft ? " blank" : ""}` }, older,
    isDraft ? h("div", { class: "hero" }, machine ? "What are we building?" : "No Mac is ready")
      : started ? null
      : [h("div", { class: "skeleton", style: { margin: "0", alignSelf: "flex-end", width: "60%" } }), h("div", { class: "skeleton", style: { margin: "0", height: "120px" } })]);
  const secs = h("span", { class: "secs" });
  const workLabel = h("span", { class: "shimmer" }, "Working");
  const working = h("div", { class: "working hide" }, glyph("trail"), workLabel, secs);
  const questionSlot = h("div");
  msgs.append(working, questionSlot);
  const scroll = h("div", { class: "scroll" }, msgs);
  const jump = h("button", { class: "jump glass", "aria-label": "Scroll to bottom", onclick: () => toBottom(true) }, icon("back"));
  const modelChip = h("button", { class: "model-chip", "aria-label": "Model", onclick: () => modelSheet() });
  const meta = h("div", { class: "composer-meta" });
  const ctxSlot = h("div", { class: "ctx-slot" });
  const footer = h("div", { class: "composer-foot hide" }, meta, ctxSlot);
  const api = (tool, args = {}) => call(machine, tool, { chat: id, ...args });
  const isWorking = () => ["working", "awaitingInput"].includes(statusOf(chat));
  const composer = messageComposer({
    id, draft, currentMac: () => machine, modelChip, isWorking,
    send: isDraft ? create : send,
    interrupt: async () => { await api("interrupt_chat"); feed.now(); },
  });
  const queuePanel = messageQueue({ api, refresh: () => feed.now(), withSkillRefs: composer.withSkillRefs, isWorking });
  const dock = h("div", { class: "dock" }, jump, composer.skillMenu, h("div", { class: "dock-base" },
    queuePanel.el, composer.el,
    footer));
  const offline = offlineBanner();
  const macOffline = h("div", { class: "offline glass hide" });
  const elsewhere = h("div", { class: "offline glass hide" }, icon("alert"), "Open in a terminal",
    h("button", { class: "open", onclick: () => takeOver() }, "Take over"));
  const el = h("div", { class: "view" }, scroll, bar, offline.el, macOffline, elsewhere, dock);
  const dockSize = new ResizeObserver(() => el.style.setProperty("--dock", `${dock.offsetHeight}px`));
  dockSize.observe(dock);

  let chat = null, read = null, frame = null, ids = [], keepAnchor = false, pending = [];
  const feedMessages = new Map();
  let before = [], beforeChanges = [];
  let info = null, infoFor = "", infoAt = 0;
  const rendered = new Map();
  const { userBubble, assistantMessage } = messageRenderer({ chatUrl: chatHash(machine, id), openImage, isWorking });
  let expandTools = false;
  if (machine) {
    call(machine, "get_settings").then(s => {
      if (gone || !!s.expandTools === expandTools) return;
      expandTools = !!s.expandTools;
      if (read) drawMessages();
    }, () => {});
  }
  let questionId = null;
  if (started) {
    const bubble = userBubble({ parts: [{ kind: "text", text: started }] }, true);
    pending.push({ text: started, el: bubble });
    msgs.insertBefore(bubble, working);
  }

  const nearBottom = () => scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight < 120;
  const toBottom = smooth => scroll.scrollTo({ top: scroll.scrollHeight, behavior: smooth ? "smooth" : "auto" });
  scroll.addEventListener("scroll", () => jump.classList.toggle("on", !nearBottom()), { passive: true });

  async function send({ text, images, parts }) {
    const bubble = userBubble({ parts }, true);
    pending.push({ text, el: bubble });
    msgs.insertBefore(bubble, working);
    toBottom(true);
    try {
      const sent = await api("send_message", images.length ? { text, images } : { text });
      for (const item of pending) if (item.el === bubble) item.text = sent.text;
      if (sent.delivery === "queued" || sent.delivery === "handled") {
        bubble.remove();
        pending = pending.filter(p => p.el !== bubble);
      }
      feed.now();
    } catch (e) {
      bubble.remove();
      pending = pending.filter(p => p.el !== bubble);
      throw e;
    }
  }

  async function takeOver() {
    if (!confirm("Take over this chat? Quit pi in the terminal first, or both will write to it.")) return;
    haptic(10);
    try {
      await api("take_over_chat", {});
      elsewhere.classList.add("hide");
      feed.now();
    } catch (e) {
      toast({ title: "Not taken over", body: e.message, kind: "error" });
    }
  }

  function menu() {
    haptic(5);
    sheet(close => [
      h("h2", {}, chat ? chatTitle(chat) : "Chat"),
      chat && h("div", { class: "note", style: { marginTop: "-8px" } },
        [shortModel(chat.model), chat.reasoning, chat.project?.name, chat.branch, severalMacs() && machineName(machine)].filter(Boolean).join(" · ")),
      h("div", { class: "group" },
        isWorking() && itemRow({ iconName: "stop", label: "Stop the agent", cls: "danger", onclick: () => { close(); composer.stop(); } }),
        itemRow({ iconName: "edit", label: "Rename", onclick: renameSheet }),
        chat && itemRow({ iconName: "copy", label: "Copy Chat ID", onclick: () => { close(); copyText(chat.id); toast({ title: "Chat ID copied", kind: "done", timeout: 1800 }); } }),
        itemRow({ iconName: "trash", label: "Delete", cls: "danger", onclick: deleteSheet })),
    ]);
  }

  function deleteSheet() {
    haptic(5);
    sheet(close => {
      const remove = h("button", { class: "btn danger full", style: { marginTop: "12px" }, onclick: async () => {
        remove.disabled = true;
        try {
          await api("delete_chat");
          const toList = () => location.replace("#/");
          if (history.state?.sheet) addEventListener("popstate", toList, { once: true });
          else toList();
          close();
        } catch (e) { toast({ title: "Couldn't delete", body: e.message, kind: "error" }); remove.disabled = false; }
      } }, "Delete");
      const title = chat ? chatTitle(chat).replace(/\s+/g, " ").trim() : "";
      const what = title ? `“${title.length > 80 ? `${title.slice(0, 80).trimEnd()}…` : title}”` : "This chat";
      return [
        h("h2", {}, "Delete this chat?"),
        h("div", { class: "note" }, `${what} and its pi session are deleted for good. If its agent is working, it stops.`),
        remove,
      ];
    });
  }

  function renameSheet() {
    haptic(5);
    sheet(close => {
      const field = h("input", { class: "field", maxlength: 200, enterkeyhint: "done" });
      field.value = chat ? chatTitle(chat) : "";
      const save = h("button", { class: "btn solid full", style: { marginTop: "12px" }, onclick: async () => {
        const title = field.value.trim();
        if (!title) return;
        save.disabled = true;
        try {
          await api("rename_chat", { title });
          close();
          feed.now();
        } catch (e) { toast({ title: "Couldn't rename", body: e.message, kind: "error" }); save.disabled = false; }
      } }, "Save");
      field.addEventListener("keydown", e => e.key === "Enter" && save.click());
      setTimeout(() => field.focus(), 250);
      return [h("h2", {}, "Rename"), field, save];
    });
  }

  function openImage(m, index) {
    haptic(4);
    const head = h("h2", {}, `Image ${index + 1}`);
    sheet((close, fill) => {
      api("chat_image", { message: m.id, index }).then(img => fill([head, h("img", { class: "shot", src: `data:${img.mimeType};base64,${img.data}` })]),
        e => fill([head, h("div", { class: "note" }, e.message)]));
      return [head, h("div", { class: "note" }, "Loading…")];
    });
  }

  function drawMessages() {
    const stick = nearBottom() || !rendered.size;
    const anchor = keepAnchor ? scroll.scrollHeight - scroll.scrollTop : null;
    const firstPaint = !rendered.size;
    const nodes = [];
    const last = read.messages[read.messages.length - 1];
    let startedAt = null;
    for (const m of read.messages) {
      if (m.role === "system") continue;
      if (m.role === "user") startedAt = m.createdAt;
      const isLast = m === last;
      const changes = m.role === "assistant" && (!isLast || (!isWorking() && !read.pendingInput))
        ? read.turnChanges.find(t => t.after === m.id) : null;
      const sig = JSON.stringify([m.parts, m.status, isLast && isWorking(), expandTools, startedAt, m.endedAt, changes]);
      let entry = rendered.get(m.id);
      if (!entry || entry.sig !== sig) {
        const node = m.role === "user" ? userBubble(m) : assistantMessage(m, isLast, startedAt, changes, expandTools);
        if (!entry && !firstPaint) node.classList.add("new");
        entry = { sig, node };
        rendered.set(m.id, entry);
      }
      nodes.push(entry.node);
    }
    pending = pending.filter(p => {
      const landed = read.messages.some(m => m.role === "user" && textOf(m).trim() === p.text);
      if (landed) p.el.remove();
      return !landed;
    });
    const queue = [...(read.run?.steering || []), ...(read.run?.followUp || [])];
    for (const p of pending) p.el.classList.toggle("queued", queue.includes(p.text));
    const others = queue.filter(text => !pending.some(p => p.text === text)).map(queuedBubble);
    for (const text of queuedBubbles.keys()) if (!queue.includes(text)) queuedBubbles.delete(text);
    const failure = read.failure && !read.messages.some(m => m.parts.some(p => p.kind === "error" && p.error === read.failure))
      ? errorBlock(read.failure, 1, "ended", false) : null;
    reconcile(msgs, [older, ...nodes, ...(failure ? [failure] : []), ...pending.map(p => p.el), ...others, working, questionSlot]);
    older.classList.toggle("hide", !read.olderRemaining);
    drawWorking();
    drawQuestion(read.pendingInput);
    queuePanel.update(read.queued || []);
    if (anchor != null) { scroll.scrollTop = scroll.scrollHeight - anchor; keepAnchor = false; }
    else if (stick) toBottom(!firstPaint);
  }

  const queuedBubbles = new Map();
  function queuedBubble(text) {
    if (!queuedBubbles.has(text)) {
      const el = userBubble({ parts: [{ kind: "text", text }] }, true);
      el.classList.add("queued");
      queuedBubbles.set(text, el);
    }
    return queuedBubbles.get(text);
  }

  function drawWorking() {
    const last = read?.messages[read.messages.length - 1];
    const quiet = !last || last.role === "user"
      || !last.parts.some(p => p.kind === "text" || (p.kind === "tool" && p.state === "running"));
    const { retry, compacting } = read?.run || {};
    working.classList.toggle("hide", !(isWorking() && (quiet || retry || compacting)));
    if (retry) {
      const left = retry.at ? Math.max(0, Math.round((Date.parse(retry.at) - Date.now()) / 1000)) : 0;
      workLabel.textContent = `Retry ${retry.attempt} of ${retry.maxAttempts}${left ? ` in ${left}s` : ""}`;
      working.title = retry.error || "";
      secs.textContent = "";
      return;
    }
    workLabel.textContent = compacting ? "Compacting context" : "Working";
    working.title = "";
    const since = read.messages.findLast(m => m.role === "user")?.createdAt;
    secs.textContent = since ? `${Math.max(0, Math.round((Date.now() - since) / 1000))}s` : "";
  }
  let gone = false, modelsPromise = null, redrawModels = null;
  const clock = setInterval(() => {
    if (read && isWorking()) drawWorking();
    if (!document.hidden) refreshModels();
  }, 1000);

  function refreshModels(force = false) {
    if (!machine) return;
    const entry = catalog(machine, force);
    if (modelsPromise === entry.promise) return;
    modelsPromise = entry.promise;
    const from = machine, previousDefault = entry.default;
    entry.promise.then(models => {
      if (gone || from !== machine) return;
      const previousModel = draft?.model;
      if (isDraft) fitDraft(models);
      if (isDraft && (previousModel !== draft.model || previousDefault !== entry.default)) loadInfo();
      drawInfo();
      redrawModels?.();
    }, error => { if (!gone) console.warn("list_models", error); });
  }

  function drawQuestion(input) {
    if (!input) { questionSlot.replaceChildren(); questionId = null; return; }
    if (questionId === input.id) return;
    questionId = input.id;
    haptic([12, 40, 12]);
    const buttons = [];
    const answer = async reply => {
      buttons.forEach(b => (b.disabled = true));
      haptic(10);
      try {
        await api("respond_to_input", { id: input.id, ...reply });
        feed.now();
      } catch (e) { toast({ title: "Not sent", body: e.message, kind: "error" }); buttons.forEach(b => (b.disabled = false)); }
    };
    const choice = (label, reply) => {
      const btn = h("button", { class: "opt", onclick: () => answer(reply) }, h("span", {}, label));
      buttons.push(btn);
      return btn;
    };
    let body;
    if (input.dialog === "select") body = h("div", { class: "opts" }, input.options.map(o => choice(o, { value: o })));
    else if (input.dialog === "confirm") body = h("div", { class: "opts" }, choice("Yes", { confirmed: true }), choice("No", { confirmed: false }));
    else {
      const field = h("textarea", { class: "field", rows: input.dialog === "editor" ? 3 : 1, placeholder: "Your answer" });
      field.value = input.prefill || "";
      const submit = h("button", { class: "btn solid full", style: { marginTop: "12px" }, onclick: () => answer({ value: field.value }) }, "Submit");
      buttons.push(submit);
      body = [field, submit];
    }
    questionSlot.replaceChildren(h("div", { class: "question" },
      h("div", { class: "head" }, glyph("dot", "var(--tone-input)"), "Needs your answer"),
      h("div", { class: "q" }, input.message ? `${input.title}: ${input.message}` : input.title), body));
    toBottom(true);
  }

  async function loadInfo() {
    infoAt = Date.now();
    try {
      if (!isDraft) info = await api("composer_info");
      else {
        const [from, project] = [machine, draft.project];
        const got = await call(from, "composer_info", project ? { project } : {});
        // The new chat's Mac or project may have changed while this loaded.
        if (from !== machine || project !== draft.project) return;
        info = got;
      }
      drawInfo();
    } catch (e) { console.warn("composer_info", e); }
  }

  const config = () => (isDraft ? draft
    : { model: info ? info.model : chat?.model, reasoning: info ? info.reasoning : chat?.reasoning });

  function drawInfo() {
    const { model, reasoning } = config();
    const entry = machine && catalog(machine);
    if (entry && !entry.ready) entry.promise.then(drawInfo, () => {});
    const label = entry?.ready?.find(m => m.id === model)?.label || shortModel(model) || "Default";
    const levels = entry?.ready ? levelsOf(entry.ready, model) : null;
    const showReasoning = reasoning && (!levels || levels.length > 1);
    modelChip.disabled = !machine;
    modelChip.replaceChildren(
      modelMark(model),
      h("span", { class: "name" }, label),
      // replaceChildren, unlike h(), prints null as "null": no level, no node.
      showReasoning ? h("span", { class: "lvl" }, reasoningName(reasoning)) : "",
      icon("chevDown", "chev"),
    );
    const project = isDraft && draft.projects.find(p => p.id === draft.project);
    const projectChip = isDraft && machine && h("button", { class: "project-chip", "aria-label": "Project", onclick: () => projectSheet() },
      tile(project || null), h("span", { class: "txt" }, project?.name || "No project"));
    if (!info) {
      meta.replaceChildren(projectChip || "");
      ctxSlot.replaceChildren();
      footer.classList.toggle("hide", !projectChip);
      return;
    }
    const usage = info.contextUsage;
    const fraction = usage?.window > 0 && usage.tokens != null ? usage.tokens / usage.window : null;
    const tone = fraction >= 0.9 ? "var(--danger)" : fraction >= 0.75 ? "var(--warning)" : "var(--secondary)";
    const left = info.checkout && h("span", { class: "branch-ref" }, icon("branch"), h("span", { class: "txt" }, info.branch || "No ref"));
    const percent = fraction == null ? "—" : `${Math.round(fraction * 100)}%`;
    const right = usage?.window > 0 && h("span", { class: "ctx", style: { color: fraction == null ? "var(--tertiary)" : tone },
      role: "img", "aria-label": `${percent} of the context window used` },
      ring(fraction || 0, tone), percent);
    meta.replaceChildren(projectChip || "", left || "");
    ctxSlot.replaceChildren(right || "");
    footer.classList.toggle("hide", !projectChip && !left && !right);
  }

  function modelSheet() {
    if (!machine) return;
    redrawModels = openModelPicker(modelChip, {
      machine, isWorking,
      selection(models) {
        if (isDraft) fitDraft(models);
        return config();
      },
      async save(change) {
        if (isDraft) {
          Object.assign(draft, change);
          const models = catalog(machine).ready;
          if (models) fitDraft(models);
          drawHeader();
          return;
        }
        const saved = await api("set_chat_model", change);
        info = { ...info, ...saved };
        prefs.set({ ...prefs.get(), machine, model: saved.model, reasoning: saved.reasoning });
        drawInfo();
      },
    });
  }

  function fitDraft(models) {
    const entry = catalog(machine);
    const previous = models.find(model => model.id === draft.model);
    const chosen = previous || models.find(model => model.id === entry.default);
    draft.model = chosen?.id || "";
    const levels = levelsOf(models, draft.model);
    const saved = previous && levels.includes(draft.reasoning) ? draft.reasoning : "";
    const normal = draft.model === entry.default ? entry.defaultReasoning : "medium";
    draft.reasoning = saved || (levels.includes(normal) ? normal : levels.includes("medium") ? "medium" : levels[0] || "");
  }

  function projectSheet() {
    haptic(5);
    sheet(close => {
      const macs = ready();
      const check = on => (on ? icon("check") : null);
      const pickMac = m => {
        close();
        if (m === machine) return;
        machine = draft.machine = m;
        Object.assign(draft, { project: null, projects: [] });
        info = null;
        loadDraft();
      };
      const pickProject = p => {
        close();
        if (p === draft.project) return;
        draft.project = p;
        info = null;
        drawHeader();
        loadInfo();
      };
      return [
        h("h2", {}, "Project"),
        macs.length > 1 && h("div", { class: "group-label" }, "Mac"),
        macs.length > 1 && h("div", { class: "group" }, macs.map(m => itemRow({ iconName: "laptop", label: m.name,
          value: check(m.id === machine), cls: m.id === machine ? "on" : "", onclick: () => pickMac(m.id) }))),
        macs.length > 1 && h("div", { class: "group-label" }, "Project"),
        h("div", { class: "group" },
          itemRow({ lead: tile(null), label: "No project", value: check(!draft.project), cls: draft.project ? "" : "on", onclick: () => pickProject(null) }),
          draft.projects.map(p => itemRow({ lead: tile(p), label: p.name, value: check(p.id === draft.project),
            cls: p.id === draft.project ? "on" : "", onclick: () => pickProject(p.id) }))),
      ];
    });
  }

  async function loadDraft() {
    drawHeader();
    if (!machine) return;
    const from = machine;
    try {
      const p = await call(from, "list_projects");
      if (gone || from !== machine) return;
      draft.projects = p.projects.sort((a, b) => a.name.localeCompare(b.name));
      const recent = store.chats?.find(c => c.machine === machine);
      if (draft.project === null && recent?.project) draft.project = recent.project.id;
      if (!draft.projects.some(item => item.id === draft.project)) draft.project = null;
      drawHeader();
      loadInfo();
      catalog(machine).promise.then(models => {
        if (gone || from !== machine) return;
        fitDraft(models);
        drawInfo();
      }, () => {});
    } catch (e) {
      if (!gone && from === machine) toast({ title: "Couldn't load the options", body: e.message, kind: "error" });
    }
  }

  async function create({ text, images, parts }) {
    // The picks may change while the chat is created; use the ones sent.
    const target = machine;
    const picks = { machine: target, project: draft.project, model: draft.model, reasoning: draft.reasoning };
    const bubble = userBubble({ parts }, true);
    msgs.classList.remove("blank");
    $(".hero", msgs).classList.add("hide");
    msgs.insertBefore(bubble, working);
    workLabel.textContent = "Starting chat…";
    working.classList.remove("hide");
    toBottom(true);
    const args = { prompt: text };
    if (images.length) args.images = images;
    if (draft.project) args.project = draft.project;
    if (draft.model) args.model = draft.model;
    if (draft.reasoning) args.reasoning = draft.reasoning;
    try {
      const made = await call(target, "create_chat", args);
      prefs.set(picks);
      if (made.sendError) {
        toast({ title: "Chat started, but the message wasn't sent", body: made.sendError, kind: "error" });
      } else {
        handoff = { chat: made.chatId, text: made.text };
      }
      location.replace(chatHash(target, made.chatId));
      return made;
    } catch (e) {
      bubble.remove();
      working.classList.add("hide");
      msgs.classList.add("blank");
      $(".hero", msgs).classList.remove("hide");
      throw e;
    }
  }

  function drawHeader() {
    if (isDraft) {
      const project = draft.projects.find(p => p.id === draft.project);
      subEl.textContent = machine ? [project?.name, severalMacs() && machineName(machine)].filter(Boolean).join(" · ") || " " : " ";
    } else {
      titleEl.textContent = chatTitle(chat);
      subEl.textContent = chat.project?.name || " ";
    }
    composer.update();
    drawInfo();
  }

  function down(reason) {
    const why = reason && (/offline|didn't answer/.test(reason) ? `${machineName(machine)} is offline` : reason);
    if (why) macOffline.replaceChildren(icon("alert"), why);
    macOffline.classList.toggle("hide", !why);
  }

  function onFrame(next) {
    if (next.error) return down(next.error);
    if (next.reset) { feedMessages.clear(); before = []; beforeChanges = []; }
    for (const m of next.messages) feedMessages.set(m.id, m);
    ids = next.ids;
    if (feedMessages.size > ids.length) {
      const keep = new Set(ids);
      for (const id of feedMessages.keys()) if (!keep.has(id)) feedMessages.delete(id);
    }
    frame = next;
    const was = chat?.status;
    const configured = chat?.model !== frame.chat.model || chat?.reasoning !== frame.chat.reasoning;
    chat = frame.chat;
    elsewhere.classList.toggle("hide", !chat.openElsewhere);
    seen.mark(chat);
    drawHeader();
    const infoKey = `${chat.status}|${chat.lastMessageAt}`;
    const settled = was === "working" && chat.status !== "working";
    if (configured || ((infoKey !== infoFor || chat.status === "working") && (settled || Date.now() - infoAt > 8000))) { infoFor = infoKey; loadInfo(); }
    compose();
    drawMessages();
  }

  function compose() {
    const runs = new Set(frame.turnChanges.map(c => c.turn));
    read = {
      messages: [...before, ...ids.map(id => feedMessages.get(id))],
      turnChanges: [...beforeChanges.filter(c => !runs.has(c.turn)), ...frame.turnChanges],
      pendingInput: frame.pendingInput,
      run: frame.run,
      failure: frame.failure,
      queued: frame.queued,
      olderRemaining: Math.max(0, frame.olderRemaining - before.length),
    };
  }

  // The feed follows the latest messages; earlier ones are read once.
  async function loadEarlier() {
    const first = read?.messages[0]?.id;
    if (!first) return;
    older.disabled = true;
    try {
      const view = await api("chat_view", { from: first, earlier: 40 });
      const at = view.read.messages.findIndex(m => m.id === first);
      before = [...view.read.messages.slice(0, Math.max(0, at)), ...before];
      beforeChanges = [...view.read.turnChanges, ...beforeChanges];
      keepAnchor = true;
      compose();
      drawMessages();
    } catch (e) {
      toast({ title: "Couldn't load earlier messages", body: e.message, kind: "error" });
    } finally {
      older.disabled = false;
    }
  }

  const feed = isDraft ? null : eventStream(chatStream(machine, id), onFrame, down);
  if (isDraft) loadDraft();
  return {
    kind: isDraft ? "new" : "chat",
    fromList,
    el,
    mounted() {
      composer.update();
      if (isDraft && machine) composer.focus();
    },
    destroy() {
      gone = true;
      feed?.stop();
      offline.stop();
      dockSize.disconnect();
      clearInterval(clock);
      composer.destroy();
    },
  };
}
