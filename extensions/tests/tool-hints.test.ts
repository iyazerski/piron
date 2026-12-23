import { expect, test } from "bun:test";
import { writeFile } from "node:fs/promises";
import { join } from "node:path";
import { createEditTool, type ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { Type } from "typebox";
import hints from "../lib/tool-hints.ts";
import { assistant, withTestSession } from "./helpers.ts";

test("surfaces nested edit recovery hints on the codemode result while preserving structured output", async () => {
	await withTestSession([hints], async (session) => {
		const runner = session.extensionRunner;
		await runner.emitToolResult({
			type: "tool_result", toolName: "edit", toolCallId: "script/2", parentToolCallId: "script",
			input: { path: "file" }, content: [{ type: "text", text: "Could not find edits[1] in file." }], isError: true, details: undefined,
		});
		const result = await runner.emitToolResult({
			type: "tool_result", toolName: "codemode", toolCallId: "script",
			input: { code: "" }, content: [], structuredContent: { ok: true }, isError: false, details: undefined,
		});
		expect(result?.structuredContent).toEqual({ ok: true });
		const text = JSON.stringify(result?.content ?? []);
		expect(text).toContain("Hint [recovery]: Reread");
	});
});

test("matches recovery advice to pi's edit errors, not unrelated failures", async () => {
	await withTestSession([hints], async ({ extensionRunner }, root) => {
		await writeFile(join(root, "file"), "first line\nsecond line\n");
		const edit = createEditTool(root);
		const advice = async (path: string, ...targets: string[]) => {
			const input = { path, edits: targets.map((oldText) => ({ oldText, newText: "changed" })) };
			const error = await edit.execute("edit", input).catch((err: Error) => err);
			if (!(error instanceof Error)) throw new Error("Expected edit to fail");
			const result = await extensionRunner.emitToolResult({
				type: "tool_result", toolName: "edit", toolCallId: "edit", input, isError: true,
				content: [{ type: "text", text: error.message }], details: undefined,
			});
			return result?.content?.at(-1);
		};
		expect(await advice("file", "missing")).toMatchObject({ text: expect.stringContaining("current file") });
		expect(await advice("file", "line")).toMatchObject({ text: expect.stringContaining("nearby unique line") });
		expect(await advice("file", "first", "first line")).toMatchObject({ text: expect.stringContaining("Combine") });
		expect(await advice("absent", "first")).toBeUndefined();
	});
});

test("blocks foreground CI watches when background_job is active", async () => {
	const jobs = (pi: ExtensionAPI) => pi.registerTool({
		name: "background_job", label: "Background job", description: "",
		parameters: Type.Object({}), execute: async () => ({ content: [], details: undefined }),
	});
	await withTestSession([hints, jobs], async (session) => {
		const runner = session.extensionRunner;
		const cases: [string, boolean][] = [
			["gh run watch 1 --exit-status", true],
			["timeout 1200 gh pr checks 1 --watch --interval 20", true],
			["cd repo && GH_TOKEN=$T gh run watch 123", true],
			["gh pr checks 32 --watch --interval 5 2>&1 || gh pr view 32", true],
			["gh pr checks 14", false],
			["gh run watch --help", false],
			["cat > /tmp/w.sh <<'EOF'\ngh run watch 1\nEOF", false],
			["ssh host 'gh run watch 1'", false],
		];
		for (const [command, blocked] of cases) {
			const result = await runner.emitToolCall({ type: "tool_call", toolName: "bash", toolCallId: "call", parentToolCallId: "script", input: { command } });
			expect(result?.block ?? false, command).toBe(blocked);
			if (blocked) expect(result?.reason).toContain("tools.background_job");
		}
	});
});

test("blocks direct and nested reads alongside a direct edit or write to the same file", async () => {
	await withTestSession([hints], async (session, root) => {
		const runner = session.extensionRunner;
		const file = join(root, "file.ts");
		session.sessionManager.appendMessage(assistant([
			{ type: "toolCall", id: "edit", name: "edit", arguments: { path: file } },
			{ type: "toolCall", id: "read", name: "read", arguments: { path: file } },
		]));
		const readEvent = { type: "tool_call", toolName: "read", toolCallId: "read", input: { path: file } } as const;
		expect((await runner.emitToolCall(readEvent))?.block).toBe(true);
		session.sessionManager.appendMessage(assistant([
			{ type: "toolCall", id: "write", name: "write", arguments: { path: file } },
			{ type: "toolCall", id: "script", name: "codemode", arguments: { code: "" } },
		]));
		expect((await runner.emitToolCall({ type: "tool_call", toolName: "read", toolCallId: "script/1", parentToolCallId: "script", input: { path: file } }))?.block).toBe(true);
		session.sessionManager.appendMessage(assistant([{ type: "toolCall", id: "read", name: "read", arguments: { path: file } }]));
		expect(await runner.emitToolCall(readEvent)).toBeUndefined();
	});
});
