import { expect, test } from "bun:test";
import { mkdtemp, rm } from "node:fs/promises";
import { join } from "node:path";
import { toolStats } from "../scripts/tool-stats.ts";
import { assistant } from "./helpers.ts";

test("measures recovery, rereads and consecutive truncations across direct and nested calls by model", async () => {
	const root = await mkdtemp("/tmp/piron-stats-");
	try {
		const file = join(root, "session.jsonl");
		const entries: unknown[] = [{ type: "session", cwd: root }];
		function turn(model: string, name: string, result: Record<string, unknown>, path = "file") {
			const id = String(entries.length);
			const message = assistant([{ type: "toolCall", id, name, arguments: { path } }]);
			entries.push({ type: "message", message: { ...message, model } }, { type: "message", message: {
				role: "toolResult", toolCallId: id, toolName: name, content: [], isError: false, ...result,
			} });
		}
		const truncated = { details: { fullOutputPath: "/tmp/log" }, content: [{ type: "text", text: "é" }] };
		const read = { name: "read", arguments: { path: "@./file" }, status: "ok" };
		turn("one", "edit", { isError: true });
		turn("one", "edit", { isError: true });
		turn("one", "edit", {}, join(root, "file"));
		turn("one", "codemode", { ...truncated, nestedCalls: { complete: true, calls: [read, read] } });
		turn("one", "codemode", { ...truncated, nestedCalls: { complete: false, calls: [
			{ name: "edit", arguments: { path: "other" }, status: "unfinished" },
		] } });
		turn("two", "edit", { isError: true });
		await Bun.write(file, entries.map((entry) => JSON.stringify(entry)).join("\n"));

		const stats = await toolStats([file]);
		expect(stats.failed_edits).toBe(3);
		expect(stats.by_model.one).toMatchObject({
			output_text_bytes: 4, truncations: 2, consecutive_truncated_turns: 1,
			next_turn_rereads: 1, reread_rate: 1, recovery_rate: 1, recovery_turns: 2,
		});
		expect(stats.by_model.two).toMatchObject({ recovery_rate: 0, reread_rate: null });
	} finally {
		await rm(root, { recursive: true, force: true });
	}
});
