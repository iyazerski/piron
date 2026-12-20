import { expect, test } from "bun:test";
import { fetchProviderModels } from "../lib/providers.ts";

test("fetchProviderModels handles OpenAI, Anthropic, and Google endpoints", async () => {
	const seen: { url: string; headers: Record<string, string> }[] = [];
	const fake = (async (url: string | URL | Request, init?: RequestInit) => {
		seen.push({ url: String(url), headers: init?.headers as Record<string, string> });
		const target = String(url);
		if (target.includes("/v1beta/models")) {
			return Response.json({
				models: [{ name: "models/gemini-2.5-pro", displayName: "Gemini 2.5 Pro" }],
			});
		}
		if (target.includes("/anthropic/v1/models")) {
			return Response.json({
				data: [{ id: "claude-sonnet-4", display_name: "Claude Sonnet 4" }],
			});
		}
		return Response.json({
			data: [
				{ id: "gpt-b", name: "GPT B" },
				{ id: "gpt-a", name: "gpt-a" },
				{ id: "gpt-a" },
			],
		});
	}) as typeof fetch;

	const openai = await fetchProviderModels(
		undefined,
		{ api: "openai-completions", baseUrl: "https://llm.example.com/v1/", apiKey: "sk-test" },
		fake,
	);
	expect(openai).toEqual([{ id: "gpt-a" }, { id: "gpt-b", name: "GPT B" }]);
	expect(seen[0]).toEqual({
		url: "https://llm.example.com/v1/models",
		headers: { Authorization: "Bearer sk-test" },
	});

	const anthropic = await fetchProviderModels(
		undefined,
		{ api: "anthropic-messages", baseUrl: "https://gw.example.com/anthropic", apiKey: "vk-1", authHeader: true },
		fake,
	);
	expect(anthropic).toEqual([{ id: "claude-sonnet-4", name: "Claude Sonnet 4" }]);
	expect(seen[1]).toEqual({
		url: "https://gw.example.com/anthropic/v1/models",
		headers: { "anthropic-version": "2023-06-01", Authorization: "Bearer vk-1" },
	});

	const google = await fetchProviderModels(
		undefined,
		{ api: "google-generative-ai", baseUrl: "https://ai.example.com", apiKey: "gk-1" },
		fake,
	);
	expect(google).toEqual([{ id: "gemini-2.5-pro", name: "Gemini 2.5 Pro" }]);
	expect(seen[2]).toEqual({
		url: "https://ai.example.com/v1beta/models",
		headers: { "x-goog-api-key": "gk-1" },
	});
});
