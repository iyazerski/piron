import { expect, test } from "bun:test";
import codemodeOnly from "../codemode-only.ts";
import { withTestSession } from "./helpers.ts";

test("labels direct and reordered script images without guessing for duplicate files", async () => {
	await withTestSession([codemodeOnly], async ({ extensionRunner: runner }) => {
		const a = { type: "image", mimeType: "image/png", data: "YQ==" } as const;
		const b = { ...a, data: "Yg==" };
		const read = (path: string, image: typeof a | typeof b, parentToolCallId?: string) =>
			runner.emitToolResult({
				type: "tool_result", toolName: "read", toolCallId: path, parentToolCallId, input: { path },
				content: [image], structuredContent: image, isError: false, details: undefined,
			});
		const direct = await read("a.png", a);
		expect(direct?.content).toEqual([{ type: "text", text: 'Source: "a.png"' }, a]);
		expect(direct?.structuredContent).toEqual(a);

		await read("a.png", a, "script");
		await read("b.png", b, "script");
		await read("copy.png", a, "script");
		const result = await runner.emitToolResult({
			type: "tool_result", toolName: "codemode", toolCallId: "script", input: {},
			content: [b, a], isError: false, details: undefined,
		});
		expect(result?.content).toEqual([{ type: "text", text: 'Source: "b.png"' }, b, a]);
	});
});

test("keeps the final Bash progress frame, CRLF, diagnostics and raw structured output", async () => {
	await withTestSession([codemodeOnly], async ({ extensionRunner: runner }) => {
		const output = "build\r\n10%\r50%\r100%\r\nerror: failed\n";
		const result = await runner.emitToolResult({
			type: "tool_result", toolName: "bash", toolCallId: "build", input: { command: "build" },
			content: [{ type: "text", text: output }], structuredContent: { output }, isError: true, details: undefined,
		});
		expect(result?.content).toEqual([{ type: "text", text: "build\r\n100%\r\nerror: failed\n" }]);
		expect(result?.structuredContent).toEqual({ output });
	});
});
