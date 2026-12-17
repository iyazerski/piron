import { readFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";

type Model = NonNullable<ExtensionContext["model"]>;

export default function (pi: ExtensionAPI) {
	const socket = process.env.PIRON_ENGINE_SOCKET;
	const settings = socket && join(dirname(socket), "settings.json");
	const original = new WeakMap<Model, number>();
	let limit = Number(process.env.PIRON_CONTEXT_WINDOW_LIMIT);

	// pi reuses model objects across selections. Keep the configured size so raising
	// or clearing the cap also works when switching back to a previously used model.
	function cap(model: Model) {
		const window = original.get(model) ?? model.contextWindow;
		const capped = limit > 0 ? Math.min(window, limit) : window;
		if (capped === model.contextWindow) return;
		original.set(model, window);
		model.contextWindow = capped;
	}

	function apply({ model, modelRegistry }: ExtensionContext) {
		if (!model) return;
		cap(model);
		// pi checks a virtual model's routed target before each request.
		if (model.api === "pi-virtual") {
			for (const target of modelRegistry.getAvailable()) cap(target);
		}
	}

	async function refresh(_: unknown, ctx: ExtensionContext) {
		// A chat's pi can outlive a settings change. Input runs before pi checks compaction.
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
		apply(ctx);
	}

	pi.on("session_start", (_, ctx) => apply(ctx));
	pi.on("model_select", refresh);
	pi.on("input", refresh);
}
