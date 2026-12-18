import { hash } from "node:crypto";
import type { ExtensionAPI, ToolResultEvent } from "@earendil-works/pi-coding-agent";

// Only collapse repeated redraws. Leave isolated carriage returns and CRLF intact.
export const PROGRESS_FRAMES = /(^|\n)(?:[^\r\n]*\r){2,}(?=[^\r\n])/g;

export function outputTruncated(result: Pick<ToolResultEvent, "toolName" | "content" | "parentToolCallId" | "structuredContent"> & { details?: unknown }): boolean {
	const details = result.details as { fullOutputPath?: string; truncation?: { truncated: boolean } } | undefined;
	if (result.toolName === "bash") {
		// pi cuts the display preview well before it cuts the structured output seen by bash().
		if (result.parentToolCallId) return (result.structuredContent as { truncated?: boolean } | undefined)?.truncated === true;
		return Boolean(details?.truncation?.truncated);
	}
	return result.toolName === "codemode" && (Boolean(details?.fullOutputPath)
		|| result.content.some((part) => part.type === "text" && /^Warning: truncated output \(original token count:/m.test(part.text)));
}

export default function toolResults(pi: ExtensionAPI) {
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
