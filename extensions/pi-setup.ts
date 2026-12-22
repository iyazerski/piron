import { getAgentDir, ModelRuntime, SettingsManager, type ExtensionAPI, type ExtensionCommandContext } from "@earendil-works/pi-coding-agent";
import { accounts, signIn, signOut } from "./lib/accounts.ts";
import { setMcpEnabled, signInMcp } from "./lib/mcp.ts";
import { fetchProviderModels, setProviderKey, type FetchModelsRequest } from "./lib/providers.ts";
import { accountQuota } from "./lib/quota.ts";
import { resources, setPackageEnabled, type Change } from "./lib/resources.ts";

type Request =
	| { topic: "resources"; change?: Change }
	| { topic: "setWebAccess"; enabled: boolean }
	| { topic: "accounts" }
	| { topic: "quota" }
	| { topic: "signIn"; provider: string; apiKey: boolean }
	| { topic: "signOut"; provider: string }
	| { topic: "setProviderKey"; provider: string; key: string | null }
	| ({ topic: "fetchProviderModels" } & FetchModelsRequest)
	| { topic: "setMcpEnabled"; server: string; enabled: boolean }
	| { topic: "mcpSignIn"; server: string; reauth?: boolean };

async function answer(pi: ExtensionAPI, ctx: ExtensionCommandContext, request: Request): Promise<unknown> {
	switch (request.topic) {
		case "resources": return resources(getAgentDir(), ctx.cwd, request.change);
		case "setWebAccess":
			if (!await setPackageEnabled(getAgentDir(), ctx.cwd, "pi-web-access", request.enabled)) {
				throw new Error("pi-web-access isn't installed in pi's settings");
			}
			return;
		case "quota": return accountQuota(pi, ctx.modelRegistry);
		case "setMcpEnabled": return setMcpEnabled(getAgentDir(), request.server, request.enabled);
		case "mcpSignIn": return signInMcp(ctx, getAgentDir(), request.server, request.reauth);
	}

	// The runtime `pi auth` uses, which has providers whose catalog fills only after sign-in.
	const runtime = await ModelRuntime.create({ allowModelNetwork: false, signal: AbortSignal.timeout(15_000) });
	switch (request.topic) {
		case "accounts": return accounts(runtime);
		case "signOut": return signOut(runtime, request.provider);
		case "setProviderKey": return setProviderKey(runtime, request.provider, request.key);
		case "fetchProviderModels": return fetchProviderModels(runtime, request);
		case "signIn": {
			const settings = SettingsManager.create(ctx.cwd, getAgentDir());
			return signIn(runtime, ctx.ui, request.provider, request.apiKey, () => settings.getOrCreateDeviceId());
		}
	}
}

/**
 * Answers Piron's Settings about pi's own setup. The engine runs it in a pi with no session, sends
 * one command, and reads the answer from a notification.
 */
export default function (pi: ExtensionAPI) {
	pi.registerCommand("piron-setup", {
		description: "Answer Piron's Settings about pi's setup",
		handler: async (args, ctx) => {
			let pironSetup;
			try {
				pironSetup = { ok: await answer(pi, ctx, JSON.parse(args)) ?? null };
			} catch (e) {
				pironSetup = { error: e instanceof Error ? e.message : String(e) };
			}
			ctx.ui.notify(JSON.stringify({ pironSetup }), "info");
		},
	});
}
