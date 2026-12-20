import { getAgentDir, ModelRuntime, SettingsManager, type ExtensionAPI } from "@earendil-works/pi-coding-agent";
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

/**
 * Answers Piron's Settings about pi's own setup. The engine runs it in a pi with no session, sends
 * one command, and reads the answer from a notification.
 */
export default function (pi: ExtensionAPI) {
	pi.registerCommand("piron-setup", {
		description: "Answer Piron's Settings about pi's setup",
		handler: async (args, ctx) => {
			let answer;
			try {
				const request = JSON.parse(args) as Request;
				if (request.topic === "resources") {
					answer = { ok: await resources(getAgentDir(), ctx.cwd, request.change) };
				} else if (request.topic === "setWebAccess") {
					const found = await setPackageEnabled(getAgentDir(), ctx.cwd, "pi-web-access", Boolean(request.enabled));
					if (!found) throw new Error("pi-web-access isn't installed in pi's settings");
					answer = { ok: null };
				} else if (request.topic === "quota") {
					answer = { ok: await accountQuota(pi, ctx.modelRegistry) };
				} else if (request.topic === "setMcpEnabled") {
					setMcpEnabled(getAgentDir(), request.server, request.enabled);
					answer = { ok: null };
				} else if (request.topic === "mcpSignIn") {
					await signInMcp(ctx, getAgentDir(), request.server, Boolean(request.reauth));
					answer = { ok: null };
				} else {
					// The runtime `pi auth` uses, which has providers whose catalog fills only after sign-in.
					const runtime = await ModelRuntime.create({ allowModelNetwork: false, signal: AbortSignal.timeout(15_000) });
					if (request.topic === "accounts") {
						answer = { ok: accounts(runtime) };
					} else if (request.topic === "signOut") {
						await signOut(runtime, request.provider);
						answer = { ok: null };
					} else if (request.topic === "setProviderKey") {
						await setProviderKey(runtime, request.provider, request.key);
						answer = { ok: null };
					} else if (request.topic === "fetchProviderModels") {
						answer = { ok: await fetchProviderModels(runtime, request) };
					} else {
						const settings = SettingsManager.create(ctx.cwd, getAgentDir());
						await signIn(runtime, ctx.ui, request.provider, request.apiKey, () => settings.getOrCreateDeviceId());
						answer = { ok: null };
					}
				}
			} catch (e) {
				answer = { error: e instanceof Error ? e.message : String(e) };
			}
			ctx.ui.notify(JSON.stringify({ pironSetup: answer }), "info");
		},
	});
}
