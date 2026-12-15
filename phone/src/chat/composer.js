import { icon } from "../ui/icons.js";
import { glyph, h, haptic, toast } from "../ui/components.js";
import { call } from "../data/transport.js";

const POLISH_TIMEOUT = 20000;
const drafts = {};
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

export function messageComposer({ id, draft, currentMac, modelChip, isWorking, send, interrupt }) {
  const isDraft = !id;
  const draftKey = id || "new";
  let gone = false;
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
  const skillMenu = h("div", { class: "skill-menu glass hide", role: "listbox" });
  let attached = [];
  const attachments = h("div", { class: "attachments hide" });
  const picker = h("input", { type: "file", accept: "image/*", multiple: true, hidden: true });
  picker.addEventListener("change", () => attach([...picker.files]));
  const attachBtn = h("button", { class: "attach", "aria-label": "Add images", onclick: () => { picker.value = ""; picker.click(); } }, icon("plus"));
  const composerBox = h("div", { class: "composer glass" }, attachments, textarea, recorder, picker,
    h("div", { class: "composer-tools" }, attachBtn, modelChip, h("span", { class: "spacer" }), micBtn, sendBtn));

  // The first message is creating the chat; typing must not re-enable Send meanwhile.
  let creating = false;
  function updateComposer() {
    const text = textarea.value.trim() || attached.length;
    const stop = !text && isWorking();
    sendBtn.classList.toggle("stop", stop);
    sendBtn.replaceChildren(icon(stop ? "stop" : "send"));
    sendBtn.disabled = Boolean(dictation) || polishing || (isDraft ? creating || !text || !currentMac() : !text && !stop);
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
    const key = isDraft ? `${currentMac()}/${draft.project}` : id;
    if (key === skillsFor) return;
    skillsFor = key;
    skills = null;
    skillsError = "";
    if (isDraft && !currentMac()) { skills = []; return; }
    call(currentMac(), "list_skills", composerTarget()).then(r => {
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
      ({ text } = await Promise.race([call(currentMac(), "polish_dictation", { ...composerTarget(), text: heard }), timeout]));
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
  sendBtn.addEventListener("click", () => (sendBtn.classList.contains("stop") ? stop() : submit()));

  async function attach(files) {
    const room = MAX_IMAGES - attached.length;
    if (files.length > room) toast({ title: `A message takes up to ${MAX_IMAGES} images`, kind: "input", timeout: 2400 });
    for (const file of files.slice(0, Math.max(0, room))) {
      try {
        const image = await imageFor(file);
        if (gone) { URL.revokeObjectURL(image.url); return; }
        attached.push(image);
      } catch (e) { toast({ title: "Couldn't add the image", body: e.message, kind: "error" }); }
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

  async function submit() {
    dictation?.abort();
    const typed = textarea.value.trim();
    if (creating || (!typed && !attached.length) || (isDraft && !currentMac())) return;
    const text = withSkillRefs(typed);
    haptic(isDraft ? 12 : 10);
    creating = isDraft;
    if (!isDraft) delete drafts[draftKey];
    textarea.value = "";
    textarea.style.height = "auto";
    const taken = attached;
    attached = [];
    drawAttachments();
    drawSkills();
    const images = taken.map(({ mimeType, data }) => ({ mimeType, data, file: { id: crypto.randomUUID() } }));
    const parts = [...(text ? [{ kind: "text", text }] : []), ...taken.map((_, index) => ({ kind: "image", index }))];
    try {
      const made = await send({ text, images, parts });
      if (isDraft) {
        delete drafts[draftKey];
        // The chat exists even if its first message failed.
        if (made.sendError) drafts[made.chatId] = typed;
      }
    } catch (e) {
      toast({ title: isDraft ? "Couldn't start the chat" : "Not sent", body: e.message, kind: "error" });
      creating = false;
      // Don't overwrite a new message typed while this one was sending.
      if (!textarea.value.trim()) textarea.value = typed;
      if (!attached.length && !gone) attached = taken;
      drawAttachments();
      textarea.dispatchEvent(new Event("input"));
    } finally {
      if (attached !== taken) {
        for (const image of taken) URL.revokeObjectURL(image.url);
      }
    }
  }

  async function stop() {
    haptic([10, 30, 10]);
    sendBtn.disabled = true;
    try { await interrupt(); }
    catch (e) { toast({ title: "Couldn't stop", body: e.message, kind: "error" }); }
    finally { updateComposer(); }
  }

  return {
    el: composerBox, skillMenu, withSkillRefs, stop,
    update: updateComposer,
    focus: () => textarea.focus(),
    destroy() {
      gone = true;
      dictation?.abort();
      attached.forEach(image => URL.revokeObjectURL(image.url));
    },
  };
}
