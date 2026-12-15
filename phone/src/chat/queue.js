import { h, toast } from "../ui/components.js";
import { icon } from "../ui/icons.js";

export function messageQueue({ api, refresh, withSkillRefs, isWorking }) {
  const queueRows = h("div", { class: "queue-rows" });
  const queueEditor = h("div", { class: "queue-editor hide" });
  const queuePanel = h("div", { class: "waiting glass hide" }, queueRows, queueEditor);
  let queueEdit = null;

  function drawQueue(queued) {
    queuePanel.classList.toggle("hide", !queued.length && !queueEdit);
    const header = h("div", { class: "queue-head" }, h("strong", {}, `Queued · ${queued.length}`));
    if (queued.length && !isWorking()) header.append(h("button", { class: "btn", onclick: async () => {
      try { await api("resume_queue"); refresh(); }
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
          refresh();
        } catch (e) { toast({ title: "Couldn't remove the queued message", body: e.message, kind: "error" }); }
      } }, icon("trash")),
      h("button", { "aria-label": "Send queued message now", onclick: async () => {
        try {
          await api("steer_queued_message", { id: message.id });
          if (queueEdit?.id === message.id) closeQueueEditor();
          refresh();
        } catch (e) { toast({ title: "Couldn't steer the queued message", body: e.message, kind: "error" }); }
      } }, icon("send")))));
  }

  function closeQueueEditor() {
    queueEdit = null;
    queueEditor.classList.add("hide");
    queueEditor.replaceChildren();
    queuePanel.classList.toggle("hide", !queueRows.querySelector(".queue-row"));
  }

  function editQueue(message) {
    const field = h("textarea", { rows: 3, "aria-label": "Edit queued message", spellcheck: "true" });
    field.value = message.text;
    queueEdit = { id: message.id, field };
    const cancel = h("button", { class: "btn", onclick: closeQueueEditor }, "Cancel");
    const save = h("button", { class: "btn primary", onclick: async () => {
      save.disabled = cancel.disabled = true;
      try {
        await api("edit_queued_message", { id: message.id, text: withSkillRefs(field.value.trim()) });
        if (queueEdit?.field === field) closeQueueEditor();
        refresh();
      } catch (e) { toast({ title: "Couldn't edit the queued message", body: e.message, kind: "error" }); }
      finally { save.disabled = cancel.disabled = false; }
    } }, "Save");
    queueEditor.classList.remove("hide");
    queueEditor.replaceChildren(field, h("div", { class: "queue-actions" }, cancel, save));
    field.focus();
  }

  return { el: queuePanel, update: drawQueue };
}
