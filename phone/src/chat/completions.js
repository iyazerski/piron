import { call } from "../data/transport.js";
import { h, haptic } from "../ui/components.js";
import { icon } from "../ui/icons.js";
import { fileIcon } from "./messages.js";

// Match desktop's Markdown references, including paths with spaces or backticks.
function fileRef(path) {
  const ticks = "`".repeat(1 + Math.max(0, ...(path.match(/`+/g) || []).map(run => run.length)));
  const pad = /^[` ]|[` ]$/.test(path) ? " " : "";
  return `@${ticks}${pad}${path}${pad}${ticks}`;
}

export function completions(field, currentMac, composerTarget) {
  const el = h("div", { class: "completions glass hide", role: "listbox" });
  let current = null, timer, searching, skills;
  let active = 0;

  function hide() {
    if (!current) return;
    clearTimeout(timer);
    current = null;
    el.classList.add("hide");
    el.replaceChildren();
  }

  function refresh() {
    const end = field.selectionStart, machine = currentMac();
    if (document.activeElement !== field || end !== field.selectionEnd || !machine) return hide();
    // Only complete whole words, not emails, URLs or already quoted file paths.
    const word = /(?:^|\s)(@(?!`)\S*|[$/][\p{L}\p{N}_:-]*)$/u.exec(field.value.slice(0, end))?.[1];
    if (!word) return hide();
    const target = composerTarget();
    if (current?.word === word && current.end === end && current.machine === machine && current.target.project === target.project) return;
    clearTimeout(timer);
    const query = { word, end, machine, target };
    current = query;
    const files = word.startsWith("@");
    el.setAttribute("aria-label", files ? "Files" : "Skills");
    el.classList.remove("hide");
    if (files && !target.chat && !target.project) return note("Choose a project to mention files");
    note(files ? "Searching files…" : "Loading skills…", true);
    if (files) timer = setTimeout(() => search(query), 80);
    else loadSkills(query);
  }

  function note(text, busy = false) {
    current.loading = busy;
    el.replaceChildren(h("div", { class: "completion-note" }, text));
  }

  async function search(query) {
    // Don't overlap Git scans. If typing outruns a scan, only run the latest query.
    if (searching) await searching;
    if (current === query) searching = loadFiles(query);
  }

  async function loadFiles(query) {
    try {
      const files = await call(query.machine, "search_files", { ...query.target, query: query.word.slice(1) });
      if (current !== query) return;
      if (!files.length) return note("No matching files");
      show(files.map(path => {
        const start = path.lastIndexOf("/") + 1;
        return option(fileIcon(path), path.slice(start), path.slice(0, start) || "./", fileRef(path));
      }));
    } catch (e) {
      if (current === query) note(e.message);
    }
  }

  async function loadSkills(query) {
    const { machine, target, word } = query;
    if (!skills || skills.machine !== machine || skills.project !== target.project) {
      skills = { machine, project: target.project, request: call(machine, "list_skills", target) };
    }
    const { request } = skills;
    try {
      const { skills: list } = await request;
      if (current !== query) return;
      if (!list.length) return note("No skills available");
      const term = word.slice(1).toLowerCase();
      const found = list.filter(s => s.name.toLowerCase().includes(term))
        .sort((a, b) => b.name.toLowerCase().startsWith(term) - a.name.toLowerCase().startsWith(term));
      if (!found.length) return hide();
      show(found.map(s => option(icon("skill"), s.name, s.description, s.ref)));
    } catch (e) {
      if (skills?.request === request) skills = null;
      if (current === query) note(`Couldn't load the skills: ${e.message}`);
    }
  }

  function option(mark, name, description, ref) {
    return h("button", { class: "completion", role: "option",
      // Keep the keyboard up while tapping a suggestion.
      onpointerdown: e => e.preventDefault(), onmousedown: e => e.preventDefault(),
      onclick: () => pick(ref) }, mark, h("span", { class: "name" }, name), h("span", { class: "desc" }, description));
  }

  function show(rows) {
    current.loading = false;
    current.rows = rows;
    active = 0;
    rows[0].setAttribute("aria-selected", "true");
    el.replaceChildren(...rows);
    el.scrollTop = 0;
  }

  function pick(ref) {
    if (!current) return;
    haptic(5);
    const { word, end } = current;
    const start = end - word.length;
    const after = field.value.slice(end);
    field.value = field.value.slice(0, start) + ref + (/^\s/.test(after) ? "" : " ") + after;
    const caret = start + ref.length + 1;
    field.setSelectionRange(caret, caret);
    field.focus();
    field.dispatchEvent(new Event("input"));
  }

  field.addEventListener("keydown", e => {
    if (!current || e.isComposing) return;
    if (e.key === "Escape") {
      e.preventDefault();
      hide();
      return;
    }
    // A quick Return shouldn't send a partial query while the picker loads.
    const { loading, rows } = current;
    if (!rows) {
      if (loading && e.key === "Enter" && !e.shiftKey) e.preventDefault();
      return;
    }
    if (e.key === "ArrowUp" || e.key === "ArrowDown") {
      rows[active].removeAttribute("aria-selected");
      active = (active + (e.key === "ArrowUp" ? -1 : 1) + rows.length) % rows.length;
      rows[active].setAttribute("aria-selected", "true");
      rows[active].scrollIntoView({ block: "nearest" });
    } else if (!e.shiftKey && (e.key === "Tab" || e.key === "Enter")) rows[active].click();
    else return;
    e.preventDefault();
  });
  field.addEventListener("input", e => e.isComposing ? hide() : refresh());
  field.addEventListener("selectionchange", refresh);
  field.addEventListener("click", refresh);
  field.addEventListener("blur", hide);
  return { el, refresh, hide };
}
