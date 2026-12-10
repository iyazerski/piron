import * as path from "node:path";
import { fileURLToPath } from "node:url";
import { StringEnum } from "@earendil-works/pi-ai";
import { type ExtensionAPI, type ExtensionContext, getAgentDir } from "@earendil-works/pi-coding-agent";
import { Type } from "typebox";
import { resolveModel, runPi, THINKING_LEVELS } from "./lib/child-pi.ts";
import { GuiArtifacts } from "./lib/gui-artifacts.ts";

/**
 * Isolate cua-driver and browse in child pi processes so screenshots and DOM/a11y snapshots stay
 * out of the main context. Keep both servers out of mcp.json so the main agent never connects to
 * them directly. Codemode fits cua-driver (62 tool schemas); browse is cheaper with direct tools.
 */

const ROLE_ENV = "PI_GUI_SUBAGENT";
const MODEL = process.env.PIRON_GUI_MODEL || undefined;
const THINKING = THINKING_LEVELS.find((level) => level === process.env.PIRON_GUI_THINKING) ?? "medium";
const TIMEOUT_MS = 20 * 60_000;
const SESSION_DIR = path.join(getAgentDir(), "gui-subagent-sessions");
const SERVER_WAIT_MS = 15_000;

const REPORT_FORMAT = `The caller sees only your final message. Return a short report:

Status: done | failed | needs_input
Result: findings or actions, with exact values.
Evidence: supporting URLs, visible text, or file paths.
Notes: side effects, blockers, or other essential caveats.`;

const SAFETY = `Never send messages, post, submit forms, buy, delete, or change settings or accounts unless the task explicitly asks for it. Stop and report \`needs_input\` when a login, 2FA, CAPTCHA, permission prompt, or an unclear choice blocks you. Don't guess.`;

interface Role {
	tool: string;
	label: string;
	server: string;
	serverConfig: { command: string; args: string[] };
	description: string;
	prompt: string;
	mainRule?: string;
	serverExposure: "codemode" | "direct";
}

const ROLES: Record<string, Role> = {
	computer: {
		tool: "computer_use",
		label: "Computer Use",
		server: "cua-driver",
		serverConfig: { command: "cua-driver", args: ["mcp"] },
		description: [
			"Delegate macOS app, window, menu, and dialog tasks to a cua-driver subagent on the user's desktop.",
			"Returns Status (done, failed, needs_input), Result, Evidence, and Notes; check Status and Evidence before relying on results. State persists between calls.",
		].join(" "),
		serverExposure: "codemode",
		// Main agents fell back to osascript, which hung on a macOS automation permission prompt.
		mainRule:
			"For macOS UI, prefer CLI/API/files; otherwise use `tools.computer_use`, not osascript/AppleScript/JXA (permission prompts can block).",
		prompt: `Use cua-driver on the user's macOS desktop: query windows narrowly, act by element token with run_steps, and verify at checkpoints. Call get_guide when unsure. Don't quit apps or close windows you didn't open.

${SAFETY}

${REPORT_FORMAT}`,
	},
	browser: {
		tool: "browser_use",
		label: "Browser Use",
		server: "browse",
		serverConfig: { command: "browse", args: ["mcp"] },
		description: [
			"Delegate interactive Chrome tasks, including forms, console/network inspection, and debugging, to a browse subagent in the user's running Chrome.",
			"Returns Status (done, failed, needs_input), Result, Evidence, and Notes; check Status and Evidence before relying on results. State persists between calls.",
			"Request screenshots for visual proof.",
		].join(" "),
		serverExposure: "direct",
		prompt: `Use browse in the user's running Chrome:
- Work only in tabs you open, and pass the tab id from each execute result to the next call. Close your tabs when done unless asked to keep them.
- Batch dependent steps in one execute script (wait for target elements or text after navigating or clicking instead of calling snapshot() in a separate turn) and return only what you need.
- Read pages with snapshot(). Take screenshots only for layout checks or requested visual proof.
- Don't call handoff(): report needs_input instead.
- If no browser is connected, report failed with the nextStep from status.

${SAFETY}

${REPORT_FORMAT}`,
	},
};

