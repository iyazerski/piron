import { expect, test } from "bun:test";
import { chmod, mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fauxAssistantMessage as reply, fauxProvider, fauxToolCall, getCurrentSystemPrompt, getCurrentTools } from "@earendil-works/pi-ai";
import codemodeOnly from "../codemode-only.ts";
import { withTestSession } from "./helpers.ts";

function expectHelpers(prompt: string) {
	expect(prompt).toContain("read(path, offset?, limit?)");
	expect(prompt).toContain("edit(path, [[oldText, newText], ...])");
	expect(prompt).toContain("write(path, content)");
	expect(prompt).toContain("bash(command, timeoutSeconds?)");
	expect(prompt).not.toMatch(/\btools?\.(read|write|edit|bash)\b|\bsh\(|edits\[\]|### `(read|edit|write|bash)`|declare const tools: \{ (read|write|edit|bash)\(/);
}

test("declares only codemode across requests, keeps nested shell calls and restores tools when inactive", async () => {
	const faux = fauxProvider();
	await withTestSession([codemodeOnly, (pi) => pi.registerProvider(faux.provider)], async (session) => {
		await session.bindExtensions({});
		await session.setModel(faux.getModel());
		const direct = session.getActiveToolNames().filter((name) => name !== "codemode");
		const code = `// @options: {"timeout_ms":5000}
text(await bash("printf 'first\\\\rsecond\\\\rready'", 2));
try { await bash("printf failed; exit 4"); } catch (e) { text(e.exit_code + ": " + e.output); }
return await bash("echo diagnostic >&2; exit 7")`;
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
			expectHelpers(prompt + "\n" + description);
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
		expect(seen[2].prompt).not.toContain("await bash(");
	});
});

test("native only mode omits inline schemas for helpers and keeps original script locations", async () => {
	const faux = fauxProvider();
	await withTestSession([codemodeOnly, (pi) => pi.registerProvider(faux.provider)], async (session) => {
		await session.bindExtensions({});
		await session.setModel(faux.getModel());
		session.settingsManager.applyOverrides({ codemode: { mode: "only" } });
		const code = 'const read = "local"; throw new Error(read)';
		let prompt = "";
		faux.setResponses([
			({ messages }) => {
				prompt = getCurrentSystemPrompt(messages);
				return reply(fauxToolCall("codemode", { code }), { stopReason: "toolUse" });
			},
			reply("done"),
		]);
		await session.prompt("run");
		expectHelpers(prompt);
		expect(prompt).not.toContain("<codemode>");
		const result = session.messages.find((message) => message.role === "toolResult");
		expect(JSON.stringify(result?.content)).toMatch(/Error: local.*codemode\.js:1:\d{1,2}\)/);
		expect(session.messages.find((message) => message.role === "assistant")?.content)
			.toContainEqual(expect.objectContaining({ type: "toolCall", arguments: { code } }));
	});
});

test("helper discovery and calls agree while pi handles file operations and recovery hints", async () => {
	const faux = fauxProvider();
	await withTestSession([codemodeOnly, (pi) => pi.registerProvider(faux.provider)], async (session) => {
		await session.bindExtensions({});
		await session.setModel(faux.getModel());
		const code = `
const names = ["bash", "read", "edit", "write"];
text(await api(...names));
text(await api({ query: "file edit bash read write" }));
for (const name of names) {
	const catalog = [...ALL_TOOLS, ...await searchTools(name)];
	if (catalog.some(t => t.name === name) || await describeTool(name) || name in tools || name in globalThis.tools) throw Error("raw tool advertised");
	try { await tools[name.toUpperCase()]({}) } catch (e) { text(e.message) }
}
await write("a", "before\\nsecond\\nthird");
await edit("a", [["before", "after"], ["second", "new line"]]);
text(await read("a", 2, 1));
text(await read("a"));
await edit("a", [["missing", "after"]]);`;
		faux.setResponses([reply(fauxToolCall("codemode", { code }), { stopReason: "toolUse" }), reply("done")]);
		await session.prompt("run");
		const result = session.messages.find((message) => message.role === "toolResult");
		const output = result?.content.map((part) => part.type === "text" ? part.text : "").join("\n");
		expect(output).not.toMatch(/tools\.(bash|edit|read|write)|edits\[\]\.oldText|^(bash|edit|read|write)\(.*\) — /m);
		for (const name of ["bash", "read", "edit", "write"]) {
			expect(output).toContain("\n" + name + "(");
			expect(output).toContain("Use the helper directly: " + name + "(");
		}
		expect(output).toContain("after\nnew line\nthird");
		expect(output).toContain("Hint [recovery]");
		expect(result?.nestedCalls?.calls.map((call) => call.name)).toEqual(["write", "edit", "read", "read", "edit"]);
		expect(result?.nestedCalls?.calls[2].arguments).toEqual({ path: "a", offset: 2, limit: 1 });
	});
});

test("switching to read-only Codemode removes stale native instructions without enabling inactive helpers", async () => {
	const faux = fauxProvider();
	await withTestSession([codemodeOnly, (pi) => pi.registerProvider(faux.provider)], async (session) => {
		await session.bindExtensions({});
		await session.setModel(faux.getModel());
		session.setActiveToolsByName(["read", "edit", "write", "bash"]);
		let history = "";
		faux.setResponses([reply("ok"), ({ messages }) => {
			history = JSON.stringify(messages.filter((m) => m.role === "system"));
			return reply(fauxToolCall("codemode", { code: "return [typeof read, typeof edit, typeof write, typeof bash]" }), { stopReason: "toolUse" });
		}, reply("done")]);
		await session.prompt("direct");
		session.setActiveToolsByName(["read", "codemode"]);
		await session.prompt("read only");
		expect(history).toContain("read(path, offset?, limit?)");
		expect(history).not.toMatch(/- read:|- Use (edit|write)|edits\[\]|\btools\.read\b|\b(edit|write|bash)\(/);
		const output = session.messages.find((m) => m.role === "toolResult")?.content;
		expect(JSON.stringify(output)).toMatch(/function.*undefined.*undefined.*undefined/);
	});
});

test("reuses self-contained functions in fresh scripts and discards failed redefinitions", async () => {
	const faux = fauxProvider();
	await withTestSession([codemodeOnly, (pi) => pi.registerProvider(faux.provider)], async (session) => {
		await session.bindExtensions({});
		await session.setModel(faux.getModel());
		const scripts = [
			'store("prefix", "hello"); define("greet", async who => (await bash("printf " + load("prefix"))) + " " + who); return await use("greet")("now")',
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

test("saved functions from earlier chats still run without exposing the old API to new scripts", async () => {
	const faux = fauxProvider();
	await withTestSession([codemodeOnly, (pi) => pi.registerProvider(faux.provider)], async (session) => {
		await session.bindExtensions({});
		await session.setModel(faux.getModel());
		const scripts = [
			`await write("a", "before"); store("piron:functions", { legacy: 'async () => (await tools.read({path:"a"})) + await sh("printf !")' })`,
			`define("check", async path => (await read(path)) + await bash("printf !"))`,
			`text(await use("legacy")()); await edit("a", [["before", "after"]]); text(await use("check")("a")); return typeof sh`,
		];
		faux.setResponses(scripts.flatMap((code) => [reply(fauxToolCall("codemode", { code }), { stopReason: "toolUse" }), reply("done")]));
		for (const index of scripts.keys()) await session.prompt(`step ${index}`);
		const result = session.messages.filter((m) => m.role === "toolResult").at(-1);
		expect(result?.isError).toBe(false);
		expect(JSON.stringify(result?.content)).toMatch(/before!.*after!.*undefined/);
	});
});

test("scripts read large files whole and failed scripts report results they never returned", async () => {
	const faux = fauxProvider();
	await withTestSession([codemodeOnly, (pi) => pi.registerProvider(faux.provider)], async (session, root) => {
		await session.bindExtensions({});
		await session.setModel(faux.getModel());
		const large = JSON.stringify(Array.from({ length: 5000 }, (_, i) => `entry ${i} é`), null, 1) + "\n";
		await writeFile(join(root, "large.json"), large);
		await writeFile(join(root, "minified.json"), JSON.stringify("x".repeat(60_000)));
		await writeFile(join(root, "huge.log"), "line\n".repeat(300_000));
		const scripts = [
			`const whole = await read("large.json");
await write("copy.json", whole);
text(await read("large.json", 2, 1));
return [JSON.parse(whole).length, JSON.parse(await read("minified.json")).length]`,
			'return await read("huge.log")',
			`text(await bash("echo already shown"));
const found = await bash("echo useful finding");
await bash("seq 2000");
await bash("exit 3")`,
		];
		faux.setResponses(scripts.flatMap((code) => [reply(fauxToolCall("codemode", { code }), { stopReason: "toolUse" }), reply("done")]));
		for (const index of scripts.keys()) await session.prompt(`step ${index}`);
		const results = session.messages.filter((m) => m.role === "toolResult");
		const outputs = results.map((m) => m.content.map((part) => part.type === "text" ? part.text : "").join("\n"));

		expect(await readFile(join(root, "copy.json"), "utf8")).toBe(large);
		expect(outputs[0]).toContain("[5000,60000]");
		expect(outputs[0]).toContain("Use offset=3 to continue");
		expect(outputs[0]).not.toContain("Results of successful calls");

		expect(results[1].isError).toBe(true);
		expect(outputs[1]).toContain("Pass offset and limit");

		expect(results[2].isError).toBe(true);
		expect(outputs[2]).toContain("Bash exited with code 3");
		expect(outputs[2]).toContain("--- bash: echo useful finding\nuseful finding");
		expect(outputs[2]).toContain("characters omitted");
		expect(outputs[2].match(/already shown/g)).toHaveLength(1);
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
