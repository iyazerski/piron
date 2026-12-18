import { expect, test } from "bun:test";
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { Type } from "typebox";
import secondOpinion from "../second-opinion.ts";
import { withTestSession, type ProviderInput } from "./helpers.ts";

const model = (id: string, reasoning = true) => ({ id, name: id, input: ["text" as const], reasoning,
	cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 }, contextWindow: 10000, maxTokens: 1000 });

const provider: ProviderInput = { api: "openai-completions", baseUrl: "http://127.0.0.1:1", apiKey: "test",
	models: [model("gui"), model("claude-review"), model("gpt-review"), model("fast", false)] };

const stubCodemode = (pi: ExtensionAPI) => {
	pi.registerTool({
		name: "codemode", label: "codemode", description: "",
		parameters: Type.Object({}), execute: async () => ({ content: [], details: undefined }),
	});
};

async function withReview(chatModels: string | undefined, run: Parameters<typeof withTestSession>[1]): Promise<void> {
	const previous = process.env.PIRON_CHAT_MODELS;
	if (chatModels === undefined) delete process.env.PIRON_CHAT_MODELS;
	else process.env.PIRON_CHAT_MODELS = chatModels;
	try {
		await withTestSession([stubCodemode, secondOpinion], async (session, root) => {
			await session.bindExtensions({});
			await run(session, root);
		}, { test: provider });
	} finally {
		if (previous === undefined) delete process.env.PIRON_CHAT_MODELS;
		else process.env.PIRON_CHAT_MODELS = previous;
	}
}

test("lists reasoning models, advertises in tool_guidance, and asks the model the agent picks", async () => {
	await withReview(undefined, async (session) => {
		const runner = session.extensionRunner;
		const review = runner.getToolDefinition("second_opinion");
		if (!review) throw new Error("Second opinion not registered");
		expect(review.exposure).toBe("deferred");
		expect(session.getActiveToolNames()).not.toContain("second_opinion");
		expect(review.description).toContain("Available models: test/gui, test/claude-review, test/gpt-review.");
		const prompt = await runner.emitBeforeAgentStart(
			{ messageType: "user", prompt: "hi" },
			{ cwd: process.cwd(), selectedTools: session.getActiveToolNames() },
		);
		expect(prompt.systemPromptOptions.sections.tool_guidance).toContain("tools.second_opinion");

		const ctx = runner.createToolContext("call", undefined);
		// Stopped before it starts: the reviewer it names is the choice under test.
		const asked = async (model: string, thinking?: "low"): Promise<string> => {
			let update = "";
			const run = review.execute("call", { request: "Review the plan", model, thinking }, AbortSignal.abort(), (u) => {
				update = u.content.map((part) => part.type === "text" ? part.text : "").join("");
			}, ctx);
			await expect(run).rejects.toThrow("second_opinion was aborted");
			return update;
		};
		expect(await asked("gpt-review")).toBe("asking test/gpt-review (high)…");
		expect(await asked("test/claude-review", "low")).toBe("asking test/claude-review (low)…");
		// A model the user names needn't be in the list.
		expect(await asked("fast")).toBe("asking test/fast (high)…");
		await expect(review.execute("call", { request: "Review the plan", model: "missing/model" }, undefined, undefined, ctx))
			.rejects.toThrow("Model missing/model is unavailable. Available models: test/gui, test/claude-review, test/gpt-review.");
	});
});

test("lists only the chat picker's models when the user chose some", async () => {
	await withReview("test/gpt-review,other/model", async (session) => {
		const review = session.extensionRunner.getToolDefinition("second_opinion");
		expect(review?.description).toContain("Available models: test/gpt-review.");
	});
});
