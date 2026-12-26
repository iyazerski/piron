import { tmpdir } from "node:os";
import * as path from "node:path";
import { fileURLToPath } from "node:url";
import { StringEnum } from "@earendil-works/pi-ai";
import { type BeforeAgentStartEvent, type ExtensionAPI, type ExtensionContext, getAgentDir } from "@earendil-works/pi-coding-agent";
import { Type } from "typebox";
import { resolveModel, runPi, THINKING_LEVELS } from "./lib/child-pi.ts";
import { GuiArtifacts } from "./lib/gui-artifacts.ts";

/**
 * Browser and computer use in one of two modes, set by PIRON_GUI_MODE:
 * - direct (default): the chat's pi connects to browse and cua-driver, and its own model drives them.
 * - subagent: child pi processes run them, so screenshots and DOM/a11y snapshots stay out of the main
 *   context. Codemode fits cua-driver there; browse is cheaper with direct tools.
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

const desktop = process.platform === "win32" ? "Windows" : "macOS";

interface Role {
	tool: string;
	label: string;
	server: string;
	command: string;
	description: string;
	prompt: string;
	/** Extra guidance for the main agent, given the name it reaches the role's tools by. */
	mainRule?: (name: string) => string;
	serverExposure: "codemode" | "direct";
}

const ROLES: Record<string, Role> = {
	computer: {
		tool: "computer_use",
		label: "Computer Use",
		server: "cua-driver",
		command: process.env.PIRON_CUA_DRIVER || "cua-driver",
		description: [
			`Delegate ${desktop} app, window, menu, and dialog tasks to a cua-driver subagent on the user's desktop.`,
			"Returns Status (done, failed, needs_input), Result, Evidence, and Notes; check Status and Evidence before relying on results. State persists between calls.",
		].join(" "),
		serverExposure: "codemode",
		// Main agents fell back to osascript, which hung on a macOS automation permission prompt.
		mainRule: (name) => desktop === "Windows"
			? `For Windows UI, prefer CLI/API/files; otherwise use ${name}.`
			: `For macOS UI, prefer CLI/API/files; otherwise use ${name}, not osascript/AppleScript/JXA (permission prompts can block).`,
		prompt: `Use cua-driver on the user's ${desktop} desktop: query windows narrowly, act by element token with run_steps, and verify at checkpoints. Call get_guide when unsure. Don't quit apps or close windows you didn't open.

${SAFETY}

${REPORT_FORMAT}`,
	},
	browser: {
		tool: "browser_use",
		label: "Browser Use",
		server: "browse",
		command: process.env.PIRON_BROWSE || "browse",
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
	pi.registerMcpServer(role.server, { command: role.command, args: ["mcp"], exposure: role.serverExposure });
	const namespace = serverNamespace(role.server);
	const prefix = toolPrefix(role.server);

	pi.on("before_agent_start", async (event) => {
		const { sections } = event.systemPromptOptions;
		sections.gui_subagent = role.serverExposure === "direct" ? role.prompt : `${role.prompt}

Call ${role.server} tools only in \`codemode\`: \`tools.${prefix}<name>(args)\`. Discover tools and parameters with \`await api("${namespace}")\`, \`await api("${prefix}<name>", ...)\`, or \`await api({ query, namespace: "${namespace}" })\`. Batch steps needing no intermediate inspection. Filter large results before returning them. View screenshots with \`image(result.content[i])\`.`;
		// Pi lists server instructions only for codemode and deferred servers, and the server may
		// still be connecting. It connects in well under a second, so wait for its tools.
		const deadline = Date.now() + SERVER_WAIT_MS;
		const find = () => pi.getAllTools().find((candidate) => candidate.name.startsWith(prefix));
		let tool = find();
		while (!tool && Date.now() < deadline) {
			await new Promise((resolve) => setTimeout(resolve, 100));
			tool = find();
		}
		const instructions = tool?.namespace?.instructions;
		if (instructions) {
			sections.server_instructions = `<server_instructions server="${role.server}">\n${instructions}\n</server_instructions>`;
		}
	});
}

function setUpDelegation(pi: ExtensionAPI, roles: Record<string, Role>, extensionPath: string): void {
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
				const prefix = toolPrefix(role.server);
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
					role.serverExposure === "codemode" ? `codemode,${prefix}*` : `${prefix}*`,
				];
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
		if (!pi.getActiveTools().includes("codemode")) return;
		const name = (role: Role) => `\`tools.${role.tool}\``;
		// Instructions shared across harnesses may name these MCP servers: route them to the subagents.
		const intro = `GUI automation (deferred, codemode): ${Object.values(roles).map((role) => `${name(role)} (${role.server})`).join(", ")}. Use these instead of their MCP servers.`;
		addGuidance(event, [intro, ...routingRules(pi, roles, name)]);
	});
}

/** Connect the chat's pi to the servers. Codemode exposure keeps their schemas out of its context. */
function setUpDirect(pi: ExtensionAPI, roles: Record<string, Role>): void {
	for (const role of Object.values(roles)) {
		pi.registerMcpServer(role.server, { command: role.command, args: ["mcp"], exposure: "codemode" });
	}

	// Pi activates codemode once a server connects, which can be after this event, so don't check for it.
	pi.on("before_agent_start", (event) => {
		const name = (role: Role) => `\`tools.${toolPrefix(role.server)}*\``;
		addGuidance(event, [
			`GUI automation (codemode): ${Object.values(roles).map((role) => `${name(role)} (${role.label})`).join(", ")}. View screenshots with \`image(result.content[i])\`, and return only what you need from large results.`,
			"In the user's browser and apps, never send messages, post, submit forms, buy, delete, or change settings or accounts unless the user explicitly asks for it. Ask the user when a login, 2FA, CAPTCHA, permission prompt, or an unclear choice blocks you.",
			...(roles.browser ? [`browse reads and writes files only in temp folders: copy uploads to ${tmpdir()} first and save outputs there, never in a repository.`] : []),
			...routingRules(pi, roles, name),
		]);
	});
}

function routingRules(pi: ExtensionAPI, roles: Record<string, Role>, name: (role: Role) => string): string[] {
	const { browser, computer } = roles;
	const active = pi.getActiveTools();
	const hasWebTools = pi.getAllTools().some((tool) =>
		(tool.name === "web_search" || tool.name === "fetch_content")
		&& (tool.exposure === "deferred" || tool.exposure === "codemode" || active.includes(tool.name)),
	);
	return [
		...(browser && computer ? [`Prefer ${name(browser)} over ${name(computer)} for Chrome web apps.`] : []),
		...Object.values(roles).flatMap((role) => (role.mainRule ? [role.mainRule(name(role))] : [])),
		...(browser && hasWebTools ? [`Prefer web tools over ${name(browser)} for pages that don't need interaction or login.`] : []),
	];
}

function addGuidance(event: BeforeAgentStartEvent, lines: string[]): void {
	const { sections } = event.systemPromptOptions;
	sections.tool_guidance = [sections.tool_guidance, ...lines.map((line) => `- ${line}`)].filter(Boolean).join("\n");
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
	if (Object.keys(roles).length === 0) return;
	if (process.env.PIRON_GUI_MODE === "subagent") setUpDelegation(pi, roles, fileURLToPath(import.meta.url));
	else setUpDirect(pi, roles);
}
