import { expect, test } from "bun:test";
import type { ExtensionUIContext } from "@earendil-works/pi-coding-agent";
import quota, { STATUS_KEY } from "../quota.ts";
import { accountQuota } from "../lib/quota.ts";
import { type ProviderInput, withTestSession } from "./helpers.ts";

const cost = { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 };
const provider = (baseUrl: string, apiKey: string, ...ids: string[]): ProviderInput => ({ api: "openai-completions", baseUrl, apiKey,
	models: ids.map(id => ({ id, name: id, input: ["text"], reasoning: true, cost, contextWindow: 10000, maxTokens: 1000 })) });

async function reports(providers: Record<string, ProviderInput>, model: [string, string], extra = [] as Parameters<typeof withTestSession>[0]) {
	const seen: { provider: string; windows: unknown[] }[] = [];
	await withTestSession([quota, ...extra], async (session) => {
		const setStatus = (key: string, text: string | undefined) => { if (key === STATUS_KEY && text) seen.push(JSON.parse(text)); };
		await session.bindExtensions({ uiContext: { setStatus } as unknown as ExtensionUIContext });
		await session.setModel(session.modelRuntime.getModel(...model)!);
		for (let i = 0; i < 100 && !seen.some(r => r.provider === model[0]); i++) await Bun.sleep(10);
	}, providers);
	return seen.filter(r => r.provider === model[0]);
}

test("reports Codex rate windows and the workspace budget", async () => {
	const claims = Buffer.from(JSON.stringify({ "https://api.openai.com/auth": { chatgpt_account_id: "acct" } })).toString("base64url");
	const asked: Headers[] = [];
	const server = Bun.serve({ port: 0, fetch(request) {
		asked.push(request.headers);
		return Response.json({
			rate_limit: {
				primary_window: { used_percent: 12, limit_window_seconds: 18000, reset_at: 1_800_000_000 },
				secondary_window: { used_percent: 40, limit_window_seconds: 604800, reset_at: 1_800_500_000 },
			},
			spend_control: { individual_limit: { unit: "usd", limit: "340.00", used: "85", used_percent: 25, reset_at: 1_801_000_000 } },
		});
	} });
	try {
		const seen = await reports({ "openai-codex": provider(server.url.href.replace(/\/$/, ""), `h.${claims}.s`, "gpt") }, ["openai-codex", "gpt"]);
		expect(seen.at(-1)?.windows).toEqual([
			{ label: "5h", used: 0.12, resetsAt: 1_800_000_000_000 },
			{ label: "Week", used: 0.4, resetsAt: 1_800_500_000_000 },
			{ label: "Budget", used: 0.25, resetsAt: 1_801_000_000_000, spent: 85, limit: 340 },
		]);
		expect(asked[0]?.get("chatgpt-account-id")).toBe("acct");
	} finally {
		server.stop(true);
	}
});

test("reports a Bifrost gateway's budgets by its host", async () => {
	const asked: { path: string; auth: string | null }[] = [];
	const server = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch(request) {
		asked.push({ path: new URL(request.url).pathname, auth: request.headers.get("authorization") });
		return Response.json({ budgets: [
			{ max_limit: 200, current_usage: 50, reset_duration: "1w", last_reset: "2026-11-23T00:00:00Z" },
			{ max_limit: 600, current_usage: 60, reset_duration: "1M", last_reset: "2026-11-01T00:00:00Z" },
		] });
	} });
	try {
		// The host is how a gateway under any provider id is found.
		const baseUrl = `http://bifrost.localhost:${server.port}/anthropic`;
		const seen = await reports({ work: provider(baseUrl, "sk-bf-key", "opus") }, ["work", "opus"]);
		expect(seen.at(-1)?.windows).toEqual([
			{ label: "Week", used: 0.25, resetsAt: Date.parse("2026-11-30T00:00:00Z"), spent: 50, limit: 200 },
			{ label: "Month", used: 0.1, resetsAt: Date.parse("2026-12-01T00:00:00Z"), spent: 60, limit: 600 },
		]);
		expect(asked[0]).toEqual({ path: "/api/governance/virtual-keys/quota", auth: "Bearer sk-bf-key" });
	} finally {
		server.stop(true);
	}
});

