import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";
import type { Api, Model } from "@earendil-works/pi-ai";
import { hasQuota, modelQuota } from "./lib/quota.ts";

/** The engine reads this status key; its text is `{ provider, windows }` as JSON. */
export const STATUS_KEY = "piron-quota";
const EVERY_MS = 60_000;

export default function (pi: ExtensionAPI) {
	let last: { provider: string; at: number } | undefined;
	const reading = new Map<string, { id: string }>();
	const refresh = (ctx: ExtensionContext, model: Model<Api> | undefined, force: boolean) => {
		if (!model || !hasQuota(model)) return;
		const { provider, id } = model;
		if (reading.get(provider)?.id === id) return;
		if (!force && last?.provider === provider && Date.now() - last.at < EVERY_MS) return;
		last = { provider, at: Date.now() };
		// Limits can differ by model, but the engine stores one report per provider.
		const request = { id };
		reading.set(provider, request);
		modelQuota(pi, ctx.modelRegistry, model)
			.then(windows => {
				if (reading.get(provider) === request) ctx.ui.setStatus(STATUS_KEY, JSON.stringify({ provider, windows }));
			})
			// Stale quota stays shown; the next turn tries again.
			.catch(() => {})
			.finally(() => { if (reading.get(provider) === request) reading.delete(provider); });
	};
	pi.on("session_start", (_event, ctx) => refresh(ctx, ctx.model, true));
	pi.on("model_select", (event, ctx) => refresh(ctx, event.model, true));
	pi.on("turn_end", (_event, ctx) => refresh(ctx, ctx.model, false));
	pi.on("agent_end", (_event, ctx) => refresh(ctx, ctx.model, true));
}
