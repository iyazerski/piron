import { expect, test } from "bun:test";
import { chmod, mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { Type } from "typebox";
import routing from "../routing.ts";
import { withTestSession } from "./helpers.ts";

const stubCodemode = (pi: ExtensionAPI) => {
	pi.registerTool({
		name: "codemode",
		label: "codemode",
		description: "",
		parameters: Type.Object({}),
		execute: async () => ({ content: [], details: undefined }),
	});
};

async function installStubs(dir: string, names: string[]): Promise<void> {
	await mkdir(dir, { recursive: true });
	for (const name of names) {
		const file = join(dir, name);
		await writeFile(file, "#!/bin/sh\n");
		await chmod(file, 0o755);
	}
}

test("adapts bash snippet to installed tools and replaces verbose docs with a pointer", async () => {
	const prevPath = process.env.PATH;
	const prevAgentDir = process.env.PI_CODING_AGENT_DIR;
	try {
		await withTestSession([stubCodemode, routing], async (session, root) => {
			const bin = join(root, "path-bin");
			await installStubs(bin, ["git"]);
			process.env.PATH = bin;
			process.env.PI_CODING_AGENT_DIR = root;

			const result = await session.extensionRunner.emitBeforeAgentStart(
				{ messageType: "user", prompt: "hi" },
				{
					cwd: root,
					selectedTools: session.getActiveToolNames(),
					toolSnippets: { bash: "Execute bash commands" },
				},
			);
			expect(result.systemPromptOptions.toolSnippets.bash).toBe(
				"Execute bash commands in the cwd, fresh each call (grep, find, git, etc.)",
			);
			expect(result.systemPromptOptions.sections.docs).toMatch(/^Pi harness docs: .+ \(read only when asked about pi itself\)\.$/);
			const text = result.systemPromptOptions.sections.tool_routing ?? "";
			expect(text).toContain("Minimize tool turns and returned output.");
			expect(text).toContain("`codemode`");
			expect(text).not.toContain("not grep or find");
			expect(text).not.toContain("not cat, head, tail");
		});

		await withTestSession([stubCodemode, routing], async (session, root) => {
			const pathBin = join(root, "path-bin");
			const agentBin = join(root, "bin");
			await installStubs(pathBin, ["jq", "git"]);
			await installStubs(agentBin, ["rg", "fd"]);
			process.env.PATH = pathBin;
			process.env.PI_CODING_AGENT_DIR = root;

			const result = await session.extensionRunner.emitBeforeAgentStart(
				{ messageType: "user", prompt: "hi" },
				{
					cwd: root,
					selectedTools: session.getActiveToolNames(),
					toolSnippets: { bash: "Execute bash commands" },
				},
			);
			expect(result.systemPromptOptions.toolSnippets.bash).toBe(
				"Execute bash commands in the cwd, fresh each call (rg, fd, jq, git, etc.)",
			);
		});
	} finally {
		if (prevPath === undefined) delete process.env.PATH;
		else process.env.PATH = prevPath;
		if (prevAgentDir === undefined) delete process.env.PI_CODING_AGENT_DIR;
		else process.env.PI_CODING_AGENT_DIR = prevAgentDir;
	}
});
