import { expect, test } from "bun:test";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { mkdtemp, readFile, readdir, rm, stat, symlink, writeFile } from "node:fs/promises";
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { Type } from "typebox";
import gui from "../gui.ts";
import codemodeOnly from "../codemode-only.ts";
import { GuiArtifacts } from "../lib/gui-artifacts.ts";
import { setConfig, withTestSession } from "./helpers.ts";

const commands = { browser: "browse", computer: "cua-driver" };

test("stages explicit GUI inputs privately, exports outputs, and cleans staging", async () => {
	const root = await mkdtemp(join(tmpdir(), "pi-gui-test-"));
	let exported: string | undefined;
	try {
		await writeFile(join(root, "upload.txt"), "upload");
		const artifacts = await GuiArtifacts.create(["upload.txt"], root, join(root, "bridge"));
		try {
			expect(await readFile(artifacts.inputs[0].staged, "utf8")).toBe("upload");
			if (process.platform !== "win32") {
				expect((await stat(artifacts.directory)).mode & 0o777).toBe(0o700);
				expect((await stat(artifacts.inputs[0].staged)).mode & 0o777).toBe(0o600);
			}
			const screenshot = join(artifacts.directory, "outputs", "price-$$.png");
			await writeFile(screenshot, "image");
			const report = await artifacts.exportReport("Status: done\nEvidence: " + screenshot);
			exported = report.split("Artifacts:\n")[1].trim();
			expect(exported.startsWith(join(tmpdir(), "pi-gui-"))).toBe(true);
			expect(await readFile(exported, "utf8")).toBe("image");
			expect(report).toContain(`Evidence: ${exported}\n`);
			expect(report).not.toContain(artifacts.directory);
		} finally {
			await artifacts.dispose();
		}
		expect(await readdir(join(root, "bridge"))).toEqual([]);
		await expect(GuiArtifacts.create(["missing"], root, join(root, "bridge"))).rejects.toThrow();
		expect(await readdir(join(root, "bridge"))).toEqual([]);
		const unsafe = await GuiArtifacts.create([], root, join(root, "bridge"));
		try {
			await symlink(join(root, "upload.txt"), join(unsafe.directory, "outputs", "linked"));
			await expect(unsafe.exportReport("Status: done")).rejects.toThrow("regular files");
		} finally {
			await unsafe.dispose();
		}
	} finally {
		if (exported) await rm(dirname(exported), { recursive: true, force: true });
		await rm(root, { recursive: true, force: true });
	}
});

test("rejects unavailable GUI models", async () => {
	setConfig({ gui: commands, subagent: {} });
	await withTestSession([gui], async (session) => {
		const runner = session.extensionRunner;
		const browser = runner.getToolDefinition("browser_use");
		if (!browser) throw new Error("Browser tool not registered");
		await expect(browser.execute("call", { task: "Read the page", model: "missing/gui" }, undefined, undefined, runner.createToolContext("call", undefined))).rejects.toThrow("unavailable");
	});
});

test("exposes GUI subagents as deferred tools and merges GUI and web guidance into tool_guidance", async () => {
	setConfig({ gui: commands, subagent: {} });
	const stubTools = (pi: ExtensionAPI) => {
		pi.registerTool({ name: "web_search", label: "web_search", description: "", exposure: "deferred", parameters: Type.Object({}), execute: async () => ({ content: [], details: undefined }) });
	};
	for (const order of [[stubTools, codemodeOnly, gui], [stubTools, gui, codemodeOnly]]) {
		await withTestSession(order, async (session) => {
			await session.bindExtensions({});
			const runner = session.extensionRunner;
			expect(runner.getToolDefinition("computer_use")?.exposure).toBe("deferred");
			expect(runner.getToolDefinition("browser_use")?.exposure).toBe("deferred");
			expect(session.getActiveToolNames()).not.toContain("computer_use");
			expect(session.getActiveToolNames()).not.toContain("browser_use");

			const result = await runner.emitBeforeAgentStart(
				{ messageType: "user", prompt: "hi" },
				{
					cwd: process.cwd(),
					selectedTools: session.getActiveToolNames(),
				},
			);
			const sections = result.systemPromptOptions.sections;
			expect(sections.tool_guidance).toMatch(/^Minimize tool turns and returned output\./);
			expect(sections.tool_guidance).toContain("`tools.web_search`");
			expect(sections.tool_guidance).toContain("`tools.computer_use`");
			expect(sections.tool_guidance).toContain("`tools.browser_use`");
			expect(sections.tool_guidance).toContain("Prefer `tools.browser_use` over `tools.computer_use`");
			expect(sections.tool_guidance).toContain("Prefer web tools over `tools.browser_use`");
		});
	}

	const directWeb = (pi: ExtensionAPI) => {
		pi.registerTool({ name: "web_search", label: "web_search", description: "", exposure: "direct", parameters: Type.Object({}), execute: async () => ({ content: [], details: undefined }) });
	};
	await withTestSession([directWeb, codemodeOnly], async (session) => {
		await session.bindExtensions({});
		const result = await session.extensionRunner.emitBeforeAgentStart(
			{ messageType: "user", prompt: "hi" },
			{ cwd: process.cwd(), selectedTools: session.getActiveToolNames() },
		);
		expect(result.systemPromptOptions.sections.tool_guidance).not.toContain("Web tools (deferred, codemode)");
	});

	await withTestSession([gui], async (session) => {
		const result = await session.extensionRunner.emitBeforeAgentStart(
			{ messageType: "user", prompt: "hi" },
			{ cwd: process.cwd(), selectedTools: session.getActiveToolNames() },
		);
		expect(result.systemPromptOptions.sections.tool_guidance).toBeUndefined();
	});
});

test("connects the chat to the GUI servers by default, without subagent tools", async () => {
	setConfig({ gui: commands });
	let servers: ReturnType<ExtensionAPI["getMcpServers"]> = [];
	const inspect = (pi: ExtensionAPI) => {
		pi.on("before_agent_start", () => {
			servers = pi.getMcpServers();
		});
	};
	await withTestSession([gui, inspect], async (session) => {
		await session.bindExtensions({});
		const runner = session.extensionRunner;
		expect(runner.getToolDefinition("browser_use")).toBeUndefined();
		expect(runner.getToolDefinition("computer_use")).toBeUndefined();

		const result = await runner.emitBeforeAgentStart(
			{ messageType: "user", prompt: "hi" },
			{ cwd: process.cwd(), selectedTools: session.getActiveToolNames() },
		);
		expect(servers.map((server) => [server.name, server.config.exposure])).toEqual([["cua-driver", "codemode"], ["browse", "codemode"]]);
		const guidance = result.systemPromptOptions.sections.tool_guidance;
		expect(guidance).toContain("Prefer `tools.mcp__browse__*` over `tools.mcp__cua_driver__*`");
		expect(guidance).not.toContain("browser_use");
	});
});
