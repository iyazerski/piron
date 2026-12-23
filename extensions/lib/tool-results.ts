import { hash } from "node:crypto";
import { readFile, stat } from "node:fs/promises";
import type { ExtensionAPI, ToolResultEvent } from "@earendil-works/pi-coding-agent";
import { toolPath } from "./tool-path.ts";

// Matches the most output pi gives scripts from bash.
const MAX_SCRIPT_READ = 1024 * 1024;
const MAX_LOST_RESULT = 2000;
const MAX_LOST_TOTAL = 10_000;

// Only collapse repeated redraws. Leave isolated carriage returns and CRLF intact.
export const PROGRESS_FRAMES = /(^|\n)(?:[^\r\n]*\r){2,}(?=[^\r\n])/g;

function contentText(content: ToolResultEvent["content"]): string {
	return content.map((part) => part.type === "text" ? part.text : "").join("\n").trim();
}

/** Scripts parse and write back what they read, so give them the whole file, not pi's 50KB preview. */
async function wholeFile(cwd: string, path: string): Promise<{ text: string } | { error: string }> {
	const file = toolPath(cwd, path);
	try {
		const { size } = await stat(file);
		if (size <= MAX_SCRIPT_READ) return { text: await readFile(file, "utf8") };
		return { error: `${path} is ${(size / MAX_SCRIPT_READ).toFixed(1)}MB, over the 1MB limit for a whole read. Pass offset and limit, or filter it with bash.` };
	} catch (error) {
		return { error: `Could not read all of ${path}: ${error instanceof Error ? error.message : error}. Pass offset and limit.` };
	}
}

function lostResults(results: { label: string; text: string }[], shown: string): string | undefined {
	const blocks: string[] = [];
	let size = 0;
	let omitted = 0;
	for (const { label, text } of results) {
		if (shown.includes(text)) continue;
		const half = MAX_LOST_RESULT / 2;
		const trimmed = text.length > MAX_LOST_RESULT
			? `${text.slice(0, half)}\n…${text.length - MAX_LOST_RESULT} characters omitted…\n${text.slice(-half)}`
			: text;
		if (size + trimmed.length > MAX_LOST_TOTAL) {
			omitted++;
			continue;
		}
		size += trimmed.length;
		blocks.push(`--- ${label}\n${trimmed}`);
	}
	if (!blocks.length) return;
	if (omitted) blocks.push(`(${omitted} more omitted)`);
	return `Results of successful calls before the failure:\n${blocks.join("\n")}`;
}

export default function toolResults(pi: ExtensionAPI) {
	// A failed script returns nothing, so keep what its calls found until the script ends.
	const completed = new Map<string, { label: string; text: string }[]>();
	pi.on("agent_start", () => completed.clear());
	pi.on("tool_result", async (event, ctx) => {
		const { parentToolCallId: parent, toolName, input, structuredContent } = event;
		if (!parent) {
			const results = completed.get(event.toolCallId);
			completed.delete(event.toolCallId);
			const lost = event.isError && results && lostResults(results, contentText(event.content));
			if (lost) return { content: [...event.content, { type: "text", text: lost }], structuredContent };
			return;
		}
		if (event.isError) return;

		// Edits and writes only confirm success, which pi already lists.
		const text = contentText(event.content).replace(PROGRESS_FRAMES, "$1");
		if (text && toolName !== "edit" && toolName !== "write") {
			const target = input.command ?? input.path;
			const label = typeof target === "string" ? `${toolName}: ${target.trim().replace(/\s+/g, " ").slice(0, 120)}` : toolName;
			const results = completed.get(parent) ?? [];
			results.push({ label, text });
			completed.set(parent, results);
		}

		const { truncation } = (event.details ?? {}) as { truncation?: { truncated: boolean } };
		if (toolName !== "read" || !truncation?.truncated || typeof input.path !== "string"
			|| input.offset !== undefined || input.limit !== undefined) return;
		const file = await wholeFile(ctx.cwd, input.path);
		if ("error" in file) return { content: [{ type: "text", text: file.error }], isError: true };
		return { content: event.content, structuredContent: file.text };
	});


	// Scripts can reorder or omit images. Match bytes, not read order, without retaining image data.
	const sources = new Map<string, Map<string, string | null>>();
	pi.on("agent_start", () => sources.clear());
	pi.on("tool_result", (event) => {
		const { parentToolCallId, toolCallId, toolName, structuredContent } = event;
		const path = toolName === "read" && typeof event.input.path === "string" ? event.input.path : undefined;
		if (parentToolCallId) {
			if (!path) return;
			for (const part of event.content) {
				if (part.type !== "image") continue;
				const paths = sources.get(parentToolCallId) ?? new Map<string, string | null>();
				const key = hash("sha256", part.data);
				// Identical files have no unambiguous source.
				paths.set(key, paths.has(key) && paths.get(key) !== path ? null : path);
				sources.set(parentToolCallId, paths);
			}
			return;
		}

		const paths = sources.get(toolCallId);
		sources.delete(toolCallId);
		if ((path || paths) && event.content.some((part) => part.type === "image")) {
			const content: ToolResultEvent["content"] = [];
			for (const part of event.content) {
				if (part.type === "image") {
					const source = path ?? paths?.get(hash("sha256", part.data));
					if (source) content.push({ type: "text", text: `Source: ${JSON.stringify(source)}` });
				}
				content.push(part);
			}
			if (content.length !== event.content.length) return { content, structuredContent };
		}

		if (toolName === "bash" && event.content.some((part) => part.type === "text" && part.text.includes("\r"))) {
			const content = event.content.map((part) => part.type === "text"
				? { ...part, text: part.text.replace(PROGRESS_FRAMES, "$1") }
				: part);
			return { content, structuredContent };
		}
	});
}
