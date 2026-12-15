import { icon } from "../ui/icons.js";
import { esc, h, haptic } from "../ui/components.js";

function highlight(code, lang) {
  lang = (lang || "").toLowerCase();
  if (!lang || !window.hljs?.getLanguage(lang)) return esc(code);
  return hljs.highlight(code, { language: lang, ignoreIllegals: true }).value;
}

function inline(text) {
  // Code spans first, so their contents stay literal.
  const codes = [];
  let s = text.replace(/`([^`]+)`/g, (_, c) => `\u0000${codes.push(c) - 1}\u0000`);
  s = esc(s)
    .replace(/\[([^\]]+)\]\(((?:https?:\/\/|#)[^)\s]*)\)/g, '<a href="$2" target="_blank" rel="noopener">$1</a>')
    .replace(/(^|[\s(])(https?:\/\/[^\s<)]*[^\s<).,;:!?])/g, '$1<a href="$2" target="_blank" rel="noopener">$2</a>')
    .replace(/\*\*(.+?)\*\*/g, "<strong>$1</strong>")
    .replace(/(^|[^\w*])\*(?!\s)(.+?)(?<!\s)\*(?!\w)/g, "$1<em>$2</em>")
    .replace(/~~(.+?)~~/g, "<del>$1</del>")
    .replace(/^\[( |x|X)\] /, (_, x) => (x === " " ? "☐ " : "☑ "));
  return s.replace(/\u0000(\d+)\u0000/g, (_, n) => `<code>${esc(codes[n])}</code>`);
}

export function markdownBody(src) {
  const body = h("div", { class: "md", html: markdown(src) });
  if (!src?.includes("$")) return body;
  const walker = document.createTreeWalker(body, window.NodeFilter.SHOW_TEXT);
  const nodes = [];
  while (walker.nextNode()) nodes.push(walker.currentNode);
  for (const node of nodes) {
    if (node.parentElement.closest("a, code, pre")) continue;
    const text = node.textContent;
    const fragment = document.createDocumentFragment();
    let at = 0;
    for (const match of text.matchAll(/(^|\s)\$([\p{L}][\p{L}\p{N}_:-]*)/gu)) {
      const name = match[2].replace(/:+$/, "");
      const start = match.index + match[1].length;
      const end = start + 1 + name.length;
      fragment.append(text.slice(at, start), h("span", { class: "skill-mention" }, text.slice(start, end)));
      at = end;
    }
    if (at) {
      fragment.append(text.slice(at));
      node.replaceWith(fragment);
    }
  }
  return body;
}

const indentOf = line => line.match(/^\s*/)[0].replace(/\t/g, "    ").length;
const LIST_ITEM = /^(\s*)([-*+]|\d+[.)])\s+(.*)$/;
const TABLE_RULE = /^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)*\|?\s*$/;
const startsBlock = (line, next) =>
  /^\s*(```|~~~)/.test(line) || /^#{1,6}\s/.test(line) || /^\s*>/.test(line) || LIST_ITEM.test(line) ||
  (line.includes("|") && next != null && TABLE_RULE.test(next));

function codeBlock(code, lang) {
  return `<div class="code"><div class="head"><span>${esc(lang || "")}</span>` +
    `<button class="copy" data-copy>${icon("copy").outerHTML}<span>Copy</span></button></div>` +
    `<pre><code>${highlight(code, lang)}</code></pre></div>`;
}

