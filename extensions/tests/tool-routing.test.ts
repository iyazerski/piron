import { expect, test } from "bun:test";
import { chmod, mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fauxAssistantMessage as reply, fauxProvider, fauxToolCall, getCurrentSystemPrompt, getCurrentTools } from "@earendil-works/pi-ai";
import routing from "../routing.ts";
import { withTestSession } from "./helpers.ts";

test("routes Bash through codemode and restores direct Bash when codemode is off", async () => {
	const faux = fauxProvider();
	await withTestSession([routing, (pi) => pi.registerProvider(faux.provider)], async (session) => {
		await session.bindExtensions({});
		await session.setModel(faux.getModel());
		const direct = session.getActiveToolNames();
		session.setActiveToolsByName([...direct, "codemode"]);
		const code = `// @options: {"timeout_ms":5000}
text(await sh("printf 'first\\\\rsecond\\\\rready'", 2));
try { await sh("printf failed; exit 4"); } catch (e) { text(e.exit_code + ": " + e.output); }
return await sh("echo diagnostic >&2; exit 7")`;
		const seen: { tools: string[]; prompt: string }[] = [];
		const run = reply(fauxToolCall("codemode", { code }), { stopReason: "toolUse" });
		faux.setResponses([run, reply("done"), reply("done")].map((response) => ({ messages }) => {
			seen.push({ tools: getCurrentTools(messages).map((tool) => tool.name), prompt: getCurrentSystemPrompt(messages) });
			return response;
		}));
		await session.prompt("run");
		expect(seen).toHaveLength(2);
		for (const { tools, prompt } of seen) {
			expect(tools.sort()).toEqual(["codemode", "edit", "read", "write"]);
			expect(prompt).not.toContain("- bash:");
			expect(prompt).not.toContain("Use bash for");
			expect(prompt).toContain("await sh(");
			expect(prompt).not.toContain("tools.bash");
		}
		const result = session.messages.find((message) => message.role === "toolResult");
		expect(result?.isError).toBe(true);
		const output = JSON.stringify(result?.content);
		expect(output).toContain("ready");
		expect(output).not.toContain("first");
		expect(output).toContain("4: failed");
		expect(output).toContain("Bash exited with code 7");
		expect(output).toContain("diagnostic");
		expect(result?.nestedCalls?.calls.map((call) => call.name)).toEqual(["bash", "bash", "bash"]);
		expect(session.messages.find((message) => message.role === "assistant")?.content)
			.toContainEqual(expect.objectContaining({ type: "toolCall", arguments: { code } }));

		session.setActiveToolsByName(direct);
		await session.prompt("again");
		expect(seen[2].tools.sort()).toEqual(direct.sort());
		expect(seen[2].prompt).not.toContain("await sh(");
	});
});

test("codemode-only keeps file schemas and script previews without advertising a second shell API", async () => {
	const faux = fauxProvider();
	await withTestSession([routing, (pi) => pi.registerProvider(faux.provider)], async (session) => {
		await session.bindExtensions({});
		await session.setModel(faux.getModel());
		session.settingsManager.applyOverrides({ codemode: { mode: "only" } });
		session.setActiveToolsByName([...session.getActiveToolNames(), "codemode"]);
		const code = 'const sh = "local"; throw new Error(sh)';
		let prompt = "";
		faux.setResponses([
			({ messages }) => {
				prompt = getCurrentSystemPrompt(messages);
				return reply(fauxToolCall("codemode", { code }), { stopReason: "toolUse" });
			},
			reply("done"),
		]);
		await session.prompt("run");
		expect(prompt).toContain("await sh(");
		expect(prompt).not.toContain("### `bash`");
		expect(prompt).toContain("### `read`");
		expect(prompt).toContain("### `edit`");
		const result = session.messages.find((message) => message.role === "toolResult");
		expect(JSON.stringify(result?.content)).toMatch(/Error: local.*codemode\.js:1:\d{1,2}\)/);
		expect(session.messages.find((message) => message.role === "assistant")?.content)
			.toContainEqual(expect.objectContaining({ type: "toolCall", arguments: { code } }));
	});
});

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
		await withTestSession([routing], async (session, root) => {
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
			expect(result.systemPromptOptions.sections.tool_routing).toBeUndefined();
		});

		await withTestSession([routing], async (session, root) => {
			session.setActiveToolsByName([...session.getActiveToolNames(), "codemode"]);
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
			expect(result.systemPromptOptions.sections.tool_routing).toContain("rg, fd, jq, git");
		});
	} finally {
		if (prevPath === undefined) delete process.env.PATH;
		else process.env.PATH = prevPath;
		if (prevAgentDir === undefined) delete process.env.PI_CODING_AGENT_DIR;
		else process.env.PI_CODING_AGENT_DIR = prevAgentDir;
	}
});
