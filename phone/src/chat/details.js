import { icon } from "../ui/icons.js";
import { h, haptic, sheet } from "../ui/components.js";
import { call, poller } from "../data/transport.js";
import { store } from "../data/store.js";
import { fileIcon, plural } from "./messages.js";
import { chatHash, go, offlineBanner } from "../navigation.js";

function prIcon(url) {
  let host = "";
  try { host = new URL(url).hostname.toLowerCase(); } catch {}
  if (host.includes("github")) return "github";
  if (host.includes("bitbucket") || String(url).includes("/pull-requests/")) return "bitbucket";
  return "fetch";
}

/** Like "331.8k/272k". */
function contextReadout({ tokens, window: size }) {
  const k = value => (Math.round(value / 100) / 10) + "k";
  return (tokens == null ? "—" : k(tokens)) + "/" + k(size);
}

function parsePatch(patch) {
  const files = [];
  let file = null, hunk = null, oldNo = 0, newNo = 0;
  for (const line of patch.split("\n")) {
    if (line.startsWith("diff --git ")) {
      file = { path: line.match(/ b\/(.*)$/)?.[1] || line.slice(11), hunks: [], additions: 0, deletions: 0, note: "", lines: 0 };
      files.push(file);
      hunk = null;
    } else if (!file) {
      continue;
    } else if (line.startsWith("@@")) {
      const m = line.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@(.*)/);
      oldNo = Number(m?.[1] || 0);
      newNo = Number(m?.[2] || 0);
      hunk = { head: line, lines: [] };
      file.hunks.push(hunk);
    } else if (!hunk) {
      if (line.startsWith("+++ ") && line !== "+++ /dev/null") file.path = line.slice(4).replace(/^b\//, "");
      else if (line.startsWith("Binary files")) file.note = "Binary file";
    } else if (line[0] === "+") {
      hunk.lines.push(["add", null, newNo++, line.slice(1)]);
      file.additions++;
    } else if (line[0] === "-") {
      hunk.lines.push(["del", oldNo++, null, line.slice(1)]);
      file.deletions++;
    } else if (line[0] === " ") {
      hunk.lines.push(["ctx", oldNo++, newNo++, line.slice(1)]);
    }
  }
  for (const f of files) f.lines = f.hunks.reduce((n, h) => n + h.lines.length, 0);
  return files;
}

const FOLD_LINES = 400;

function fileStats({ additions, deletions }) {
  return [
    additions > 0 && h("span", { class: "plus" }, `+${additions}`),
    deletions > 0 && h("span", { class: "minus" }, `−${deletions}`),
  ];
}

function diffFile(file) {
  const body = h("div", { class: "dbody" });
  const fill = () => {
    if (body.childElementCount) return;
    if (!file.hunks.length) { body.append(h("div", { class: "dnote" }, file.note || "No line changes")); return; }
    let widest = 0;
    for (const hunk of file.hunks) {
      body.append(h("div", { class: "dhunk" }, hunk.head));
      const rows = document.createDocumentFragment();
      for (const [kind, o, n, text] of hunk.lines) {
        const no = n ?? o;
        widest = Math.max(widest, no);
        rows.append(h("div", { class: `dl d${kind}` }, h("span", { class: "no" }, no), h("span", { class: "src" }, text || " ")));
      }
      body.append(rows);
    }
    body.style.setProperty("--nw", String(widest).length);
  };
  const slash = file.path.lastIndexOf("/");
  const head = h("summary", {}, icon("chevDown", "chev"), fileIcon(file.path),
    h("span", { class: "path" }, slash >= 0 ? h("span", { class: "dir" }, file.path.slice(0, slash + 1)) : null, file.path.slice(slash + 1)),
    fileStats(file));
  const el = h("details", { class: "dfile" }, head, body);
  el.addEventListener("toggle", () => el.open && fill());
  el.open = file.lines <= FOLD_LINES;
  return {
    el, path: file.path, additions: file.additions, deletions: file.deletions,
    reveal() {
      el.open = true;
      fill();
      el.scrollIntoView({ block: "start" });
    },
  };
}

function changedFiles(files) {
  haptic(5);
  sheet(close => {
    const tree = h("div", { class: "dtree" });
    const folders = new Map();
    for (const file of files) {
      const parts = file.path.split("/");
      const name = parts.pop();
      let parent = tree, path = "";
      for (const part of parts) {
        path += part + "/";
        if (!folders.has(path)) {
          const folder = h("details", { open: true }, h("summary", {}, icon("chevDown"), part));
          parent.append(folder);
          folders.set(path, folder);
        }
        parent = folders.get(path);
      }
      parent.append(h("button", {
        "aria-label": file.path,
        onclick: () => { close(); file.reveal(); },
      }, fileIcon(file.path), h("span", { class: "name" }, name), fileStats(file)));
    }
    return [h("h2", {}, "Changed files"), tree];
  });
}

function quotaLimit({ label, used, resetsAt, spent, limit }) {
  const money = value => `$${value.toFixed(2)}`;
  const amount = spent != null && limit != null ? `${money(spent)} of ${money(limit)}` : `${Math.round(used * 100)}% used`;
  const left = (resetsAt - Date.now()) / 1000;
  const reset = !resetsAt ? ""
    : left < 86400 ? `Resets in ${left < 3600 ? `${Math.max(1, Math.floor(left / 60))}m` : `${Math.floor(left / 3600)}h`}`
    : `Resets ${new Date(resetsAt).toLocaleDateString(undefined, { month: "short", day: "numeric" })}`;
  const fraction = Math.min(1, Math.max(0, used));
  const tone = fraction >= 0.9 ? "var(--danger)" : fraction >= 0.75 ? "var(--warning)" : "var(--accent)";
  return h("div", { class: "limit" },
    h("div", { class: "limit-head" }, h("span", {}, label), h("span", {}, amount)),
    h("div", { class: "meter", role: "meter", "aria-label": label, "aria-valuenow": Math.round(fraction * 100), "aria-valuemin": 0, "aria-valuemax": 100 },
      h("div", { style: { width: `${fraction * 100}%`, background: tone } })),
    reset && h("p", {}, reset));
}

