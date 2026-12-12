import { expect, test } from "bun:test";
import { join, dirname } from "node:path";
import { mkdtemp, readFile, readdir, rm, stat, symlink, writeFile } from "node:fs/promises";
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { Type } from "typebox";
import gui from "../gui.ts";
import routing from "../routing.ts";
import { GuiArtifacts } from "../lib/gui-artifacts.ts";
import { withTestSession } from "./helpers.ts";

test("stages explicit GUI inputs privately, exports outputs, and cleans staging", async () => {
	const root = await mkdtemp(join("/tmp", "pi-gui-test-"));
	let exported: string | undefined;
	try {
		await writeFile(join(root, "upload.txt"), "upload");
		const artifacts = await GuiArtifacts.create(["upload.txt"], root, join(root, "bridge"));
		try {
			expect(await readFile(artifacts.inputs[0].staged, "utf8")).toBe("upload");
			expect((await stat(artifacts.directory)).mode & 0o777).toBe(0o700);
			expect((await stat(artifacts.inputs[0].staged)).mode & 0o777).toBe(0o600);
			const screenshot = join(artifacts.directory, "outputs", "price-$$.png");
			await writeFile(screenshot, "image");
			const report = await artifacts.exportReport("Status: done\nEvidence: " + screenshot);
			exported = report.split("Artifacts:\n")[1].trim();
			expect(exported.startsWith(join("/tmp", "pi-gui-"))).toBe(true);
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
	await withTestSession([gui], async (session) => {
		const runner = session.extensionRunner;
		const browser = runner.getToolDefinition("browser_use");
		if (!browser) throw new Error("Browser tool not registered");
		await expect(browser.execute("call", { task: "Read the page", model: "missing/gui" }, undefined, undefined, runner.createToolContext("call", undefined))).rejects.toThrow("unavailable");
	});
});

test("exposes GUI subagents as deferred tools and merges GUI and web routing into tool_routing", async () => {
	const stubTools = (pi: ExtensionAPI) => {
		pi.registerTool({ name: "codemode", label: "codemode", description: "", parameters: Type.Object({}), execute: async () => ({ content: [], details: undefined }) });
		pi.registerTool({ name: "web_search", label: "web_search", description: "", exposure: "deferred", parameters: Type.Object({}), execute: async () => ({ content: [], details: undefined }) });
	};
	for (const order of [[stubTools, routing, gui], [stubTools, gui, routing]]) {
		await withTestSession(order, async (session) => {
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
					toolGuidelines: {
						read: ["Use read to examine files instead of cat or sed."],
						edit: ["Use edit for targeted changes. Batch changes to one file in a single call.", "Each edits[].oldText must match uniquely.", "Keep oldText exact."],
						write: ["Use write only for new files or complete rewrites."],
						codemode: ["Use codemode to batch independent tool calls."],
					},
				},
			);
			const sections = result.systemPromptOptions.sections;
			expect(sections.web_tools).toBeUndefined();
			expect(sections.gui_subagents).toBeUndefined();
			expect(sections.tool_routing).toMatch(/^Minimize tool turns and returned output\./);
			expect(sections.tool_routing).toContain("`tools.web_search()`");
			expect(sections.tool_routing).toContain("`tools.computer_use`");
			expect(sections.tool_routing).toContain("`tools.browser_use`");
			expect(sections.tool_routing).toContain("Prefer `tools.browser_use` over `tools.computer_use`");
			expect(sections.tool_routing).toContain("Prefer web tools over `tools.browser_use`");
			expect(result.systemPromptOptions.toolGuidelines.read).toEqual([]);
			expect(result.systemPromptOptions.toolGuidelines.edit).toEqual(["Keep oldText exact."]);
			expect(result.systemPromptOptions.toolGuidelines.write).toEqual([]);
			expect(result.systemPromptOptions.toolGuidelines.codemode).toEqual([]);
		});
	}

	const directWeb = (pi: ExtensionAPI) => {
		pi.registerTool({ name: "codemode", label: "codemode", description: "", parameters: Type.Object({}), execute: async () => ({ content: [], details: undefined }) });
		pi.registerTool({ name: "web_search", label: "web_search", description: "", exposure: "direct", parameters: Type.Object({}), execute: async () => ({ content: [], details: undefined }) });
	};
	await withTestSession([directWeb, routing], async (session) => {
		const result = await session.extensionRunner.emitBeforeAgentStart(
			{ messageType: "user", prompt: "hi" },
			{ cwd: process.cwd(), selectedTools: session.getActiveToolNames() },
		);
		expect(result.systemPromptOptions.sections.tool_routing).not.toContain("Web tools (deferred, codemode)");
	});

	await withTestSession([gui], async (session) => {
		const result = await session.extensionRunner.emitBeforeAgentStart(
			{ messageType: "user", prompt: "hi" },
			{ cwd: process.cwd(), selectedTools: session.getActiveToolNames() },
		);
		expect(result.systemPromptOptions.sections.tool_routing).toBeUndefined();
	});
});
