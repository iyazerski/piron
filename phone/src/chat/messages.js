import { FILE_ICONS } from "../generated/file-icons.js";
import { glyph, h, haptic } from "../ui/components.js";
import { icon } from "../ui/icons.js";
import { markdownBody } from "./markdown.js";

export const textOf = m => m.parts.filter(p => p.kind === "text").map(p => p.text).join("\n\n");
// A link to a file on the Mac, such as a pasted image, which the phone
// can't open: its label stays, and the image chips open the images.
const MAC_LINK = /\[([^\]]+)\]\((?:<\/[^>]*>|\/[^)\s]*)\)/g;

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

export function messageRenderer({ chatUrl, openImage, isWorking }) {
  const openGroups = new Map();
  const changeButtons = new Map();
  function changesButton(c) {
    const sig = `${c.files}|${c.additions}|${c.deletions}`;
    let kept = changeButtons.get(c.turn);
    if (!kept || kept.sig !== sig) {
      kept = { sig, node: h("a", { class: "turn-changes", href: `${chatUrl}/changes/${encodeURIComponent(c.turn)}` },
        icon("diff"), h("span", {}, plural(c.files, "file", "files")),
        h("span", { class: "plus" }, `+${c.additions}`), h("span", { class: "minus" }, `−${c.deletions}`), icon("chevRight", "chev")) };
      changeButtons.set(c.turn, kept);
    }
    return kept.node;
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

  function assistantMessage(m, isLast, startedAt, changes, expandTools) {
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

  return { userBubble, assistantMessage };
}

const TOOL_VIEW = {
  bash: ["Run", "terminal"], background_job: ["Background", "terminal"],
  read: ["Read", "read"], write: ["Write", "edit"], edit: ["Edit", "edit"],
  grep: ["Search", "search"], find: ["Glob", "search"], ls: ["List", "read"],
};
const FILE_TOOLS = new Set(["read", "write", "edit"]);
const STATE_CLASS = { running: "run", failed: "err", cancelled: "cancelled", done: "" };
const baseName = path => path.split(/[\\/]/).filter(Boolean).pop() || path;

export function fileIcon(path) {
  const name = baseName(path).toLowerCase();
  const suffixes = [name, ...[...name.matchAll(/\./g)].map(m => name.slice(m.index + 1)).filter(Boolean)];
  const id = FILE_ICONS.names[name] || suffixes.map(s => FILE_ICONS.exts[s]).find(Boolean) || "DOCUMENT";
  const [view, body] = FILE_ICONS.svgs[id];
  const wrap = document.createElement("span");
  wrap.innerHTML = `<svg class="fi" viewBox="0 0 ${view} ${view}" aria-hidden="true">${body}</svg>`;
  return wrap.firstChild;
}

const fileBadge = path => h("span", { class: "badge" }, h("span", { class: "well" }, fileIcon(path)), h("span", { class: "name" }, baseName(path)));

export const plural = (n, one, many) => `${n} ${n === 1 ? one : many}`;
function toolSummary(tools) {
  const scripts = tools.filter(t => t.name === "codemode").length;
  tools = tools.flatMap(t => t.calls?.length ? t.calls : t.name === "codemode" ? [] : [t]);
  if (!tools.length && scripts) return `Ran ${plural(scripts, "script", "scripts")}`;
  let commands = 0, jobs = 0, reads = 0, searches = 0, fetches = 0, todos = 0, other = 0, failed = 0, cancelled = 0;
  const edited = new Set();
  for (const t of tools) {
    if (t.state === "cancelled") { cancelled++; continue; }
    if (t.state === "failed") failed++;
    if (t.name === "bash") commands++;
    else if (t.name === "background_job") jobs++;
    else if (t.name === "write" || t.name === "edit") edited.add(t.subject || t.id);
    else if (t.name === "read") reads++;
    else if (t.name === "grep" || t.name === "find" || t.name === "ls") searches++;
    else if (/fetch/.test(t.name)) fetches++;
    else if (/todo/.test(t.name)) todos++;
    else other++;
  }
  const parts = [];
  if (commands) parts.push(`ran ${plural(commands, "command", "commands")}`);
  if (edited.size) parts.push(`edited ${plural(edited.size, "file", "files")}`);
  if (reads) parts.push(`read ${plural(reads, "file", "files")}`);
  if (searches) parts.push(`searched ${plural(searches, "time", "times")}`);
  if (fetches) parts.push(`fetched ${plural(fetches, "page", "pages")}`);
  if (jobs) parts.push(plural(jobs, "background job action", "background job actions"));
  if (todos) parts.push("updated todos");
  if (other) parts.push(`called ${plural(other, "tool", "tools")}`);
  if (failed) parts.push(`${failed} failed`);
  if (cancelled) parts.push(`${cancelled} cancelled`);
  const s = parts.join(" · ");
  return s.charAt(0).toUpperCase() + s.slice(1);
}

function toolGroup(tools, open, onToggle, isOpen, toggleCall) {
  const block = h("div", { class: `tools${open ? " open" : ""}` });
  const head = h("button", { onclick: () => { block.classList.toggle("open"); onToggle(block.classList.contains("open")); haptic(4); } },
    icon("chevDown", "chev"), h("span", { class: "sum" }, toolSummary(tools)));
  const toolRow = t => {
    const [verb, iconName] = TOOL_VIEW[t.name] || ["Tool", "tool"];
    const arg = t.name === "background_job" && t.subject ? `· ${t.subject}`
      : TOOL_VIEW[t.name] ? t.subject || "" : [t.name, t.subject].filter(Boolean).join(" · ");
    const subject = FILE_TOOLS.has(t.name) && t.subject ? fileBadge(t.subject) : h("span", { class: "arg" }, arg.replace(/\s+/g, " "));
    return h("div", { class: `item ${STATE_CLASS[t.state] || ""}`, "aria-label": `${verb} ${arg} · ${t.state}` },
      h("span", { class: "lead" }, t.state === "running" ? glyph("pulse") : icon(iconName)),
      h("span", { class: "verb" }, verb), subject);
  };
  const items = tools.map(t => {
    if (t.name !== "codemode" && !t.calls?.length) return toolRow(t);
    const script = !t.calls?.length;
    const key = `${t.id}#${script ? "script" : "calls"}`;
    const nested = h("div", { class: `nested${isOpen(key, !script) ? " open" : ""}` });
    const label = t.helper?.define ? "Define" : t.name === "codemode" ? "Codemode" : t.name;
    const preview = t.helper?.define ? `${t.helper.define}()`
      : t.helper?.use ? `· ${t.helper.use}()` : script ? t.subject?.replace(/\s+/g, " ") : null;
    const head = h("button", { class: `item ${STATE_CLASS[t.state] || ""}`, onclick: () => {
      nested.classList.toggle("open");
      toggleCall(key, nested.classList.contains("open"));
      haptic(4);
    } }, h("span", { class: "lead" }, t.state === "running" ? glyph("pulse") : icon("tool")),
    h("span", { class: "verb" }, label),
    preview && h("span", { class: "arg" }, preview), !script && icon("chevDown", "chev"));
    const children = script ? [
      h("div", { class: "script" }, t.subject),
      t.error && h("div", { class: "script err" }, t.error),
    ] : t.calls.flatMap(call => [
      toolRow(call),
      call.error || call.state === "cancelled" ? h("div", { class: `call-note ${STATE_CLASS[call.state] || ""}` }, call.error || "Cancelled or unfinished") : null,
    ]);
    nested.append(head, h("div", { class: "children" }, children));
    return nested;
  });
  block.append(head, h("div", { class: "rail" }, items));
  return block;
}

function workedFor(ms) {
  const secs = Math.floor(ms / 1000);
  if (secs < 60) return `${secs}s`;
  if (secs < 3600) return `${Math.floor(secs / 60)}m ${secs % 60}s`;
  return `${Math.floor(secs / 3600)}h ${Math.floor(secs / 60) % 60}m`;
}

function workedFold(ms, blocks, open, onToggle, changes) {
  const fold = h("div", { class: `worked${open ? " open" : ""}` });
  const head = h("button", { onclick: () => { fold.classList.toggle("open"); onToggle(fold.classList.contains("open")); haptic(4); } },
    h("span", {}, ms > 0 ? `Worked for ${workedFor(ms)}` : "Worked"), icon("chevDown", "chev"));
  fold.append(h("div", { class: "work-head" }, head, changes), h("div", { class: "body" }, ...blocks));
  return fold;
}

// Providers often end an error with the response body as JSON; its message is the readable part.
function errorSummary(raw) {
  const at = raw.indexOf("{");
  let line = raw;
  if (at >= 0) {
    try {
      const body = JSON.parse(raw.slice(at));
      const message = [body?.error?.message, body?.message, body?.error].find(v => typeof v === "string");
      const status = raw.slice(0, at).trimEnd().replace(/:+$/, "");
      if (message) line = status ? `${status}: ${message}` : message;
    } catch {}
  }
  return line.split(/\s+/).filter(Boolean).join(" ");
}

// Most errors come from the model provider and can't be fixed here, so show one quiet line
// and keep the raw text behind a disclosure for reporting.
export function errorBlock(raw, attempts, fate, hint) {
  const summary = errorSummary(raw);
  const label = fate === "ended" ? summary
    : fate === "retrying" ? `Retrying · ${summary}`
    : attempts > 1 ? `Retried ${attempts} times · ${summary}` : `Retried · ${summary}`;
  const note = [fate === "ended" && attempts > 1 && `Failed after ${attempts} attempts.`, hint && "Send a message to try again."]
    .filter(Boolean).join(" ");
  const expandable = summary !== raw || raw.length > 120;
  const head = h(expandable ? "summary" : "div", { class: "head" }, icon("alert"), h("span", { class: "sum" }, label),
    expandable ? icon("chevDown", "chev") : null);
  return h(expandable ? "details" : "div", { class: `err${fate === "ended" ? "" : " quiet"}` }, head,
    note ? h("div", { class: "note" }, note) : null,
    expandable ? h("div", { class: "raw" }, raw) : null);
}
