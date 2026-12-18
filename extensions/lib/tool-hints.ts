import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { toolPath } from "./tool-path.ts";
import { outputTruncated } from "./tool-results.ts";

export type HintKind = keyof typeof HINTS;

const HINTS = {
	missing: "Reread just the failed region and copy `oldText` from the current file, not from an earlier edit.",
	ambiguous: "Include a nearby unique line in both `oldText` and `newText` to select the intended occurrence.",
	overlap: "Combine the overlapping replacements into one edit against the original block. All edits match the same file version.",
	output: "Limit the command’s output at the source. If a full output path is available, read just the relevant lines instead of rerunning.",
	truncated: "Filter results before returning them. If a full output path is available, use `tools.read({path, offset, limit})` to inspect the missing lines.",
};

const HEREDOC = /(<<-?\s*(['"]?)(\w+)\2[^\n]*)\n[\s\S]*?\n[\t ]*\3[\t ]*(?=\n|$)/g;
const REMOTE = /\b(ssh|docker\s+(exec|run)|kubectl\s+exec|adb\s+shell)\b/;
const CI_WATCH = /(?:^|[;&|\n(])\s*(?:(?:\w+=\S*\s+)*)(?:timeout\s+(?:-[a-zA-Z]\s+\S+\s+|-\S+\s+)*\S+\s+)?gh\s+(?:run\s+watch|pr\s+checks\b[^;&|\n]*--watch)\b(?![^;&|\n]*(?:\s-h\b|--help\b))/;
const HINT_COOLDOWN = 10;

function watchesCi(command: string): boolean {
	const stripped = command.replace(HEREDOC, "$1");
	const remote = stripped.search(REMOTE);
	return CI_WATCH.test(remote < 0 ? stripped : stripped.slice(0, remote));
}

function editRecovery(message: string): HintKind | undefined {
	if (/^Could not find (?:the exact text|edits\[\d+\]) in /.test(message)) return "missing";
	if (/^Found \d+ occurrences of /.test(message)) return "ambiguous";
	if (/^edits\[\d+\] and edits\[\d+\] overlap in /.test(message)) return "overlap";
}

function hintText(hints: Iterable<HintKind>): string {
	return [...hints].map((kind) => {
		const label = kind === "missing" || kind === "ambiguous" || kind === "overlap" ? "recovery" : kind;
		return `Hint [${label}]: ${HINTS[kind]}`;
	}).join("\n");
}

export default function (pi: ExtensionAPI) {
	// Only the script sees nested results, so attach their hints to the script's result.
	const nested = new Map<string, Set<HintKind>>();
	let outputCooldown = HINT_COOLDOWN;
	let remaining = 0;

	pi.on("agent_start", () => nested.clear());
	pi.on("tool_call", (event, ctx) => {
		if (event.toolName === "bash" && typeof event.input.command === "string"
			&& pi.getActiveTools().includes("background_job") && watchesCi(event.input.command)) {
			const job = event.parentToolCallId ? "tools.background_job" : "background_job";
			return { block: true, reason: `Watch CI with \`${job}\` instead of blocking this turn. Set \`resume_chat\` or \`notify_user\` inside \`on_success\` or \`on_failure\`.` };
		}

		// Only block proven conflicts with a direct edit or write, never infer a race from ENOENT.
		if (event.toolName !== "read" || typeof event.input.path !== "string") return;
		const path = event.input.path;
		const leaf = ctx.sessionManager.getLeafEntry();
		if (leaf?.type !== "message" || leaf.message.role !== "assistant") return;
		const producer = leaf.message.content.some((part) =>
			part.type === "toolCall" && (part.name === "edit" || part.name === "write")
			&& typeof part.arguments.path === "string" && toolPath(ctx.cwd, part.arguments.path) === toolPath(ctx.cwd, path),
		);
		if (producer) return { block: true, reason: "This file is being changed in the same reply. Read it on the next turn." };
	});
	pi.on("tool_result", (event) => {
		const hints = new Set<HintKind>();
		if (event.toolName === "edit" && event.isError) {
			const recovery = editRecovery(event.content.find((part) => part.type === "text")?.text ?? "");
			if (recovery) hints.add(recovery);
		}
		if (outputTruncated(event)) hints.add(event.toolName === "bash" ? "output" : "truncated");

		if (event.parentToolCallId) {
			if (hints.size === 0) return;
			const pending = nested.get(event.parentToolCallId) ?? new Set<HintKind>();
			for (const kind of hints) pending.add(kind);
			nested.set(event.parentToolCallId, pending);
			return;
		}

		for (const kind of nested.get(event.toolCallId) ?? []) hints.add(kind);
		nested.delete(event.toolCallId);
		if (hints.has("truncated")) hints.delete("output");
		if (remaining > 0) {
			remaining--;
			hints.delete("output");
		} else if (hints.has("output")) {
			remaining = outputCooldown - 1;
			outputCooldown = Math.min(outputCooldown * 2, 8 * HINT_COOLDOWN);
		}
		if (hints.size === 0) return;
		return {
			content: [...event.content, { type: "text", text: hintText(hints) }],
			// Keep the machine-readable result, which replacing `content` alone would drop.
			structuredContent: event.structuredContent,
		};
	});
}
