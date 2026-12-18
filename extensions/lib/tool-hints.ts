import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { hasCommand } from "./codemode.ts";
import { toolPath } from "./tool-path.ts";
import { outputTruncated } from "./tool-results.ts";

export type HintKind = keyof typeof HINTS;

const HINTS = {
	parallel: "Calls in one message run in parallel. Chain dependent steps in one codemode script.",
	missing: "Reread just the failed region and copy `oldText` from the current file, not from an earlier edit.",
	ambiguous: "Include a nearby unique line in both `oldText` and `newText` to select the intended occurrence.",
	overlap: "Combine the overlapping replacements into one edit against the original block. All edits match the same file version.",
	output: "Bound output in the command or script (filters, `head`, `rg -m`, or `read` `offset`/`limit`) before returning it.",
	truncated: "The middle of this output was cut. Read what you need from the full output file, not by rerunning. Project or filter fields in JS and return fewer whole files or raw payloads per script.",
};
const PARALLEL_WITHOUT_CODEMODE = "Calls in one message run in parallel. Run dependent steps in separate turns.";
const OUTPUT_WITHOUT_RG = "Bound output in the command or script (filters, `head`, or `read` `offset`/`limit`) before returning it.";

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

function renderHint(kind: HintKind, hasCodemode: boolean, hasRg: boolean): string {
	if (kind === "parallel" && !hasCodemode) return PARALLEL_WITHOUT_CODEMODE;
	if (kind === "output" && !hasRg) return OUTPUT_WITHOUT_RG;
	return HINTS[kind];
}

function hintText(hints: Iterable<HintKind>, hasCodemode: boolean, hasRg: boolean): string {
	return [...hints].map((kind) => {
		const label = kind === "missing" || kind === "ambiguous" || kind === "overlap" ? "recovery" : kind;
		return `Hint [${label}]: ${renderHint(kind, hasCodemode, hasRg)}`;
	}).join("\n");
}

export default function (pi: ExtensionAPI) {
	// Only the script sees nested results, so attach their hints to the script's result.
	const nested = new Map<string, Set<HintKind>>();
	let turnHasNonRead = false;
	let results = 0;
	const shown = new Map<HintKind, { result: number; count: number }>();
	let hasRg: boolean | undefined;

	pi.on("agent_start", () => {
		nested.clear();
	});
	pi.on("turn_start", () => {
		turnHasNonRead = false;
	});
	pi.on("tool_call", (event, ctx) => {
		if (!event.parentToolCallId && event.toolName !== "read") turnHasNonRead = true;
		if (event.toolName === "bash" && typeof event.input.command === "string"
			&& pi.getActiveTools().includes("background_job") && watchesCi(event.input.command)) {
			const job = event.parentToolCallId ? "tools.background_job" : "background_job";
			return { block: true, reason: `Use \`${job}\` with \`on_success\`/\`on_failure\` hooks or \`resume_chat\` to watch CI instead of blocking in Bash.` };
		}
		if (event.toolName !== "read" || typeof event.input.path !== "string") return;
		const topCallId = event.parentToolCallId ?? event.toolCallId;
		const file = toolPath(ctx.cwd, event.input.path);
		const leaf = ctx.sessionManager.getLeafEntry();
		if (leaf?.type !== "message" || leaf.message.role !== "assistant") return;
		const producer = leaf.message.content.some((part) =>
			part.type === "toolCall" && part.id !== topCallId
			&& ["edit", "write"].includes(part.name) && typeof part.arguments.path === "string"
			&& toolPath(ctx.cwd, part.arguments.path) === file,
		);
		if (producer) return { block: true, reason: renderHint("parallel", pi.getActiveTools().includes("codemode"), true) };
	});
	pi.on("tool_result", (event) => {
		const hints = new Set<HintKind>();
		if (event.toolName === "edit" && event.isError) {
			const recovery = editRecovery(event.content.find((part) => part.type === "text")?.text ?? "");
			if (recovery) hints.add(recovery);
		}
		if (outputTruncated(event)) hints.add(event.toolName === "bash" ? "output" : "truncated");
		if (event.toolName === "read" && !event.parentToolCallId && event.isError && turnHasNonRead
			&& event.content.some((part) => part.type === "text" && part.text.includes("ENOENT"))) {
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
			if (kind !== "parallel" && kind !== "output") continue;
			const last = shown.get(kind);
			const cooldown = HINT_COOLDOWN * 2 ** Math.min((last?.count ?? 1) - 1, 3);
			if (last && results - last.result < cooldown) hints.delete(kind);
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
