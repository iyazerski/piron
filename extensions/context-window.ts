import { readFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";

type Model = NonNullable<ExtensionContext["model"]>;

// Child pi processes load only this extension, without the parent chat's tools.
export default function (pi: ExtensionAPI) {
	installContextWindow(pi);
}

export function installContextWindow(pi: ExtensionAPI) {
	const socket = process.env.PIRON_ENGINE_SOCKET;
	const settings = socket && join(dirname(socket), "settings.json");
	const original = new WeakMap<Model, number>();
	let limit = Number(process.env.PIRON_CONTEXT_WINDOW_LIMIT);

	// pi reuses model objects across selections. Keep each original window for when the override is cleared.
	function setWindow(model: Model) {
		const window = original.get(model) ?? model.contextWindow;
		const size = limit > 0 ? limit : window;
		if (size === model.contextWindow) return;
		original.set(model, window);
		model.contextWindow = size;
	}

	function apply({ model, modelRegistry }: ExtensionContext, all: boolean) {
		if (model) setWindow(model);
		// Keep available models in sync on startup and settings changes, including virtual routing targets.
		if (all || model?.api === "pi-virtual") {
			for (const target of modelRegistry.getAvailable()) setWindow(target);
		}
	}

	async function refresh(ctx: ExtensionContext, startup = false) {
		// A chat's pi can outlive a settings change. Input runs before pi checks compaction.
		const previous = limit;
		if (settings) {
			try {
				const { contextWindowLimit } = JSON.parse(await readFile(settings, "utf8"));
				if (contextWindowLimit === null) limit = 0;
				else if (Number.isSafeInteger(contextWindowLimit) && contextWindowLimit > 0) limit = contextWindowLimit;
			} catch (error) {
				// Piron doesn't write settings.json until the first change.
				if ((error as NodeJS.ErrnoException).code !== "ENOENT") console.error("Reading Piron settings:", error);
			}
		}
		apply(ctx, startup || previous !== limit);
	}

	// A child can inherit an older limit from a long-lived chat.
	pi.on("session_start", (_, ctx) => refresh(ctx, true));
	pi.on("model_select", (_, ctx) => refresh(ctx));
	pi.on("input", (_, ctx) => refresh(ctx));
	// Tool continuations skip input. pi checks for compaction just after turn_end.
	pi.on("turn_end", (_, ctx) => refresh(ctx));
	return refresh;
}
