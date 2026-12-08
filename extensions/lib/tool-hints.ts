import { type ExtensionAPI, isBashToolResult } from "@earendil-works/pi-coding-agent";
import { homedir } from "node:os";
import { resolve } from "node:path";
import { hasCommand } from "./tool-routing.ts";

/**
 * Runtime hints on tool results. Hints for nested codemode calls attach to the script's result,
 * since the script, not the model, receives the nested result.
 */

export type HintKind = "parallel" | "recovery" | "output" | "truncated";

const HINTS: Record<HintKind, string> = {
	parallel: "Calls in one message run in parallel. Chain dependent steps in one codemode script.",
	recovery: "Reread the failed region. Retry `edit` with exact, unique, non-overlapping `oldText`; don't rewrite the whole file.",
	output: "Bound output in the command or script (filters, `head`, `rg -m`, or `read` `offset`/`limit`) before returning it.",
	truncated: "The middle of this output was cut. Read what you need from the full output file, not by rerunning. Project or filter fields in JS and return fewer whole files or raw payloads per script.",
};
const PARALLEL_WITHOUT_CODEMODE = "Calls in one message run in parallel. Run dependent steps in separate turns.";
const OUTPUT_WITHOUT_RG = "Bound output in the command or script (filters, `head`, or `read` `offset`/`limit`) before returning it.";
const CI_WATCH_IN_BACKGROUND = "Watch CI or workflow runs with `background_job` (using `on_success`/`on_failure` hooks or `resume_chat`) instead of blocking in Bash.";

const HEREDOC = /(<<-?\s*(['"]?)(\w+)\2[^\n]*)\n[\s\S]*?\n[\t ]*\3[\t ]*(?=\n|$)/g;
const REMOTE = /\b(ssh|docker\s+(exec|run)|kubectl\s+exec|adb\s+shell)\b/;
const CI_WATCH = /(?:^|[;&|\n(])\s*(?:(?:\w+=\S*\s+)*)(?:timeout\s+(?:-[a-zA-Z]\s+\S+\s+|-\S+\s+)*\S+\s+)?gh\s+(?:run\s+watch|pr\s+checks\b[^;&|\n]*--watch)\b(?![^;&|\n]*(?:\s-h\b|--help\b))/;
const HINT_COOLDOWN = 10;

function localPart(command: string): string {
	const stripped = command.replace(HEREDOC, "$1");
	const remote = stripped.search(REMOTE);
	return remote < 0 ? stripped : stripped.slice(0, remote);
}

function resolvePath(base: string, path: string): string {
	return resolve(base, path.replace(/^~(?=\/|$)/, homedir()));
}

export function watchesCi(command: string): boolean {
	return CI_WATCH.test(localPart(command));
}

function renderHint(kind: HintKind, hasCodemode: boolean, hasRg: boolean): string {
	if (kind === "parallel" && !hasCodemode) return PARALLEL_WITHOUT_CODEMODE;
	if (kind === "output" && !hasRg) return OUTPUT_WITHOUT_RG;
	return HINTS[kind];
}

function hintText(hints: Iterable<HintKind>, hasCodemode: boolean, hasRg: boolean): string {
	return [...hints].map((kind) => `Hint [${kind}]: ${renderHint(kind, hasCodemode, hasRg)}`).join("\n");
}

export default function (pi: ExtensionAPI) {
	const nested = new Map<string, Set<HintKind>>();
	const turnCalls = new Map<string, string>();
	let results = 0;
	const shown = new Map<HintKind, { result: number; count: number }>();
	let hasRg: boolean | undefined;

	pi.on("agent_start", () => {
		nested.clear();
	});
	pi.on("turn_start", () => {
		turnCalls.clear();
	});
	pi.on("tool_call", (event, ctx) => {
		if (!event.parentToolCallId) turnCalls.set(event.toolCallId, event.toolName);
		if (event.toolName === "bash" && typeof event.input.command === "string"
			&& pi.getActiveTools().includes("background_job") && watchesCi(event.input.command)) {
			return { block: true, reason: CI_WATCH_IN_BACKGROUND };
		}
		if (event.toolName !== "read" || typeof event.input.path !== "string") return;
		const topCallId = event.parentToolCallId ?? event.toolCallId;
		const file = resolvePath(ctx.cwd, event.input.path.replace(/^@/, ""));
		const leaf = ctx.sessionManager.getLeafEntry();
		if (leaf?.type !== "message" || leaf.message.role !== "assistant") return;
		const producer = leaf.message.content.some((part) =>
			part.type === "toolCall" && part.id !== topCallId
			&& ["edit", "write"].includes(part.name) && typeof part.arguments.path === "string"
			&& resolvePath(ctx.cwd, part.arguments.path.replace(/^@/, "")) === file,
		);
		if (producer) return { block: true, reason: renderHint("parallel", pi.getActiveTools().includes("codemode"), true) };
	});
	pi.on("tool_result", (event) => {
		const hints = new Set<HintKind>();
		if (event.toolName === "edit" && event.isError) hints.add("recovery");
		const output = event.content.map((part) => part.type === "text" ? part.text : "").join("\n");
		if (isBashToolResult(event) && event.details?.truncation) hints.add("output");
		if (event.toolName === "codemode" && (Boolean((event.details as { fullOutputPath?: string } | undefined)?.fullOutputPath)
			|| event.content.some((part) => part.type === "text" && /^Warning: truncated output \(original token count:/m.test(part.text)))) {
			hints.add("truncated");
		}
		const hasSiblingNonRead = [...turnCalls].some(([id, name]) => id !== event.toolCallId && name !== "read");
		if (event.toolName === "read" && !event.parentToolCallId && event.isError && hasSiblingNonRead && output.includes("ENOENT")) {
			hints.add("parallel");
		}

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
		results++;

		for (const kind of hints) {
			const last = shown.get(kind);
			const cooldown = HINT_COOLDOWN * 2 ** Math.min((last?.count ?? 1) - 1, 3);
			if (last && results - last.result < cooldown && kind !== "recovery" && kind !== "truncated") hints.delete(kind);
			else shown.set(kind, { result: results, count: (last?.count ?? 0) + 1 });
		}
		if (hints.size === 0) return;
		const hasCodemode = pi.getActiveTools().includes("codemode");
		if (hints.has("output")) hasRg ??= hasCommand("rg");
		return {
			content: [...event.content, { type: "text", text: hintText(hints, hasCodemode, hasRg ?? true) }],
			// Keep the machine-readable result, which replacing `content` alone would drop.
			structuredContent: event.structuredContent,
		};
	});
}
