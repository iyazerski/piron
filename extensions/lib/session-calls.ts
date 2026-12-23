import { createReadStream, existsSync } from "node:fs";
import { stat } from "node:fs/promises";
import { basename, join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { Glob } from "bun";
import type { SessionEntry, SessionHeader, ToolResultEvent } from "@earendil-works/pi-coding-agent";

export interface RecordedCall {
	cwd: string;
	name: string;
	arguments: Record<string, unknown>;
	model: string;
	context: number;
	message: number;
	afterCompaction: boolean;
	source: "direct" | "nested";
	failed?: boolean;
	durationMs?: number;
	output?: string;
	truncated?: boolean;
	incompleteNested?: boolean;
	argumentsMissing?: boolean;
}

function outputTruncated(result: Pick<ToolResultEvent, "toolName" | "content"> & { details?: unknown }): boolean {
	const details = result.details as { fullOutputPath?: string; truncation?: { truncated: boolean } } | undefined;
	if (result.toolName === "bash") return Boolean(details?.truncation?.truncated);
	return result.toolName === "codemode" && (Boolean(details?.fullOutputPath)
		|| result.content.some((part) => part.type === "text" && /^Warning: truncated output \(original token count:/m.test(part.text)));
}

export async function sessionFiles(selector: string, sessionsDir = `${process.env.PI_CODING_AGENT_DIR ?? `${process.env.HOME}/.pi/agent`}/sessions`): Promise<string[]> {
	if (existsSync(selector) && (await stat(selector)).isFile()) return [resolve(selector)];
	const days = Number(selector);
	const byAge = !Number.isNaN(days);
	if (byAge && days <= 0) throw new Error("Days must be greater than zero");
	if (!byAge && !/^[\w.-]+$/.test(selector)) throw new Error(`Session file does not exist: ${selector}`);
	const files: string[] = [];
	for await (const file of new Glob("**/*.jsonl").scan(sessionsDir)) {
		if (!byAge && !basename(file).includes(selector)) continue;
		const path = join(sessionsDir, file);
		if (byAge && (await stat(path)).mtimeMs < Date.now() - days * 86_400_000) continue;
		files.push(path);
	}
	if (!files.length && !byAge) throw new Error(`No session matches ${selector}`);
	return files.sort();
}

export async function* recordedCalls(path: string): AsyncGenerator<RecordedCall> {
	const pending = new Map<string, RecordedCall>();
	let cwd = "";
	let afterCompaction = false;
	let message = 0;
	let line = 0;
	const reader = createInterface({ input: createReadStream(path), crlfDelay: Infinity });
	for await (const raw of reader) {
		line++;
		if (!raw.trim()) continue;
		let entry: SessionEntry | SessionHeader;
		try {
			entry = JSON.parse(raw);
		} catch {
			throw new Error(`Invalid session JSON at ${path}:${line}`);
		}
		if (entry.type === "session") cwd = entry.cwd;
		if (entry.type === "compaction") afterCompaction = true;
		if (entry.type !== "message") continue;
		const value = entry.message;
		if (value.role === "assistant") {
			message++;
			for (const part of value.content) {
				if (part.type !== "toolCall") continue;
				pending.set(part.id, {
					cwd, name: part.name, arguments: part.arguments,
					model: value.model, context: value.usage.input + value.usage.cacheRead + value.usage.cacheWrite,
					message, afterCompaction, source: "direct",
				});
			}
		} else if (value.role === "toolResult") {
			const call = pending.get(value.toolCallId);
			if (!call) continue;
			pending.delete(value.toolCallId);
			yield {
				...call, failed: value.isError, durationMs: value.durationMs,
				output: value.content.map((part) => part.type === "text" ? part.text : "").join("\n"),
				truncated: outputTruncated(value),
				incompleteNested: value.nestedCalls?.complete === false,
			};
			for (const nested of value.nestedCalls?.calls ?? []) {
				yield {
					...call, name: nested.name, arguments: nested.arguments ?? {},
					source: "nested", failed: nested.status === "unfinished" ? undefined : nested.status === "error",
					durationMs: nested.durationMs,
					output: nested.error, argumentsMissing: nested.arguments === undefined,
				};
			}
		}
	}
	for (const call of pending.values()) yield call;
}