test("reports a LiteLLM user's monthly budget from the proxy's root", async () => {
	const asked: string[] = [];
	const server = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch(request) {
		const url = new URL(request.url);
		asked.push(url.pathname + url.search);
		if (request.headers.get("authorization") !== "Bearer sk-key") return new Response(null, { status: 401 });
		const none = { max_budget: null, budget_duration: null, budget_reset_at: null };
		return url.pathname === "/key/info"
			? Response.json({ info: { user_id: "me@example.com", team_id: null, spend: 0.09, ...none } })
			: Response.json({ user_info: { max_budget: 1500, spend: 375, budget_duration: "30d", budget_reset_at: "2026-12-01T00:00:00Z" } });
	} });
	try {
		const seen = await reports({ litellm: provider(`${server.url.href}v1`, "sk-key", "claude") }, ["litellm", "claude"]);
		expect(seen.at(-1)?.windows).toEqual([
			{ label: "Month", used: 0.25, resetsAt: Date.parse("2026-12-01T00:00:00Z"), spent: 375, limit: 1500 },
		]);
		expect(asked).toEqual(["/key/info", "/user/info?user_id=me%40example.com"]);
	} finally {
		server.stop(true);
	}
});

const bucket = (window: string, remainingFraction: number) => ({ window, remainingFraction, resetTime: "2026-11-30T09:08:00.000Z" });
const groups = [
	{ displayName: "Gemini Models", buckets: [bucket("weekly", 0.9), bucket("5h", 0.7)] },
	{ displayName: "Claude and GPT models", buckets: [bucket("weekly", 0.1), bucket("5h", 0.1)] },
	{ displayName: "Gemini 4 Argon", buckets: [bucket("weekly", 0.6)] },
];
const antigravity: Parameters<typeof withTestSession>[0][number] = pi => {
	pi.events.on("antigravity-acp:quota:request", request => (request as { reply: (r: unknown) => void }).reply({ ok: true, quota: { at: 0, groups } }));
};

test("a late quota reply cannot overwrite the selected model's limits", async () => {
	const pending: (() => void)[] = [];
	const delayed: Parameters<typeof withTestSession>[0][number] = pi => {
		pi.events.on("antigravity-acp:quota:request", request => {
			const { reply } = request as { reply: (r: unknown) => void };
			pending.push(() => reply({ ok: true, quota: { groups } }));
		});
	};
	const acp = provider("http://127.0.0.1:1", "x", "gemini", "gemini-4-argon");
	await withTestSession([quota, delayed], async session => {
		const seen: number[] = [];
		const setStatus = (key: string, text?: string) => {
			if (key === STATUS_KEY && text) seen.push(JSON.parse(text).windows[1].used);
		};
		await session.bindExtensions({ uiContext: { setStatus } as unknown as ExtensionUIContext });
		for (const id of ["gemini", "gemini-4-argon"]) {
			await session.setModel(session.modelRuntime.getModel("antigravity-acp", id)!);
		}
		for (const reply of pending.reverse()) reply();
		await Bun.sleep(0);
		expect(seen).toEqual([0.4]);
	}, { "antigravity-acp": acp });
});

test("reports Antigravity account groups and the tightest window for a model", async () => {
	const resetsAt = Date.parse("2026-11-30T09:08:00.000Z");
	const providers = { "antigravity-acp": provider("http://127.0.0.1:1", "x", "gemini-4-argon"), other: provider("http://127.0.0.1:1", "x", "m") };
	let read: Promise<unknown> | undefined;
	const setup: Parameters<typeof withTestSession>[0][number] = pi => {
		pi.on("session_start", (_event, ctx) => { read = accountQuota(pi, ctx.modelRegistry); });
	};
	await withTestSession([antigravity, setup], async session => {
		await session.bindExtensions({});
		expect(await read).toEqual({ "antigravity-acp": [
			{ label: "Gemini Models · 5h", used: 1 - 0.7, resetsAt },
			{ label: "Gemini Models · Week", used: 1 - 0.9, resetsAt },
			{ label: "Gemini 4 Argon · Week", used: 0.4, resetsAt },
		] });
	}, providers);
	const seen = await reports(providers, ["antigravity-acp", "gemini-4-argon"], [antigravity]);
	expect(seen.at(-1)?.windows).toEqual([{ label: "5h", used: 1 - 0.7, resetsAt }, { label: "Week", used: 0.4, resetsAt }]);
});
