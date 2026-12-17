import { readFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { type ExtensionAPI, type ExtensionContext, getAgentDir } from "@earendil-works/pi-coding-agent";

type Model = NonNullable<ExtensionContext["model"]>;

// Only models defined in models.json are custom. modelOverrides alone doesn't
// turn a built-in model into one whose window Piron can raise.
async function customModels(): Promise<Set<string>> {
	const ids = new Set<string>();
	try {
		const text = await readFile(join(getAgentDir(), "models.json"), "utf8");
		// Match pi's JSON reader: BOM, line comments and trailing commas are allowed.
		const json = text.replace(/^\uFEFF/, "")
			.replace(/"(?:\\.|[^"\\])*"|\/\/[^\n]*/g, (match) => match.startsWith('"') ? match : "")
			.replace(/"(?:\\.|[^"\\])*"|,(\s*[}\]])/g, (match, tail) => tail ?? match);
		const providers: Record<string, { models?: { id: string }[] }> = JSON.parse(json).providers;
		for (const [provider, config] of Object.entries(providers)) {
			for (const model of config.models ?? []) ids.add(provider + "/" + model.id);
		}
	} catch {
		// pi reports invalid configs itself. Parse errors can contain credentials.
		return new Set();
	}
	return ids;
}

export default async function (pi: ExtensionAPI) {
	const socket = process.env.PIRON_ENGINE_SOCKET;
	const settings = socket && join(dirname(socket), "settings.json");
	const original = new WeakMap<Model, number>();
	const custom = await customModels();
	let limit = Number(process.env.PIRON_CONTEXT_WINDOW_LIMIT);

	// pi reuses model objects across selections. Keep the configured size so raising
	// or clearing the cap also works when switching back to a previously used model.
	function setWindow(model: Model) {
		const window = original.get(model) ?? model.contextWindow;
		let size = window;
		if (limit > 0) {
			size = custom.has(`${model.provider}/${model.id}`) ? limit : Math.min(window, limit);
		}
		if (size === model.contextWindow) return;
		original.set(model, window);
		model.contextWindow = size;
	}

	function apply({ model, modelRegistry }: ExtensionContext, all: boolean) {
		if (model) setWindow(model);
		// Catalog probes need all models. A virtual model can route to any available target.
		if (all || model?.api === "pi-virtual") {
			for (const target of modelRegistry.getAvailable()) setWindow(target);
		}
	}

	async function refresh(_: unknown, ctx: ExtensionContext) {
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
		apply(ctx, previous !== limit);
	}

	pi.on("session_start", (_, ctx) => apply(ctx, true));
	pi.on("model_select", refresh);
	pi.on("input", refresh);
}