const params = Type.Object({
	task: Type.String({
		description: "Self-contained task: the goal, the app or URL, input values, and what to report back.",
	}),
	files: Type.Optional(Type.Array(Type.String(), { description: "Local files to upload or open; staged privately for the child. Outputs are exported to temporary paths in the result; never stage GUI artifacts in a repository." })),
	model: Type.Optional(Type.String({ description: "Per-call provider/model override. Use this instead of shell wrappers; change providers only when asked. No automatic fallback." })),
	thinking: Type.Optional(StringEnum(THINKING_LEVELS, { description: "Per-call reasoning level." })),
});

function serverNamespace(server: string): string {
	return `mcp__${server.replace(/-/g, "_")}`;
}

function toolPrefix(server: string): string {
	return `${serverNamespace(server)}__`;
}

function guiModel(ctx: ExtensionContext, requested: string): string {
	const model = resolveModel(ctx, requested);
	if (!model) throw new Error(`GUI model ${requested} is unavailable. Pick an available model in Piron's settings or pass the model argument.`);
	if (!model.images) throw new Error(`GUI model ${requested} does not support images`);
	return model.id;
}

function setUpSubagent(pi: ExtensionAPI, role: Role): void {
	pi.registerMcpServer(role.server, { ...role.serverConfig, exposure: role.serverExposure });
	const namespace = serverNamespace(role.server);
	const prefix = toolPrefix(role.server);

	pi.on("before_agent_start", async (event) => {
		const { sections } = event.systemPromptOptions;
		sections.gui_subagent = role.serverExposure === "direct" ? role.prompt : `${role.prompt}

Call ${role.server} tools only in \`codemode\`: \`tools.${prefix}<name>(args)\`. Discover tools and parameters with \`await api("${namespace}")\`, \`await api("${prefix}<name>", ...)\`, or \`await api({ query, namespace: "${namespace}" })\`. Batch steps needing no intermediate inspection. Filter large results before returning them. View screenshots with \`image(result.content[i])\`.`;
		// Pi lists server instructions only for codemode and deferred servers, and the server may
		// still be connecting. It connects in well under a second, so wait for its tools.
		const deadline = Date.now() + SERVER_WAIT_MS;
		let tool = pi.getAllTools().find((candidate) => candidate.name.startsWith(prefix));
		while (!tool && Date.now() < deadline) {
			await new Promise((resolve) => setTimeout(resolve, 100));
			tool = pi.getAllTools().find((candidate) => candidate.name.startsWith(prefix));
		}
		const instructions = tool?.namespace?.instructions;
		if (instructions) {
			sections.server_instructions = `<server_instructions server="${role.server}">\n${instructions}\n</server_instructions>`;
		}
	});
}

