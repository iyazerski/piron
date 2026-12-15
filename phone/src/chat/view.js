import { icon, modelMark } from "../ui/icons.js";
import { $, glyph, h, haptic, itemRow, popover, reconcile, ring, sheet, tile, toast } from "../ui/components.js";
import { call, chatStream, eventStream } from "../data/transport.js";
import { chatTitle, machineName, ready, seen, selectedMac, severalMacs, statusOf, store } from "../data/store.js";
import { copyText, markdownBody } from "./markdown.js";
import { catalog, levelsOf, modelLabel, modelProvider, reasoningName, scoreQuery, shortModel } from "../data/models.js";
import { errorBlock, plural, toolGroup, workedFold } from "./messages.js";
import { chatHash, go, offlineBanner } from "../navigation.js";

const POLISH_TIMEOUT = 20000;

const textOf = m => m.parts.filter(p => p.kind === "text").map(p => p.text).join("\n\n");
// A link to a file on the Mac, such as a pasted image, which the phone
// can't open: its label stays, and the image chips open the images.
const MAC_LINK = /\[([^\]]+)\]\((?:<\/[^>]*>|\/[^)\s]*)\)/g;

const drafts = {};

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

const MAX_IMAGES = 8;
const MAX_EDGE = 1600;
const KEEP_BYTES = 1 << 20;
const MODEL_TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"];

