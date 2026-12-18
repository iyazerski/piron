import { expect, test } from "bun:test";
import { chmod, mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fauxAssistantMessage as reply, fauxProvider, fauxToolCall, getCurrentSystemPrompt, getCurrentTools } from "@earendil-works/pi-ai";
import codemodeOnly from "../codemode-only.ts";
import { withTestSession } from "./helpers.ts";

test("declares only codemode across requests, keeps nested shell calls and restores tools when inactive", async () => {
	const faux = fauxProvider();
	await withTestSession([codemodeOnly, (pi) => pi.registerProvider(faux.provider)], async (session) => {
		await session.bindExtensions({});
		await session.setModel(faux.getModel());
		const direct = session.getActiveToolNames().filter((name) => name !== "codemode");
		const code = `// @options: {"timeout_ms":5000}
text(await sh("printf 'first\\\\rsecond\\\\rready'", 2));
try { await sh("printf failed; exit 4"); } catch (e) { text(e.exit_code + ": " + e.output); }
return await sh("echo diagnostic >&2; exit 7")`;
		const seen: { tools: string[]; prompt: string; description?: string }[] = [];
		const run = reply(fauxToolCall("codemode", { code }), { stopReason: "toolUse" });
		faux.setResponses([run, reply("done"), reply("done")].map((response) => ({ messages }) => {
			const tools = getCurrentTools(messages);
			seen.push({ tools: tools.map((tool) => tool.name), prompt: getCurrentSystemPrompt(messages), description: tools[0]?.description });
			return response;
		}));
		await session.prompt("run");
		expect(seen).toHaveLength(2);
		for (const { tools, prompt, description } of seen) {
			expect(tools).toEqual(["codemode"]);
			expect(prompt).toContain("`codemode` is the only direct tool");
			expect(prompt).not.toMatch(/^- Use (read|edit|write) |Additional tools may be available/m);
			expect(description).not.toContain("the tools you are offered");
			expect(description).toContain("`image()` for images");
			expect(prompt).not.toContain("Use bash for");
			expect(prompt).toContain("await sh(");
			expect(prompt).not.toContain("tools.bash");
			expect(prompt).toContain("tools.edit(");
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
	await withTestSession([codemodeOnly, (pi) => pi.registerProvider(faux.provider)], async (session) => {
		await session.bindExtensions({});
		await session.setModel(faux.getModel());
		session.settingsManager.applyOverrides({ codemode: { mode: "only" } });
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
		expect(prompt).not.toMatch(/^- Use (read|edit|write) /m);
		const result = session.messages.find((message) => message.role === "toolResult");
		expect(JSON.stringify(result?.content)).toMatch(/Error: local.*codemode\.js:1:\d{1,2}\)/);
		expect(session.messages.find((message) => message.role === "assistant")?.content)
			.toContainEqual(expect.objectContaining({ type: "toolCall", arguments: { code } }));
	});
});

test("keeps shell discovery and execution on sh while retaining file APIs and nested hints", async () => {
	const faux = fauxProvider();
	await withTestSession([codemodeOnly, (pi) => pi.registerProvider(faux.provider)], async (session) => {
		await session.bindExtensions({});
		await session.setModel(faux.getModel());
		const code = `
const catalog = [...ALL_TOOLS, ...await searchTools("bash")];
if (catalog.some(t => t.name === "bash") || await describeTool("bash") || "bash" in tools || "bash" in globalThis.tools) throw Error("raw Bash advertised");
text(await api("bash", "read"));
for (const name of ["bash", "Bash"]) {
	try { await tools[name]({command: "echo unexpected"}) } catch (e) { text(e.message) }
}
await tools.write({path: "a", content: "before"});
await tools.edit({path: "a", edits: [{oldText: "before", newText: "after"}]});
text(await tools.read({path: "a"}));
await tools.edit({path: "a", edits: [{oldText: "missing", newText: "after"}]});`;
		faux.setResponses([reply(fauxToolCall("codemode", { code }), { stopReason: "toolUse" }), reply("done")]);
		await session.prompt("run");
		const result = session.messages.find((message) => message.role === "toolResult");
		const output = JSON.stringify(result?.content);
		expect(output).not.toContain("tools.bash");
		expect(output).toContain("Use sh(");
		expect(output).toContain("tools.read(");
		expect(output).toContain("after");
		expect(output).toContain("Hint [recovery]");
		expect(result?.nestedCalls?.calls.map((call) => call.name)).toEqual(["write", "edit", "read", "edit"]);
	});
});

test("reuses self-contained functions in fresh scripts and discards failed redefinitions", async () => {
	const faux = fauxProvider();
	await withTestSession([codemodeOnly, (pi) => pi.registerProvider(faux.provider)], async (session) => {
		await session.bindExtensions({});
		await session.setModel(faux.getModel());
		const scripts = [
			'store("prefix", "hello"); define("greet", async who => (await sh("printf " + load("prefix"))) + " " + who); return await use("greet")("now")',
			'define("greet", () => "wrong"); throw Error("rollback")',
			'text(use()); return await use("greet")("again")',
			'return use("missing")',
		];
		faux.setResponses(scripts.flatMap((code) => [reply(fauxToolCall("codemode", { code }), { stopReason: "toolUse" }), reply("done")]));
		for (const index of scripts.keys()) await session.prompt(`step ${index}`);
		const results = session.messages.filter((m) => m.role === "toolResult").map((m) => JSON.stringify(m.content));
		expect(results[0]).toContain("hello now");
		expect(results[1]).toContain("rollback");
		expect(results[2]).toContain("greet");
		expect(results[2]).toContain("hello again");
		expect(results[3]).toContain("Unknown function: missing");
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

test("lists available shell commands and replaces verbose docs with a pointer", async () => {
	const prevPath = process.env.PATH;
	const prevAgentDir = process.env.PI_CODING_AGENT_DIR;
	try {
		await withTestSession([codemodeOnly], async (session, root) => {
			await session.bindExtensions({});
			const bin = join(root, "path-bin");
			await installStubs(bin, ["git"]);
			process.env.PATH = bin;
			process.env.PI_CODING_AGENT_DIR = root;
			const result = await session.extensionRunner.emitBeforeAgentStart(
				{ messageType: "user", prompt: "hi" },
				{ cwd: root, selectedTools: session.getActiveToolNames() },
			);
			expect(result.systemPromptOptions.sections.tool_guidance).toContain("grep, find, git");
			expect(result.systemPromptOptions.sections.docs).toMatch(/^Pi harness docs: .+ \(for questions about pi or troubleshooting Codemode\)\.$/);
		});

		await withTestSession([codemodeOnly], async (session, root) => {
			await session.bindExtensions({});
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
				},
			);
			expect(result.systemPromptOptions.sections.tool_guidance).toContain("rg, fd, jq, git");
		});
	} finally {
		if (prevPath === undefined) delete process.env.PATH;
		else process.env.PATH = prevPath;
		if (prevAgentDir === undefined) delete process.env.PI_CODING_AGENT_DIR;
		else process.env.PI_CODING_AGENT_DIR = prevAgentDir;
	}
});