function markdown(src) {
  const lines = (src || "").replace(/\r/g, "").split("\n");
  const out = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    let m;
    if ((m = line.match(/^\s*(```+|~~~+)\s*([\w+#.-]*)/))) {
      const fence = m[1], code = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith(fence)) code.push(lines[i++]);
      i++;
      out.push(codeBlock(code.join("\n"), m[2]));
    } else if (!line.trim()) {
      i++;
    } else if ((m = line.match(/^(#{1,6})\s+(.*?)\s*#*$/))) {
      const level = Math.min(m[1].length + 1, 4);
      out.push(`<h${level}>${inline(m[2])}</h${level}>`);
      i++;
    } else if (/^\s*([-*_])(\s*\1){2,}\s*$/.test(line)) {
      out.push("<hr>");
      i++;
    } else if (/^\s*>/.test(line)) {
      const quote = [];
      while (i < lines.length && /^\s*>/.test(lines[i])) quote.push(lines[i++].replace(/^\s*>\s?/, ""));
      out.push(`<blockquote>${markdown(quote.join("\n"))}</blockquote>`);
    } else if (line.includes("|") && TABLE_RULE.test(lines[i + 1] || "")) {
      const cells = l => l.trim().replace(/^\||\|$/g, "").split("|").map(c => inline(c.trim()));
      const head = cells(line);
      i += 2;
      const rows = [];
      while (i < lines.length && lines[i].includes("|") && lines[i].trim()) rows.push(cells(lines[i++]));
      out.push(`<div class="table"><table><thead><tr>${head.map(c => `<th>${c}</th>`).join("")}</tr></thead><tbody>` +
        rows.map(r => `<tr>${r.map(c => `<td>${c}</td>`).join("")}</tr>`).join("") + "</tbody></table></div>");
    } else if (LIST_ITEM.test(line)) {
      const [html, next] = list(lines, i);
      out.push(html);
      i = next;
    } else {
      const para = [];
      while (i < lines.length && lines[i].trim() && (!para.length || !startsBlock(lines[i], lines[i + 1]))) para.push(lines[i++]);
      out.push(`<p>${para.map(l => inline(l.trim())).join("<br>")}</p>`);
    }
  }
  return out.join("");
}

function list(lines, start) {
  const base = indentOf(lines[start]);
  const first = lines[start].match(LIST_ITEM)[2];
  const ordered = /\d/.test(first);
  const sameKind = m => /\d/.test(m[2]) === ordered;
  const items = [];
  let i = start;
  while (i < lines.length) {
    const line = lines[i];
    if (!line.trim()) {
      const next = lines[i + 1];
      const nm = next?.match(LIST_ITEM);
      if (next != null && next.trim() && (indentOf(next) > base || (nm && sameKind(nm) && indentOf(next) === base))) { i++; continue; }
      break;
    }
    const m = line.match(LIST_ITEM);
    const ind = indentOf(line);
    if (m && ind <= base + 1 && !sameKind(m)) break;
    if (m && ind <= base + 1) items.push({ text: [m[3]], sub: [] });
    else if (ind > base && items.length) {
      const item = items[items.length - 1];
      if (!item.sub.length && !LIST_ITEM.test(line) && !/^\s*(```|~~~)/.test(line)) item.text.push(line.trim());
      else item.sub.push(line);
    } else break;
    i++;
  }
  const tag = ordered ? "ol" : "ul";
  const body = items.map(item => {
    let sub = "";
    if (item.sub.length) {
      const cut = Math.min(...item.sub.filter(l => l.trim()).map(indentOf));
      sub = markdown(item.sub.map(l => l.slice(Math.min(cut, indentOf(l)))).join("\n"));
    }
    return `<li>${inline(item.text.join(" "))}${sub}</li>`;
  }).join("");
  const from = ordered ? parseInt(first, 10) : 1;
  return [`<${tag}${from !== 1 ? ` start="${from}"` : ""}>${body}</${tag}>`, i];
}

document.addEventListener("click", async e => {
  const btn = e.target.closest("[data-copy]");
  if (!btn) return;
  const code = btn.closest(".code")?.querySelector("pre")?.textContent ?? btn.dataset.copy;
  await copyText(code);
  const label = btn.querySelector("span");
  if (label) { label.textContent = "Copied"; setTimeout(() => (label.textContent = "Copy"), 1400); }
});

export async function copyText(text) {
  try { await navigator.clipboard.writeText(text); }
  catch {
    const area = h("textarea", { style: { position: "fixed", opacity: "0" } });
    area.value = text;
    document.body.append(area);
    area.select();
    document.execCommand("copy");
    area.remove();
  }
  haptic();
}
