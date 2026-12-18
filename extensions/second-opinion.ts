import { StringEnum } from "@earendil-works/pi-ai";
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";
import { Type } from "typebox";
import { resolveModel, runPi, THINKING_LEVELS, type Thinking } from "./lib/child-pi.ts";

// Without extensions the child pi has no second_opinion tool, so reviews can't recurse.

const TIMEOUT_MS = 20 * 60_000;
const DEFAULT_THINKING: Thinking = "high";
// Bounds the description for providers like OpenRouter that offer hundreds of models.
const MAX_LISTED = 40;

// Reviewers tend to rate every real edge case as must-fix, so severity is tied to how likely a
// finding is and what it breaks.
const REVIEW = `Review another agent's work for bugs, edge cases, performance, and design flaws. Read files in the working directory to check details, but don't change anything.

For each finding, give:
- Severity: must-fix, should-fix, or minor.
- Where: file:line, or the part of the plan.
- Evidence: what the code does, quoting the lines that matter.
- Trigger: the inputs or conditions that cause it, and how often they happen in real use.
- Fix: the smallest change that solves it.

Rate severity by likelihood and impact, not by the worst case:
- must-fix: breaks a common workflow, or can lose data, open a security hole, or crash.
- should-fix: real, but needs uncommon conditions or has limited impact.
- minor: rare edge cases, cosmetic issues, style, and design trade-offs.
A rare edge case isn't must-fix unless its impact is severe. If you can't tell how often a trigger happens, say so rather than guess. Check each finding in the code and mark any you couldn't confirm as unverified. List findings most severe first, and don't pad the list: if nothing important is wrong, say so.`;

const params = Type.Object({
	request: Type.String({
		description: "What's in scope and what to focus on, then the content: only the diff of the work in this conversation, or the plan or design.",
	}),
	model: Type.String({ description: "provider/model of the reviewer, from the list in this tool's description." }),
	thinking: Type.Optional(StringEnum(THINKING_LEVELS, { description: `Reasoning level. Default ${DEFAULT_THINKING}.` })),
});

/** Reviewers think through the work, so only reasoning models, limited to the chat picker's models when the user chose some. */
function reviewers(ctx: ExtensionContext): string[] {
	const picked = process.env.PIRON_CHAT_MODELS?.split(",").filter(Boolean) ?? [];
	return ctx.modelRegistry.getAvailable()
		.filter((model) => model.reasoning)
		.map((model) => `${model.provider}/${model.id}`)
		.filter((id) => !picked.length || picked.includes(id));
}

function listed(models: string[]): string {
	if (!models.length) return "none";
	const shown = models.slice(0, MAX_LISTED).join(", ");
	return models.length > MAX_LISTED ? `${shown}, and ${models.length - MAX_LISTED} more` : shown;
}

export default function (pi: ExtensionAPI) {
	// Registered once the session starts, since the description lists the models it can reach.
	pi.on("session_start", (_event, ctx) => {
		pi.registerTool({
			name: "second_opinion",
			label: "Second Opinion",
			exposure: "deferred",
			description: [
				"Get a read-only review of a diff, plan, or design from another model.",
				"Pass the model the user named, else the strongest one from a different family than yours, such as GPT for a Claude chat.",
				`Use ${DEFAULT_THINKING} thinking unless the user asks for another level.`,
				`Available models: ${listed(reviewers(ctx))}.`,
				"Returns the reviewer's findings with evidence and severity. Check each point against the code before acting on it.",
				"Reviewers often overrate rare edge cases, so judge each point's likelihood and impact yourself.",
				"Then report the main points, which ones you agree with and how severe they are, and what you recommend.",
			].join(" "),
			parameters: params,

			async execute(_toolCallId, { request, model: requested, thinking: requestedThinking }, signal, onUpdate, ctx) {
				const thinking = THINKING_LEVELS.find((level) => level === requestedThinking) ?? DEFAULT_THINKING;
				const model = resolveModel(ctx, requested)?.id;
				if (!model) throw new Error(`Model ${requested} is unavailable. Available models: ${listed(reviewers(ctx))}.`);
				onUpdate?.({ content: [{ type: "text", text: `asking ${model} (${thinking})…` }], details: undefined });
				const result = await runPi({
					name: "second_opinion",
					args: [
						"--model",
						model,
						"--thinking",
						thinking,
						"--no-session",
						"--no-extensions",
						"--no-skills",
						"--no-prompt-templates",
						"--exclude-tools",
						"edit,write",
						"--append-system-prompt",
						REVIEW,
					],
					input: request,
					cwd: ctx.cwd,
					signal,
					timeoutMs: TIMEOUT_MS,
				});
				return {
					content: [{ type: "text", text: `Reviewer: ${model} (${thinking})\n\n${result.text}` }],
					details: undefined,
					usage: result.usage,
					isError: result.failed,
				};
			},
		});
	});

	pi.on("before_agent_start", (event) => {
		if (!pi.getActiveTools().includes("codemode")) return;
		const line =
			"- Review (deferred, codemode): `tools.second_opinion` for a read-only cross-model review of a diff, plan, or design.";
		const existing = event.systemPromptOptions.sections.tool_guidance;
		event.systemPromptOptions.sections.tool_guidance = existing ? `${existing}\n${line}` : line;
	});
}