function setUpMain(pi: ExtensionAPI, roles: Record<string, Role>, extensionPath: string): void {
	for (const [roleName, role] of Object.entries(roles)) {
		pi.registerTool({
			name: role.tool,
			label: role.label,
			description: role.description,
			parameters: params,
			exposure: "deferred",
			// Calls of one tool share a child session, so they can't run in parallel.
			executionMode: "sequential",

			async execute(_toolCallId, { task, files, model: requestedModel, thinking }, signal, onUpdate, ctx) {
				const sessionId = `${ctx.sessionManager.getSessionId()}-${roleName}`;
				const requested = requestedModel ?? MODEL;
				const model = requested ? guiModel(ctx, requested) : undefined;
				const level = THINKING_LEVELS.find((candidate) => candidate === thinking) ?? THINKING;
				const args = [
					"--session-dir",
					SESSION_DIR,
					"--session-id",
					sessionId,
					...(model ? ["--model", model] : []),
					"--thinking",
					level,
					"--no-extensions",
					"-e",
					"builtin:mcp",
					...(role.serverExposure === "codemode" ? ["-e", "builtin:codemode"] : []),
					"-e",
					extensionPath,
					"--no-skills",
					"--no-prompt-templates",
					// AGENTS.md is about coding: the role prompt carries the rules that apply here.
					"--no-context-files",
					// Declares only codemode or the server's tools, and scripts reach only this role's MCP server.
					"--tools",
					role.serverExposure === "codemode" ? `codemode,${toolPrefix(role.server)}*` : `${toolPrefix(role.server)}*`,
				];
				const prefix = toolPrefix(role.server);
				let steps = 0;
				onUpdate?.({ content: [{ type: "text", text: "starting…" }], details: undefined });

				const artifacts = await GuiArtifacts.create(files ?? [], ctx.cwd);
				try {
					const result = await runPi({
						name: role.tool,
						args,
						input: `${artifacts.instructions()}\n\nTask:\n${task}`,
						cwd: ctx.cwd,
						env: { ...process.env, [ROLE_ENV]: roleName },
						signal,
						timeoutMs: TIMEOUT_MS,
						onToolStart: (tool) => {
							steps += 1;
							const name = tool.startsWith(prefix) ? tool.slice(prefix.length) : tool;
							onUpdate?.({ content: [{ type: "text", text: `${steps} steps, last: ${name}` }], details: undefined });
						},
					});
					let { text, failed } = result;
					try {
						text = await artifacts.exportReport(text);
					} catch (error) {
						failed = true;
						text = `Status: failed\nResult: GUI artifact export failed.\nNotes: ${String(error)}\n\nSubagent report:\n${text}`;
					}
					return {
						content: [{ type: "text", text }],
						details: undefined,
						usage: result.usage,
						isError: failed,
					};
				} finally {
					await artifacts.dispose();
				}
			},
		});
	}

	pi.on("before_agent_start", (event) => {
		const active = pi.getActiveTools();
		if (!active.includes("codemode")) return;
		const tools = Object.values(roles);
		if (tools.length === 0) return;
		const hasBrowser = tools.some((role) => role.tool === "browser_use");
		const preferBrowser = hasBrowser && tools.some((role) => role.tool === "computer_use");
		const hasWebTools = pi.getAllTools().some((tool) =>
			(tool.name === "web_search" || tool.name === "fetch_content")
			&& (tool.exposure === "deferred" || tool.exposure === "codemode" || active.includes(tool.name)),
		);
		// Instructions shared across harnesses may name these MCP servers: route them to the subagents.
		const lines = [
			`GUI automation (deferred, codemode): ${tools.map((role) => `\`tools.${role.tool}\` (${role.server})`).join(", ")}. Use these instead of their MCP servers.`,
			...(preferBrowser ? ["Prefer `tools.browser_use` over `tools.computer_use` for Chrome web apps."] : []),
			...tools.flatMap((role) => (role.mainRule ? [role.mainRule] : [])),
			...(hasBrowser && hasWebTools ? ["Prefer web tools over `tools.browser_use` for pages that don't need interaction or login."] : []),
		].map((line) => `- ${line}`);
		const existing = event.systemPromptOptions.sections.tool_routing;
		event.systemPromptOptions.sections.tool_routing = existing ? `${existing}\n${lines.join("\n")}` : lines.join("\n");
	});
}

export default function (pi: ExtensionAPI) {
	const roleName = process.env[ROLE_ENV];
	if (roleName) {
		const role = ROLES[roleName];
		if (!role) throw new Error(`Unknown ${ROLE_ENV}: ${roleName}`);
		setUpSubagent(pi, role);
		return;
	}
	const enabled = process.env.PIRON_GUI_TOOLS?.split(",");
	const roles = Object.fromEntries(Object.entries(ROLES).filter(([name]) => !enabled || enabled.includes(name)));
	setUpMain(pi, roles, fileURLToPath(import.meta.url));
}
