import { call } from "./transport.js";

export const shortModel = m => (m || "").split("/").pop();
export const modelProvider = m => {
  const i = (m || "").indexOf("/");
  return i > 0 ? m.slice(0, i) : "";
};
export const modelLabel = m => m.label || shortModel(m.id) || m.id;
export const reasoningName = level => ({ xhigh: "X-High" })[level] || (level ? level[0].toUpperCase() + level.slice(1) : "");

export function scoreQuery(query, value) {
  if (!query) return 0;
  const needle = query.toLowerCase();
  let n = 0, score = 0, prev = false, boundary = true;
  for (const c of (value || "").toLowerCase()) {
    if (n < needle.length && c === needle[n]) {
      score += 10 + (prev ? 12 : 0) + (boundary ? 8 : 0);
      prev = true;
      n++;
    } else {
      prev = false;
    }
    boundary = !/[a-z0-9]/i.test(c);
  }
  return n === needle.length ? score : null;
}

const catalogs = new Map();
export function catalog(machine, refresh = false) {
  let entry = catalogs.get(machine);
  if (!entry) {
    entry = { ready: null, checked: 0, loading: false };
    catalogs.set(machine, entry);
  }
  if (!entry.loading && (refresh || Date.now() - entry.checked >= 10000)) {
    entry.loading = true;
    entry.promise = call(machine, "list_models").then(result => {
      entry.checked = Date.now();
      entry.default = result.default;

      const models = result.models || [];
      // Protocol 7 engines predating per-model defaults only send the catalog default.
      for (const model of models) {
        if ("defaultReasoning" in model) continue;
        const levels = model.reasoningLevels || [];
        const normal = model.id === result.default ? result.defaultReasoning : "medium";
        model.defaultReasoning = levels.includes(normal) ? normal : levels.includes("medium") ? "medium" : levels[0];
      }
      return (entry.ready = models);
    }, error => { entry.checked = Date.now(); throw error; })
      .finally(() => { entry.loading = false; });
  }
  return entry;
}

export function levelsOf(models, model) {
  const own = models.find(m => m.id === model)?.reasoningLevels;
  return own || [];
}