export function detailsView(machine, id, fromChat, chatFromList) {
  const cached = store.chats?.find(c => c.id === id && c.machine === machine);
  const back = () => { haptic(5); fromChat ? history.back() : go(chatHash(machine, id)); };
  const bar = h("div", { class: "bar floating" }, h("div", { class: "bar-card glass" },
    h("button", { class: "circle", "aria-label": "Back", onclick: back }, icon("back")),
    h("div", { class: "grow" }, h("div", { class: "t" }, "Chat details"), h("div", { class: "s" }, cached?.title || " ")),
    h("div", { class: "circle" })));
  const body = h("div", { class: "chat-details" }, h("div", { class: "skeleton", style: { height: "120px" } }));
  const offline = offlineBanner();
  const el = h("div", { class: "view" }, h("div", { class: "scroll" }, body), bar, offline.el);
  let gone = false;
  const poll = poller(async () => {
    try {
      const d = await call(machine, "chat_details", { chat: id });
      if (gone) return;
      const cost = d.spent.cost > 0 && d.spent.cost < 0.01 ? "<$0.01" : `$${d.spent.cost.toFixed(2)}`;
      body.replaceChildren(
        h("section", {},
          h("h2", {}, "Chat changes"),
          d.changes?.files ? h("a", { class: "turn-changes", href: `${chatHash(machine, id)}/changes/chat` }, icon("diff"),
            plural(d.changes.files, "file", "files"),
            h("span", { class: "plus" }, `+${d.changes.additions}`),
            h("span", { class: "minus" }, `−${d.changes.deletions}`), icon("chevRight", "chev"))
            : h("p", {}, d.changesError || "No changes yet")),
        h("section", {}, h("h2", {}, "Pull requests"), d.pullRequests.length
          ? d.pullRequests.map(pr => h("a", { class: "pr-link", href: pr.url, target: "_blank", rel: "noopener noreferrer" }, icon(prIcon(pr.url)), pr.state ? icon(`pr-${pr.state}`, `pr-state ${pr.state}`) : "", pr.label))
          : h("p", {}, "No PR links yet")),
        d.quota?.length ? h("section", {}, h("h2", {}, "Usage limits"), d.quota.map(quotaLimit)) : "",
        h("section", {}, h("h2", {}, "Current session"),
          h("p", {}, [plural(d.compactions, "compaction", "compactions"),
            d.contextUsage?.window > 0 && `${contextReadout(d.contextUsage)} context`, cost].filter(Boolean).join(" · "))));
    } catch (e) {
      if (!gone) body.replaceChildren(h("div", { class: "dempty" }, `Couldn't load details: ${e.message}`));
      throw e;
    }
  }, () => 15000);
  return { kind: "details", chatFromList, el, destroy() { gone = true; poll.stop(); offline.stop(); } };
}

export function changesView(machine, id, turn, fromChat, chatFromList) {
  const whole = turn === "chat";
  const cached = store.chats?.find(c => c.id === id && c.machine === machine);
  const back = () => { haptic(5); fromChat ? history.back() : go(chatHash(machine, id)); };
  let gone = false;
  let loading = false;
  let files = [];
  const filesBtn = h("button", {
    class: "circle", "aria-label": "Show changed files", onclick: () => changedFiles(files),
  }, icon("folder"));
  function setFiles(next) {
    files = next;
    filesBtn.classList.toggle("hide", whole && files.length < 2);
    filesBtn.style.visibility = files.length < 2 ? "hidden" : "";
  }
  const refreshBtn = whole ? h("button", { class: "circle", "aria-label": "Refresh changes", onclick: () => { haptic(5); load(); } }, icon("refresh")) : null;
  const bar = h("div", { class: "bar floating" }, h("div", { class: "bar-card glass" },
    h("button", { class: "circle", "aria-label": "Back", onclick: back }, icon("back")),
    h("div", { class: "grow" }, h("div", { class: "t" }, whole ? "Chat changes" : "Turn changes"), h("div", { class: "s" }, cached?.title || " ")),
    filesBtn, refreshBtn));
  const body = h("div", { class: "diff" }, h("div", { class: "skeleton", style: { height: "120px" } }));
  const offline = offlineBanner();
  const el = h("div", { class: "view" }, h("div", { class: "scroll" }, body), bar, offline.el);
  function load() {
    if (loading) return;
    loading = true;
    setFiles([]);
    if (refreshBtn) refreshBtn.disabled = true;
    call(machine, whole ? "chat_changes" : "turn_changes", whole ? { chat: id } : { chat: id, turn }).then(d => {
      loading = false;
      if (refreshBtn) refreshBtn.disabled = false;
      if (gone) return;
      setFiles(parsePatch(d.patch || "").map(diffFile));
      const notes = [!files.length && (whole ? "No changes in this chat" : "No changes this turn"), d.truncated && "The diff is too large to show whole."];
      body.replaceChildren(...notes.filter(Boolean).map(n => h("div", { class: "dempty" }, n)), ...files.map(file => file.el));
    }, e => {
      loading = false;
      if (refreshBtn) refreshBtn.disabled = false;
      if (!gone) body.replaceChildren(h("div", { class: "dempty" }, `Couldn't load the changes: ${e.message}`));
    });
  }
  load();
  return { kind: "changes", chatFromList: fromChat && chatFromList, el, destroy() { gone = true; offline.stop(); } };
}
