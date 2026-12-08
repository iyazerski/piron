#!/usr/bin/env bun
import { recordedCalls, sessionFiles } from "../lib/session-calls.ts";

export async function toolStats(files: string[]) {
	const tools: Record<string, number> = {};
	const hints: Record<string, number> = {};
	let direct = 0, nested = 0, failures = 0, failedEdits = 0, recoveredEdits = 0, recoveryTurns = 0;
	let incompleteNested = 0, missingArguments = 0, truncations = 0, longBash = 0;
	for (const file of files) {
		const failedPaths = new Map<string, number>();
		for await (const call of recordedCalls(file)) {
			tools[call.name] = (tools[call.name] ?? 0) + 1;
			if (call.source === "direct") direct++; else nested++;
			if (call.failed) failures++;
			if (call.incompleteNested) incompleteNested++;
			if (call.argumentsMissing) missingArguments++;
			if (/^Warning: truncated output \(original token count:|\[Showing (?:lines|last) [^\]]*Full output: [^\]]+\]$/m.test(call.output ?? "")) truncations++;
			if (call.name === "bash" && (call.durationMs ?? 0) > 60_000) longBash++;
			if (call.name === "edit") {
				const path = call.arguments.path;
				if (call.failed) {
					failedEdits++;
					if (typeof path === "string" && !failedPaths.has(path)) failedPaths.set(path, call.message);
				} else if (call.failed === false && typeof path === "string") {
					const failedAt = failedPaths.get(path);
					if (failedAt !== undefined) {
						recoveredEdits++;
						recoveryTurns += call.message - failedAt;
						failedPaths.delete(path);
					}
				}
			}
			for (const hint of (call.output ?? "").matchAll(/^Hint(?: \[([\w]+)\])?: (.+)$/gm)) {
				const key = hint[1] ?? hint[2];
				hints[key] = (hints[key] ?? 0) + 1;
			}
		}
	}
	return {
		sessions: files.length, direct, nested, tools, hints,
		failures, failed_edits: failedEdits, recovered_edits: recoveredEdits, recovery_turns: recoveryTurns,
		truncations, foreground_bash_over_minute: longBash,
		incomplete_nested_records: incompleteNested, nested_arguments_missing: missingArguments,
	};
}

if (import.meta.main) {
	try {
		console.log(JSON.stringify(await toolStats(await sessionFiles(process.argv[2] ?? "7")), null, 2));
	} catch (error) {
		console.error(String(error));
		process.exitCode = 1;
	}
}
