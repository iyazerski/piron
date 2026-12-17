import { expect, test } from "bun:test";
import { chmod, mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { createEditTool, type ExtensionAPI, type ToolResultEvent } from "@earendil-works/pi-coding-agent";
import { Type } from "typebox";
import hints, { type HintKind } from "../lib/tool-hints.ts";
import { assistant, withTestSession } from "./helpers.ts";

const truncation = { content: "", truncated: true, truncatedBy: "lines", totalLines: 5000, totalBytes: 1, outputLines: 2000,
	outputBytes: 1, lastLinePartial: false, firstLineExceedsLimit: false, maxLines: 2000, maxBytes: 51200 } as const;

test("surfaces nested bash output and edit recovery hints on the codemode result while preserving structured output", async () => {
	await withTestSession([hints], async (session) => {
		const runner = session.extensionRunner;
		await runner.emitToolResult({
			type: "tool_result", toolName: "bash", toolCallId: "script/1", parentToolCallId: "script",
			input: { command: "cargo test" }, content: [], isError: false, details: { truncation },
		});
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
		expect(text).toContain("Hint [output]");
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

test("adapts output and parallel hints to rg and codemode availability", async () => {
	const prevPath = process.env.PATH;
	const prevAgentDir = process.env.PI_CODING_AGENT_DIR;
	try {
		await withTestSession([hints], async (session, root) => {
			process.env.PATH = join(root, "empty-bin");
			process.env.PI_CODING_AGENT_DIR = root;
			const runner = session.extensionRunner;
			const outRes = await runner.emitToolResult({
				type: "tool_result", toolName: "bash", toolCallId: "b1",
				input: { command: "cat log" }, content: [], isError: false, details: { truncation },
			});
			expect(JSON.stringify(outRes?.content ?? [])).not.toContain("rg -m");

			const file = join(root, "file.ts");
			session.sessionManager.appendMessage(assistant([
				{ type: "toolCall", id: "edit", name: "edit", arguments: { path: file } },
				{ type: "toolCall", id: "read", name: "read", arguments: { path: file } },
			]));
			const blocked = await runner.emitToolCall({ type: "tool_call", toolName: "read", toolCallId: "read", input: { path: file } });
			expect(blocked?.block).toBe(true);
			expect(blocked?.reason).not.toContain("codemode");
		});

		await withTestSession([hints], async (session, root) => {
			const bin = join(root, "bin");
			await mkdir(bin, { recursive: true });
			const rg = join(bin, "rg");
			await writeFile(rg, "#!/bin/sh\n");
			await chmod(rg, 0o755);
			process.env.PATH = join(root, "empty-bin");
			process.env.PI_CODING_AGENT_DIR = root;
			const outRes = await session.extensionRunner.emitToolResult({
				type: "tool_result", toolName: "bash", toolCallId: "b1",
				input: { command: "cat log" }, content: [], isError: false, details: { truncation },
			});
			expect(JSON.stringify(outRes?.content ?? [])).toContain("rg -m");
		});
	} finally {
		if (prevPath === undefined) delete process.env.PATH;
		else process.env.PATH = prevPath;
		if (prevAgentDir === undefined) delete process.env.PI_CODING_AGENT_DIR;
		else process.env.PI_CODING_AGENT_DIR = prevAgentDir;
	}
});

test("hints on truncated bash or codemode output", async () => {
	const cases: [ToolResultEvent, HintKind, boolean][] = [
		[{ type: "tool_result", toolName: "bash", toolCallId: "call", input: { command: "cargo build" }, content: [], isError: false, details: { truncation } }, "output", true],
		[{ type: "tool_result", toolName: "codemode", toolCallId: "call", input: { code: "" }, content: [{ type: "text", text: "Warning: truncated output (original token count: 9000)\n…" }], isError: false, details: undefined }, "truncated", true],
		[{ type: "tool_result", toolName: "read", toolCallId: "call", input: { path: "hints.ts" }, content: [{ type: "text", text: "Warning: truncated output" }], isError: false, details: undefined }, "output", false],
	];
	for (const [event, kind, expected] of cases) {
		await withTestSession([hints], async (session) => {
			const result = await session.extensionRunner.emitToolResult(event);
			expect(JSON.stringify(result?.content ?? []).includes(`Hint [${kind}]`), JSON.stringify(event.input)).toBe(expected);
		});
	}
	await withTestSession([hints], async (session) => {
		for (const id of ["a", "b"]) {
			await session.extensionRunner.emitToolResult({ type: "tool_result", toolName: "bash", toolCallId: `${id}/1`, parentToolCallId: id,
				input: { command: "cargo build" }, content: [], isError: false, details: { truncation } });
			const result = await session.extensionRunner.emitToolResult({ type: "tool_result", toolName: "codemode", toolCallId: id, input: { code: "" },
				content: [{ type: "text", text: "Warning: truncated output (original token count: 14000)\n…" }], isError: false, details: undefined });
			const text = JSON.stringify(result?.content ?? []);
			expect(text, id).toContain("Hint [truncated]");
			expect(text, id).not.toContain("Hint [output]");
		}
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
			const result = await runner.emitToolCall({ type: "tool_call", toolName: "bash", toolCallId: "call", input: { command } });
			expect(result?.block ?? false, command).toBe(blocked);
		}
	});
});

test("blocks same-turn read beside edit or write", async () => {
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

test("hints on ENOENT only for direct reads alongside a non-read in the same turn", async () => {
	await withTestSession([hints], async ({ extensionRunner: runner }) => {
		const failure = { content: [{ type: "text" as const, text: "Error: ENOENT: no such file or directory" }], isError: true, details: undefined };
		await runner.emit({ type: "turn_start", turnIndex: 0, timestamp: 0 });
		await runner.emitToolCall({ type: "tool_call", toolName: "bash", toolCallId: "stat", input: { command: "git status" } });
		await runner.emitToolCall({ type: "tool_call", toolName: "codemode", toolCallId: "script2", input: { code: "" } });
		const cmRes = await runner.emitToolResult({
			type: "tool_result", toolName: "codemode", toolCallId: "script2", input: { code: "" },
			...failure,
		});
		expect(JSON.stringify(cmRes?.content ?? [])).not.toContain("Hint [parallel]");

		const failedRead = async (toolCallId: string) => {
			const read = { toolName: "read", toolCallId, input: { path: "/tmp/out.png" } } as const;
			await runner.emitToolCall({ type: "tool_call", ...read });
			const result = await runner.emitToolResult({ type: "tool_result", ...read, ...failure });
			return JSON.stringify(result?.content ?? []);
		};
		await runner.emit({ type: "turn_start", turnIndex: 1, timestamp: 1 });
		expect(await failedRead("read1")).not.toContain("Hint [parallel]");
		await runner.emit({ type: "turn_start", turnIndex: 2, timestamp: 2 });
		await runner.emitToolCall({ type: "tool_call", toolName: "bash", toolCallId: "shot", input: { command: "/tmp/shot.sh" } });
		expect(await failedRead("read2")).toContain("Hint [parallel]");
	});
});