async function imageFor(file) {
  const bitmap = await createImageBitmap(file);
  const scale = Math.min(1, MAX_EDGE / Math.max(bitmap.width, bitmap.height));
  let blob = file;
  if (scale < 1 || file.size > KEEP_BYTES || !MODEL_TYPES.includes(file.type)) {
    const canvas = document.createElement("canvas");
    canvas.width = Math.round(bitmap.width * scale);
    canvas.height = Math.round(bitmap.height * scale);
    const ctx = canvas.getContext("2d");
    // JPEG has no transparency; white is what a screenshot's clear parts look like.
    ctx.fillStyle = "#fff";
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    ctx.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
    blob = await new Promise((resolve, reject) => canvas.toBlob(b => (b ? resolve(b) : reject(new Error("the image couldn't be encoded"))), "image/jpeg", 0.85));
  }
  bitmap.close();
  const url = await new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result);
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(blob);
  });
  return { mimeType: blob.type, data: url.slice(url.indexOf(",") + 1), url: URL.createObjectURL(blob) };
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
  const textarea = h("textarea", { rows: 1, "aria-label": "Message", spellcheck: "true", placeholder: isDraft ? "Describe the task" : "Message" });
  const sendBtn = h("button", { class: "send", "aria-label": "Send", disabled: true }, icon("send"));
  const Speech = window.SpeechRecognition || window.webkitSpeechRecognition;
  const micBtn = Speech && h("button", { class: "mic", "aria-label": "Dictate", onclick: () => dictate() }, icon("mic"));
  let dictation = null, polishing = false;
  const recTime = h("span", { class: "rec-time" }, "0:00");
  const recorder = Speech && h("div", { class: "recorder", "aria-live": "polite" },
    h("div", { class: "wave", "aria-label": "Listening" }, Array.from({ length: 72 }, (_, i) =>
      h("i", { style: { "--h": (0.3 + ((i * 37) % 70) / 100).toFixed(2), "--d": `${380 + ((i * 53) % 320)}ms`, "--o": `-${(i * 97) % 600}ms` } }))),
    recTime,
    h("span", { class: "rec-busy" }, glyph("spin"), "Cleaning up…"));
  const jump = h("button", { class: "jump glass", "aria-label": "Scroll to bottom", onclick: () => toBottom(true) }, icon("back"));
  const modelChip = h("button", { class: "model-chip", "aria-label": "Model", onclick: () => modelSheet() });
  const meta = h("div", { class: "composer-meta" });
  const ctxSlot = h("div", { class: "ctx-slot" });
  const footer = h("div", { class: "composer-foot hide" }, meta, ctxSlot);
  const skillMenu = h("div", { class: "skill-menu glass hide", role: "listbox" });
  let attached = [];
  const attachments = h("div", { class: "attachments hide" });
  const picker = h("input", { type: "file", accept: "image/*", multiple: true, hidden: true });
  picker.addEventListener("change", () => attach([...picker.files]));
  const attachBtn = h("button", { class: "attach", "aria-label": "Add images", onclick: () => { picker.value = ""; picker.click(); } }, icon("plus"));
  const composerBox = h("div", { class: "composer glass" }, attachments, textarea, recorder, picker,
    h("div", { class: "composer-tools" }, attachBtn, modelChip, h("span", { class: "spacer" }), micBtn, sendBtn));
  const queueRows = h("div", { class: "queue-rows" });
  const queueEditor = h("div", { class: "queue-editor hide" });
  const queuePanel = h("div", { class: "waiting glass hide" }, queueRows, queueEditor);
  let queueEdit = null;
  const dock = h("div", { class: "dock" }, jump, skillMenu, h("div", { class: "dock-base" },
    queuePanel, composerBox,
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
  const openGroups = new Map();
  let expandTools = false;
  if (machine) {
    call(machine, "get_settings").then(s => {
      if (gone || !!s.expandTools === expandTools) return;
      expandTools = !!s.expandTools;
      if (read) drawMessages();
    }, () => {});
  }
  let questionId = null;
  const api = (tool, args = {}) => call(machine, tool, { chat: id, ...args });
  const draftKey = id || "new";
  if (started) {
    const bubble = userBubble({ parts: [{ kind: "text", text: started }] }, true);
    pending.push({ text: started, el: bubble });
    msgs.insertBefore(bubble, working);
  }

  const nearBottom = () => scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight < 120;
  const toBottom = smooth => scroll.scrollTo({ top: scroll.scrollHeight, behavior: smooth ? "smooth" : "auto" });
  scroll.addEventListener("scroll", () => jump.classList.toggle("on", !nearBottom()), { passive: true });

  const isWorking = () => ["working", "awaitingInput"].includes(statusOf(chat));
  // The first message is creating the chat; typing must not re-enable Send meanwhile.
  let creating = false;
  function updateComposer() {
    const text = textarea.value.trim() || attached.length;
    const stop = !text && isWorking();
    sendBtn.classList.toggle("stop", stop);
    sendBtn.replaceChildren(icon(stop ? "stop" : "send"));
    sendBtn.disabled = Boolean(dictation) || polishing || (isDraft ? creating || !text || !machine : !text && !stop);
    sendBtn.setAttribute("aria-label", stop ? "Stop" : "Send");
    textarea.disabled = attachBtn.disabled = isDraft && creating;
    if (micBtn) micBtn.disabled = polishing || (isDraft && creating);
  }
  textarea.addEventListener("input", () => {
    textarea.style.height = "auto";
    textarea.style.height = `${Math.min(textarea.scrollHeight, window.innerHeight * 0.4)}px`;
    updateComposer();
    drafts[draftKey] = textarea.value;
    if (skillsError) skillsFor = "";
    drawSkills();
  });
  textarea.addEventListener("keydown", e => {
    const first = !skillMenu.classList.contains("hide") && skillMenu.querySelector(".skill");
    if (first && (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey))) { e.preventDefault(); first.click(); return; }
    if (e.key === "Escape" && !skillMenu.classList.contains("hide")) { e.preventDefault(); skillMenu.classList.add("hide"); return; }
    // Enter sends on a hardware keyboard; phones keep Enter for new lines.
    if (e.key === "Enter" && !e.shiftKey && !matchMedia("(pointer: coarse)").matches) { e.preventDefault(); sendBtn.click(); }
  });
  for (const type of ["click", "keyup"]) textarea.addEventListener(type, e => e.key !== "Escape" && drawSkills());
  // Late, so a tap that blurs the text still lands on its skill.
  textarea.addEventListener("blur", () => setTimeout(() => document.activeElement !== textarea && skillMenu.classList.add("hide"), 200));

  const composerTarget = () => isDraft ? (draft.project ? { project: draft.project } : {}) : { chat: id };
  let skills = null, skillsError = "", skillsFor = "";
  function loadSkills() {
    const key = isDraft ? `${machine}/${draft.project}` : id;
    if (key === skillsFor) return;
    skillsFor = key;
    skills = null;
    skillsError = "";
    if (isDraft && !machine) { skills = []; return; }
    call(machine, "list_skills", composerTarget()).then(r => {
      if (key === skillsFor) skills = r.skills || [];
    }, e => {
      if (key === skillsFor) { skills = []; skillsError = e.message; }
    }).then(() => key === skillsFor && drawSkills());
  }

  function skillQuery() {
    const pos = textarea.selectionStart;
    if (pos !== textarea.selectionEnd) return null;
    const m = /(?:^|\s)\$([\w:-]*)$/.exec(textarea.value.slice(0, pos));
    return m && { start: pos - m[1].length - 1, end: pos, text: m[1].toLowerCase() };
  }

  function drawSkills() {
    const query = document.activeElement === textarea && skillQuery();
    if (!query) { skillMenu.classList.add("hide"); return; }
    loadSkills();
    const found = (skills || []).filter(s => s.name.toLowerCase().includes(query.text))
      .sort((a, b) => b.name.toLowerCase().startsWith(query.text) - a.name.toLowerCase().startsWith(query.text));
    if (skills?.length && query.text && !found.length) { skillMenu.classList.add("hide"); return; }
    const note = text => h("div", { class: "skill-note" }, text);
    skillMenu.replaceChildren(...(!skills ? [note("Loading skills…")]
      : skillsError ? [note(`Couldn't load the skills: ${skillsError}`)]
      : !found.length ? [note(skills.length ? "No matching skills" : "No skills available")]
      : found.map(s => h("button", { class: "skill", role: "option",
        // Keep the keyboard up: the tap mustn't take focus from the text.
        onpointerdown: e => e.preventDefault(), onmousedown: e => e.preventDefault(),
        onclick: () => pickSkill(s) }, icon("skill"), h("span", { class: "name" }, s.name), h("span", { class: "desc" }, s.description || "")))));
    skillMenu.classList.remove("hide");
    skillMenu.scrollTop = 0;
  }

  function pickSkill(skill) {
    const query = skillQuery();
    if (!query) return;
    haptic(5);
    const value = textarea.value;
    const after = value.slice(query.end);
    const insert = `$${skill.name}${/^\s/.test(after) ? "" : " "}`;
    textarea.value = value.slice(0, query.start) + insert + after;
    const caret = query.start + insert.length + (/^\s/.test(after) ? 1 : 0);
    textarea.setSelectionRange(caret, caret);
    textarea.focus();
    textarea.dispatchEvent(new Event("input"));
  }

  function withSkillRefs(text) {
    const refs = new Map((skills || []).map(s => [s.name, s.ref]));
    return refs.size ? text.replace(/(^|\s)\$([\w-]+(?::[\w-]+)*)/g, (all, lead, name) => (refs.has(name) ? lead + refs.get(name) : all)) : text;
  }
  function dictate() {
    if (dictation) { dictation.stop(); return; }
    haptic(5);
    const typed = textarea.value;
    const lead = typed && !/\s$/.test(typed) ? " " : "";
    let earlier = "", heard = "", failed = false, rec = null;
    const session = {
      stopped: false, cancelled: false,
      stop() { this.stopped = true; rec.stop(); },
      abort() { this.stopped = this.cancelled = true; rec.abort(); },
    };
    if (!listen()) return;
    dictation = session;
    micBtn.classList.add("on");
    const started = Date.now();
    const tick = () => {
      const s = Math.floor((Date.now() - started) / 1000);
      recTime.textContent = `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
    };
    tick();
    const clock = setInterval(tick, 500);
    showRecorder("recording");

    function listen() {
      rec = new Speech();
      rec.lang = navigator.language;
      rec.continuous = true;
      rec.interimResults = true;
      rec.onresult = onresult;
      rec.onerror = e => {
        if (e.error === "aborted" || e.error === "no-speech") return;
        failed = true;
        toast({ title: "Dictation stopped", body: e.error === "not-allowed" ? "Microphone access is off for this app." : e.message || e.error, kind: "error" });
      };
      rec.onend = () => {
        earlier = [earlier, heard].filter(Boolean).join(" ");
        heard = "";
        // Android Chrome ends recognition at each pause even in continuous mode.
        if (!session.stopped && !failed && listen()) return;
        if (dictation === session) dictation = null;
        clearInterval(clock);
        micBtn.classList.remove("on");
        if (!session.cancelled && earlier.trim()) polish(typed + lead, earlier);
        else showRecorder("");
      };
      try { rec.start(); return true; } catch (e) { toast({ title: "Couldn't start dictation", body: e.message, kind: "error" }); return false; }
    }
    function onresult(e) {
    // Android Chrome appends phrase updates as new results; replace continuations instead of repeating them.
      const phrases = [];
      for (const r of e.results) {
        const said = r[0].transcript.trim();
        if (!said) continue;
        const last = phrases.length - 1;
        if (last >= 0 && words(said).startsWith(words(phrases[last]))) phrases[last] = said;
        else phrases.push(said);
      }
      heard = phrases.join(" ");
    }
  }
  function showRecorder(state) {
    composerBox.classList.toggle("recording", state === "recording");
    composerBox.classList.toggle("polishing", state === "polishing");
    updateComposer();
  }
  const stopDictation = () => dictation?.abort();

  async function polish(before, heard) {
    polishing = true;
    micBtn.disabled = true;
    showRecorder("polishing");
    let text = heard;
    let timer;
    try {
      const timeout = new Promise((_, reject) => {
        timer = setTimeout(() => reject(new Error("The Mac didn't answer in time.")), POLISH_TIMEOUT);
      });
      ({ text } = await Promise.race([call(machine, "polish_dictation", { ...composerTarget(), text: heard }), timeout]));
    } catch (e) {
      if (!gone) toast({ title: "Couldn't clean up dictation", body: `${e.message} The words are as heard.`, kind: "error" });
    } finally {
      clearTimeout(timer);
    }
    if (gone) return;
    polishing = false;
    micBtn.disabled = false;
    textarea.value = before + text;
    // Visible first: a hidden textarea measures no height to grow to.
    showRecorder("");
    textarea.dispatchEvent(new Event("input"));
  }
  const words = s => s.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, " ").trim();

  textarea.value = drafts[draftKey] || "";
  sendBtn.addEventListener("click", () => (sendBtn.classList.contains("stop") ? stop() : send()));

  async function attach(files) {
    const room = MAX_IMAGES - attached.length;
    if (files.length > room) toast({ title: `A message takes up to ${MAX_IMAGES} images`, kind: "input", timeout: 2400 });
    for (const file of files.slice(0, Math.max(0, room))) {
      try { attached.push(await imageFor(file)); }
      catch (e) { toast({ title: "Couldn't add the image", body: e.message, kind: "error" }); }
      drawAttachments();
    }
  }

  function drawAttachments() {
    attachments.classList.toggle("hide", !attached.length);
    attachments.replaceChildren(...attached.map(image => h("div", { class: "thumb" },
      h("img", { src: image.url, alt: "" }),
      h("button", { "aria-label": "Remove", onclick: () => { attached = attached.filter(a => a !== image); URL.revokeObjectURL(image.url); drawAttachments(); } }, icon("close")))));
    updateComposer();
  }

  function takeImages() {
    const taken = attached;
    attached = [];
    drawAttachments();
    return {
      images: taken.map(({ mimeType, data }) => ({ mimeType, data, file: { id: crypto.randomUUID() } })),
      parts: taken.map((_, index) => ({ kind: "image", index })),
      restore: () => { if (!attached.length) { attached = taken; drawAttachments(); } },
      done: () => taken.forEach(image => URL.revokeObjectURL(image.url)),
    };
  }

  async function send() {
    stopDictation();
    if (isDraft) return create();
    const typed = textarea.value.trim();
    if (!typed && !attached.length) return;
    const text = withSkillRefs(typed);
    haptic(10);
    textarea.value = "";
    delete drafts[id];
    textarea.style.height = "auto";
    const images = takeImages();
    drawSkills();
    const bubble = userBubble({ parts: [...(text ? [{ kind: "text", text }] : []), ...images.parts] }, true);
    pending.push({ text, el: bubble });
    msgs.insertBefore(bubble, working);
    toBottom(true);
    try {
      const sent = await api("send_message", images.images.length ? { text, images: images.images } : { text });
      for (const item of pending) if (item.el === bubble) item.text = sent.text;
      if (sent.delivery === "queued" || sent.delivery === "handled") {
        bubble.remove();
        pending = pending.filter(p => p.el !== bubble);
      }
      images.done();
      feed.now();
    } catch (e) {
      bubble.remove();
      pending = pending.filter(p => p.el !== bubble);
      // Don't overwrite what was typed while it was sending.
      if (!textarea.value.trim()) {
        textarea.value = typed;
        updateComposer();
      }
      images.restore();
      toast({ title: "Not sent", body: e.message, kind: "error" });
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

  async function stop() {
    haptic([10, 30, 10]);
    sendBtn.disabled = true;
    try {
      await api("interrupt_chat");
      feed.now();
    } catch (e) { toast({ title: "Couldn't stop", body: e.message, kind: "error" }); }
    finally { updateComposer(); }
  }

  function menu() {
    haptic(5);
    sheet(close => [
      h("h2", {}, chat ? chatTitle(chat) : "Chat"),
      chat && h("div", { class: "note", style: { marginTop: "-8px" } },
        [shortModel(chat.model), chat.reasoning, chat.project?.name, chat.branch, severalMacs() && machineName(machine)].filter(Boolean).join(" · ")),
      h("div", { class: "group" },
        isWorking() && itemRow({ iconName: "stop", label: "Stop the agent", cls: "danger", onclick: () => { close(); stop(); } }),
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

  function grouped(parts) {
    const out = [];
    parts.forEach((p, at) => {
      if (p.kind === "thinking") return;
      const last = out[out.length - 1];
      if (p.kind === "tool" && last?.kind === "tools") last.tools.push(p);
      else out.push(p.kind === "tool" ? { kind: "tools", tools: [p], at } : p);
    });
    return out;
  }

  const isOpen = (key, byDefault) => openGroups.get(key) ?? byDefault;

  function toolsBlock(m, g, byDefault = false) {
    const key = `${m.id}#${g.at}`;
    return toolGroup(g.tools, isOpen(key, byDefault), on => openGroups.set(key, on), isOpen, (key, on) => openGroups.set(key, on));
  }


  function userBubble(m, isPending = false) {
    const images = m.parts.filter(p => p.kind === "image");
    const tools = grouped(m.parts).filter(p => p.kind === "tools");
    const text = textOf(m);
    return h("div", { class: `msg user${isPending ? " pending new" : ""}` },
      ...tools.map(g => toolsBlock(m, g)),
      text || images.length ? h("div", { class: "bubble" },
        text ? markdownBody(text.replace(MAC_LINK, "$1")) : null,
        images.length ? h("div", { class: "shots" }, images.map(p => h("button", { class: "chip", onclick: () => !isPending && openImage(m, p.index) }, icon("image"), `Image ${p.index + 1}`))) : null) : null);
  }

  function assistantMessage(m, isLast, startedAt, changes) {
    const streaming = m.status === "streaming" || (isLast && isWorking());
    const parts = grouped(m.parts);
    const blocks = parts.map((p, i) => {
      if (p.kind === "error") {
        const fate = i < parts.length - 1 ? "recovered" : streaming ? "retrying" : "ended";
        return errorBlock(p.error, p.attempts, fate, fate === "ended" && isLast);
      }
      if (p.kind === "note") return h("div", { class: "turn-note" }, p.text);
      if (p.kind === "tools") return toolsBlock(m, p, streaming && expandTools && i === parts.length - 1);
      const body = markdownBody(p.text);
      if (streaming && i === parts.length - 1) {
        const lastBlock = body.lastElementChild;
        (lastBlock && !lastBlock.classList.contains("code") ? lastBlock : body).append(h("span", { class: "caret" }));
      }
      return body;
    });
    const answer = parts.findLastIndex(p => p.kind === "text");
    if (!streaming && answer > 0) {
      const key = `${m.id}#worked`;
      const fold = workedFold(startedAt ? m.endedAt - startedAt : 0, blocks.slice(0, answer),
        isOpen(key, false), on => openGroups.set(key, on), changes && changesButton(changes));
      blocks.splice(0, answer, fold, h("div", { class: "worked-rule" }));
    } else if (!streaming && changes) {
      blocks.unshift(h("div", { class: "work-head" }, changesButton(changes)));
    }
    return h("div", { class: "msg assistant" }, ...blocks,
      m.status === "aborted" ? h("div", { class: "aborted" }, "Stopped") : null);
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
        const node = m.role === "user" ? userBubble(m) : assistantMessage(m, isLast, startedAt, changes);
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
    drawQueue();
    if (anchor != null) { scroll.scrollTop = scroll.scrollHeight - anchor; keepAnchor = false; }
    else if (stick) toBottom(!firstPaint);
  }

  function drawQueue() {
    const queued = read?.queued || [];
    queuePanel.classList.toggle("hide", !queued.length && !queueEdit);
    const header = h("div", { class: "queue-head" }, h("strong", {}, `Queued · ${queued.length}`));
    if (queued.length && !isWorking()) header.append(h("button", { class: "btn", onclick: async () => {
      try { await api("resume_queue"); feed.now(); }
      catch (e) { toast({ title: "Couldn't send the queued message", body: e.message, kind: "error" }); }
    } }, "Send next"));
    queueRows.replaceChildren(header, ...queued.map(message => h("div", { class: "queue-row" },
      h("span", { class: "queue-text" }, message.text || "Image message",
        message.images ? ` · ${message.images} image(s)` : "",
        message.error && h("small", { class: "queue-error" }, message.error)),
      h("button", { "aria-label": "Edit queued message", onclick: () => editQueue(message) }, icon("edit")),
      h("button", { "aria-label": "Delete queued message", onclick: async () => {
        try {
          await api("delete_queued_message", { id: message.id });
          if (queueEdit?.id === message.id) closeQueueEditor();
          feed.now();
        } catch (e) { toast({ title: "Couldn't remove the queued message", body: e.message, kind: "error" }); }
      } }, icon("trash")),
      h("button", { "aria-label": "Send queued message now", onclick: async () => {
        try {
          await api("steer_queued_message", { id: message.id });
          if (queueEdit?.id === message.id) closeQueueEditor();
          feed.now();
        } catch (e) { toast({ title: "Couldn't steer the queued message", body: e.message, kind: "error" }); }
      } }, icon("send")))));
  }

  function closeQueueEditor() {
    queueEdit = null;
    queueEditor.classList.add("hide");
    queueEditor.replaceChildren();
  }

  function editQueue(message) {
    const field = h("textarea", { rows: 3, "aria-label": "Edit queued message", spellcheck: "true" });
    field.value = message.text;
    queueEdit = { id: message.id, field };
    const cancel = h("button", { class: "btn", onclick: () => { closeQueueEditor(); drawQueue(); } }, "Cancel");
    const save = h("button", { class: "btn primary", onclick: async () => {
      save.disabled = cancel.disabled = true;
      try {
        await api("edit_queued_message", { id: message.id, text: withSkillRefs(field.value.trim()) });
        if (queueEdit?.field === field) closeQueueEditor();
        feed.now();
      } catch (e) { toast({ title: "Couldn't edit the queued message", body: e.message, kind: "error" }); }
      finally { save.disabled = cancel.disabled = false; }
    } }, "Save");
    queueEditor.classList.remove("hide");
    queueEditor.replaceChildren(field, h("div", { class: "queue-actions" }, cancel, save));
    field.focus();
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

  const changeButtons = new Map();
  function changesButton(c) {
    const sig = `${c.files}|${c.additions}|${c.deletions}`;
    let kept = changeButtons.get(c.turn);
    if (!kept || kept.sig !== sig) {
      kept = { sig, node: h("a", { class: "turn-changes", href: `${chatHash(machine, id)}/changes/${encodeURIComponent(c.turn)}` },
        icon("diff"), h("span", {}, plural(c.files, "file", "files")),
        h("span", { class: "plus" }, `+${c.additions}`), h("span", { class: "minus" }, `−${c.deletions}`), icon("chevRight", "chev")) };
      changeButtons.set(c.turn, kept);
    }
    return kept.node;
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
    haptic(5);
    popover(modelChip, "model-popover", close => {
      let step = null;
      const search = h("input", {
        type: "search",
        class: "model-search",
        placeholder: "Search models",
        "aria-label": "Search models",
        autocomplete: "off",
        spellcheck: "false",
      });
      const listSlot = h("div", { class: "model-list" });
      const pick = async (change, after) => {
        haptic(5);
        if (isDraft) {
          Object.assign(draft, change);
          const models = catalog(machine).ready;
          if (models) fitDraft(models);
          drawHeader();
          if (after) after();
          else draw();
          return;
        }
        try {
          const saved = await api("set_chat_model", change);
          info = { ...info, ...saved };
          prefs.set({ ...prefs.get(), machine, model: saved.model, reasoning: saved.reasoning });
          drawInfo();
          if (after) after();
          else draw();
        } catch (e) { toast({ title: "Couldn't change the model", body: e.message, kind: "error" }); }
      };
      const drawList = () => {
        const models = catalog(machine).ready;
        if (!models) return;
        const { model: current } = config();
        const check = on => (on ? icon("check") : null);
        const query = search.value.trim();
        const visible = models.filter(m => !m.hidden || m.id === current);
        const filtered = query
          ? visible
            .map(m => {
              const label = modelLabel(m);
              const provider = modelProvider(m.id);
              const score = scoreQuery(query, `${label} ${provider}`);
              return score == null ? null : { m, score };
            })
            .filter(Boolean)
            .sort((a, b) => b.score - a.score)
            .map(item => item.m)
          : visible;
        listSlot.replaceChildren(
          filtered.length
            ? h("div", {}, filtered.map(m => itemRow({
              lead: modelMark(m.id),
              label: modelLabel(m),
              sub: modelProvider(m.id) || null,
              value: check(m.id === current),
              cls: m.id === current ? "on" : "",
              onclick: () => {
                const nextHasEffort = levelsOf(models, m.id).length > 1;
                const finish = () => {
                  if (nextHasEffort) {
                    step = "effort";
                    search.value = "";
                    draw();
                  } else {
                    close();
                  }
                };
                if (m.id === current) finish();
                else pick({ model: m.id }, finish);
              },
            })))
            : h("div", { class: "note" }, "No matching models"),
        );
      };
      search.addEventListener("input", drawList);
      const root = h("div", {}, h("div", { class: "model-card" }, h("div", { class: "skeleton" })));
      const draw = () => {
        const models = catalog(machine).ready;
        if (!models) return;
        if (isDraft) fitDraft(models);
        const { model: current, reasoning } = config();
        const levels = levelsOf(models, current);
        const hasSlider = levels.length > 1;
        if (step == null || (!hasSlider && step === "effort")) {
          step = hasSlider ? "effort" : "models";
        }
        if (step === "effort") {
          const label = models.find(m => m.id === current)?.label || shortModel(current) || "Default";
          const idx = Math.max(0, levels.indexOf(reasoning));
          const effort = h("span", { class: "model-card-effort" }, reasoningName(levels[idx]));
          const header = h("button", {
            class: "model-card-head",
            "aria-label": `Change model: ${label}`,
            onclick: () => {
              step = "models";
              search.value = "";
              draw();
              search.focus();
            },
          },
            modelMark(current),
            h("span", { class: "model-card-title" },
              h("span", { class: "model-card-name" }, label),
              effort,
              icon("chevRight", "chev"),
            ),
            h("span", { class: "model-card-pad", "aria-hidden": "true" }),
          );
          const slider = pillSlider(
            levels,
            reasoning,
            name => { effort.textContent = name; },
            l => pick({ reasoning: l }),
          );
          root.replaceChildren(h("div", { class: "model-card" },
            header,
            slider,
            isWorking() ? h("div", { class: "model-card-note" }, "Changes apply from the next turn.") : "",
          ));
          return;
        }
        const back = hasSlider && h("button", {
          class: "model-back",
          "aria-label": "Back",
          onclick: () => { step = "effort"; search.value = ""; draw(); },
        }, icon("back"));
        drawList();
        root.replaceChildren(
          h("div", { class: "model-list-head" }, back || "", search),
          listSlot,
        );
        listSlot.querySelector(".item-row.on")?.scrollIntoView({ block: "nearest" });
      };
      const load = () => {
        const entry = catalog(machine, true);
        entry.promise.then(draw,
          e => root.replaceChildren(h("div", { class: "model-card" },
            h("div", { class: "note", style: { margin: "4px" } }, `Couldn't load the models: ${e.message}`))));
      };
      redrawModels = () => { if (root.isConnected) draw(); };
      load();
      return root;
    });
  }

  function pillSlider(levels, current, onPreview, onPick) {
    const idx = Math.max(0, levels.indexOf(current));
    const max = levels.length - 1;
    const frac = i => (max > 0 ? i / max : 0);
    const fill = h("div", { class: "pill-fill", "aria-hidden": "true" });
    const dots = h("div", { class: "pill-dots", "aria-hidden": "true" },
      levels.map((_, i) => h("span", { class: i < idx ? "on" : "" })));
    const thumb = h("div", { class: "pill-thumb", "aria-hidden": "true" });
    const input = h("input", {
      type: "range",
      class: "pill-range",
      min: "0",
      max: String(max),
      step: "1",
      value: String(idx),
      "aria-label": "Reasoning",
      "aria-valuetext": reasoningName(levels[idx]),
    });
    const track = h(
      "div",
      { class: "pill-track", style: { "--frac": String(frac(idx)), "--on": idx > 0 ? "1" : "0" } },
      fill,
      dots,
      thumb,
      input,
    );
    const sync = i => {
      const name = reasoningName(levels[i]);
      onPreview(name);
      input.setAttribute("aria-valuetext", name);
      track.style.setProperty("--frac", String(frac(i)));
      track.style.setProperty("--on", i > 0 ? "1" : "0");
      [...dots.children].forEach((dot, j) => dot.classList.toggle("on", j < i));
    };
    input.addEventListener("input", () => sync(Number(input.value)));
    input.addEventListener("change", () => {
      const next = levels[Number(input.value)];
      if (next && next !== current) onPick(next);
    });
    return track;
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

  async function create() {
    const typed = textarea.value.trim();
    if (creating || (!typed && !attached.length) || !machine) return;
    const text = withSkillRefs(typed);
    haptic(12);
    creating = true;
    updateComposer();
    // The picks may change while the chat is created; use the ones sent.
    const target = machine;
    const picks = { machine: target, project: draft.project, model: draft.model, reasoning: draft.reasoning };
    const images = takeImages();
    textarea.value = "";
    textarea.style.height = "auto";
    drawSkills();
    const bubble = userBubble({ parts: [...(text ? [{ kind: "text", text }] : []), ...images.parts] }, true);
    msgs.classList.remove("blank");
    $(".hero", msgs).classList.add("hide");
    msgs.insertBefore(bubble, working);
    workLabel.textContent = "Starting chat…";
    working.classList.remove("hide");
    toBottom(true);
    const args = { prompt: text };
    if (images.images.length) args.images = images.images;
    if (draft.project) args.project = draft.project;
    if (draft.model) args.model = draft.model;
    if (draft.reasoning) args.reasoning = draft.reasoning;
    try {
      const made = await call(target, "create_chat", args);
      images.done();
      prefs.set(picks);
      delete drafts[draftKey];
      if (made.sendError) {
        // The chat exists: open it with the message back in its composer.
        drafts[made.chatId] = typed;
        toast({ title: "Chat started, but the message wasn't sent", body: made.sendError, kind: "error" });
      } else {
        handoff = { chat: made.chatId, text: made.text };
      }
      location.replace(chatHash(target, made.chatId));
    } catch (e) {
      toast({ title: "Couldn't start the chat", body: e.message, kind: "error" });
      bubble.remove();
      working.classList.add("hide");
      msgs.classList.add("blank");
      $(".hero", msgs).classList.remove("hide");
      creating = false;
      textarea.value = typed;
      images.restore();
      textarea.dispatchEvent(new Event("input"));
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
    updateComposer();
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
      updateComposer();
      if (isDraft && machine) textarea.focus();
    },
    destroy() { gone = true; feed?.stop(); offline.stop(); dockSize.disconnect(); clearInterval(clock); stopDictation(); attached.forEach(image => URL.revokeObjectURL(image.url)); },
  };
}
