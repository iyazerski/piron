import { catalog, levelsOf, modelLabel, modelProvider, reasoningName, scoreQuery, shortModel } from "../data/models.js";
import { h, haptic, itemRow, popover, toast } from "../ui/components.js";
import { icon, modelMark } from "../ui/icons.js";

export function openModelPicker(anchor, { machine, selection, save, isWorking }) {
  let refresh;
  haptic(5);
  popover(anchor, "model-popover", close => {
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
      try {
        await save(change);
        if (after) after();
        else draw();
      } catch (e) { toast({ title: "Couldn't change the model", body: e.message, kind: "error" }); }
    };
    const drawList = () => {
      const models = catalog(machine).ready;
      if (!models) return;
      const { model: current } = selection(models);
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
      const { model: current, reasoning } = selection(models);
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
    refresh = () => { if (root.isConnected) draw(); };
    load();
    return root;
  });
  return refresh;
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
