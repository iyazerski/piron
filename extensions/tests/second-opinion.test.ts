import { expect, test } from "bun:test";
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { Type } from "typebox";
import secondOpinion from "../second-opinion.ts";
import { withTestSession, type ProviderInput } from "./helpers.ts";

const model = (id: string) => ({ id, name: id, input: ["text" as const], reasoning: true,
	cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 }, contextWindow: 10000, maxTokens: 1000 });

const provider: ProviderInput = { api: "openai-completions", baseUrl: "http://127.0.0.1:1", apiKey: "test",
	models: ["gui", "claude-review", "claude-other", "gpt-review", "us.anthropic.claude-review"].map(model) };

test("registers as deferred, advertises in tool_routing when codemode is active, and picks reviewers", async () => {
	const stubCodemode = (pi: ExtensionAPI) => {
		pi.registerTool({
			name: "codemode", label: "codemode", description: "",
			parameters: Type.Object({}), execute: async () => ({ content: [], details: undefined }),
		});
	};
	const previous = process.env.PIRON_REVIEWERS;
	try {
		await withTestSession([stubCodemode, secondOpinion], async (session) => {
			const runner = session.extensionRunner;
			const review = runner.getToolDefinition("second_opinion");
			const ctx = runner.createToolContext("call", undefined);
			if (!review || !ctx.model) throw new Error("Second opinion or chat model not available");
			expect(review.exposure).toBe("deferred");
			expect(session.getActiveToolNames()).not.toContain("second_opinion");
			const prompt = await runner.emitBeforeAgentStart(
				{ messageType: "user", prompt: "hi" },
				{ cwd: process.cwd(), selectedTools: session.getActiveToolNames() },
			);
			expect(prompt.systemPromptOptions.sections.tool_routing).toContain("tools.second_opinion");

			const claude = { ...ctx, model: { ...ctx.model, id: "claude-review" } };
			// Stopped before it starts: the reviewer it names is the choice under test.
			const stopped = AbortSignal.abort();
			const asked = async (
				reviewers: string[] | undefined,
				{ chat = ctx, model: overrideModel, thinking }: { chat?: typeof ctx; model?: string; thinking?: "low" | "medium" | "high" } = {},
			): Promise<string> => {
				if (reviewers === undefined) delete process.env.PIRON_REVIEWERS;
				else process.env.PIRON_REVIEWERS = JSON.stringify(reviewers.map((model) => ({ model, thinking: "high" })));
				let update = "";
				const run = review.execute("call", { request: "Review the plan", model: overrideModel, thinking }, stopped, (u) => {
					update = u.content.map((part) => part.type === "text" ? part.text : "").join("");
				}, chat);
				await expect(run).rejects.toThrow();
				return update;
			};

			const all = ["missing/gemini-review", "test/claude-review", "test/claude-other", "test/gpt-review"];
			expect(await asked(all)).toBe("asking test/claude-review (high)…");
			expect(await asked(all, { chat: claude })).toBe("asking test/gpt-review (high)…");
			expect(await asked(all, { chat: claude, thinking: "low" })).toBe("asking test/gpt-review (low)…");
			expect(await asked(["test/claude-review", "test/claude-other"], { chat: claude })).toBe("asking test/claude-other (high)…");
			expect(await asked(["test/us.anthropic.claude-review", "test/gpt-review"], { chat: claude })).toBe("asking test/gpt-review (high)…");

			expect(await asked(all, { model: "test/gpt-review" })).toBe("asking test/gpt-review (high)…");
			expect(await asked(all, { model: "test/gpt-review", thinking: "low" })).toBe("asking test/gpt-review (low)…");
			expect(await asked(undefined, { model: "gpt-review" })).toBe("asking test/gpt-review (medium)…");

			await expect(review.execute("call", { request: "Review the plan", model: "missing/model" }, undefined, undefined, claude))
				.rejects.toThrow("Reviewer model missing/model is unavailable");
			process.env.PIRON_REVIEWERS = JSON.stringify([{ model: "test/claude-review", thinking: "high" }]);
			await expect(review.execute("call", { request: "Review the plan" }, undefined, undefined, claude))
				.rejects.toThrow("None of the reviewers (test/claude-review) is available and different from claude-review");
			delete process.env.PIRON_REVIEWERS;
			await expect(review.execute("call", { request: "Review the plan" }, undefined, undefined, ctx))
				.rejects.toThrow("Choose a reviewer in Piron Settings");
		}, { test: provider });
	} finally {
		if (previous === undefined) delete process.env.PIRON_REVIEWERS;
		else process.env.PIRON_REVIEWERS = previous;
	}
});
