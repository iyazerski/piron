#!/usr/bin/env bun
import { recordedCalls, sessionFiles } from "../lib/session-calls.ts";
import { toolPath } from "../lib/tool-path.ts";

function modelStats() {
	return {
		direct: 0, nested: 0, output_text_bytes: 0,
		truncations: 0, truncated_turns: 0, consecutive_truncated_turns: 0,
		edited_files: 0, next_turn_rereads: 0,
		failed_edit_sequences: 0, recovered_edits: 0, recovery_turns: 0,
	};
}

type ModelStats = ReturnType<typeof modelStats>;

export async function toolStats(files: string[]) {
	const tools: Record<string, number> = {};
	const hints: Record<string, number> = {};
	const models = new Map<string, ModelStats>();
	let failures = 0, failedEdits = 0, incompleteNested = 0, missingArguments = 0, longBash = 0;
	for (const file of files) {
		const failedPaths = new Map<string, { message: number; stats: ModelStats }>();
		let previousEdits = new Map<string, ModelStats>();
		let edits = new Map<string, ModelStats>();
		let turn = 0, lastTruncated = -1;
		for await (const call of recordedCalls(file)) {
			const stats = models.getOrInsertComputed(call.model, modelStats);
			if (turn !== call.message) {
				previousEdits = turn + 1 === call.message ? edits : new Map();
				edits = new Map();
				turn = call.message;
			}

			tools[call.name] = (tools[call.name] ?? 0) + 1;
			stats[call.source]++;
			// Nested results are visible only through the parent's output.
			if (call.source === "direct") stats.output_text_bytes += Buffer.byteLength(call.output ?? "");
			if (call.failed) failures++;
			if (call.incompleteNested) incompleteNested++;
			if (call.argumentsMissing) missingArguments++;
			if (call.name === "bash" && (call.durationMs ?? 0) > 60_000) longBash++;
			for (const hint of (call.output ?? "").matchAll(/^Hint(?: \[([\w]+)\])?: (.+)$/gm)) {
				const key = hint[1] ?? hint[2];
				hints[key] = (hints[key] ?? 0) + 1;
			}

			if (call.truncated) {
				stats.truncations++;
				if (lastTruncated !== turn) {
					stats.truncated_turns++;
					if (lastTruncated === turn - 1) stats.consecutive_truncated_turns++;
					lastTruncated = turn;
				}
			}

			if (call.name === "edit" && call.failed) failedEdits++;
			if (call.name !== "edit" && call.name !== "read") continue;
			if (typeof call.arguments.path !== "string" || call.failed === undefined) continue;
			const path = toolPath(call.cwd, call.arguments.path);
			if (call.name === "read") {
				// Count each edited file once per turn, even if read back in chunks.
				const edited = previousEdits.get(path);
				if (edited && !call.failed) {
					edited.next_turn_rereads++;
					previousEdits.delete(path);
				}
				continue;
			}

			// Repeated failures on one path are one recovery opportunity.
			const failure = failedPaths.get(path);
			if (call.failed) {
				if (!failure) {
					stats.failed_edit_sequences++;
					failedPaths.set(path, { message: turn, stats });
				}
				continue;
			}

			if (!edits.has(path)) stats.edited_files++;
			edits.set(path, stats);
			if (failure) {
				failure.stats.recovered_edits++;
				failure.stats.recovery_turns += turn - failure.message;
				failedPaths.delete(path);
			}
		}
	}

	const sum = (key: keyof ModelStats) => models.values().reduce((n, stats) => n + stats[key], 0);
	return {
		sessions: files.length, direct: sum("direct"), nested: sum("nested"), tools, hints,
		failures, failed_edits: failedEdits, recovered_edits: sum("recovered_edits"), recovery_turns: sum("recovery_turns"),
		truncations: sum("truncations"), foreground_bash_over_minute: longBash,
		incomplete_nested_records: incompleteNested, nested_arguments_missing: missingArguments,
		by_model: Object.fromEntries(Array.from(models, ([model, stats]) => [model, {
			...stats,
			reread_rate: stats.edited_files ? stats.next_turn_rereads / stats.edited_files : null,
			recovery_rate: stats.failed_edit_sequences ? stats.recovered_edits / stats.failed_edit_sequences : null,
		}])),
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
