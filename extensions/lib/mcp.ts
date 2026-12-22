import { existsSync, readFileSync, realpathSync, renameSync, statSync, unlinkSync, writeFileSync } from "node:fs";
import { randomBytes } from "node:crypto";
import { dirname, join } from "node:path";
import {
	createMcpExtension,
	type ExtensionAPI,
	type ExtensionCommandContext,
	type LoadedMcpConfig,
	type McpServerConfig,
	type McpServerEntry,
	type RegisteredCommand,
	type ToolDefinition,
} from "@earendil-works/pi-coding-agent";

function isRecord(value: unknown): value is Record<string, unknown> {
	return typeof value === "object" && value !== null && !Array.isArray(value);
}

function stripBom(text: string): string {
	return text.charCodeAt(0) === 0xfeff ? text.slice(1) : text;
}

function readGlobalConfig(agentDir: string): { path: string; text: string; parsed: Record<string, unknown>; servers: Record<string, unknown> } {
	const path = join(agentDir, "mcp.json");
	if (!existsSync(path)) throw new Error(`${path} does not exist`);
	const text = stripBom(readFileSync(path, "utf8"));
	let parsed: unknown;
	try {
		parsed = JSON.parse(text);
	} catch (e) {
		throw new Error(`${path}: ${e instanceof Error ? e.message : String(e)}`);
	}
	if (!isRecord(parsed) || (parsed.mcpServers !== undefined && !isRecord(parsed.mcpServers))) {
		throw new Error(`${path}: expected an object with an "mcpServers" object`);
	}
	const servers = isRecord(parsed.mcpServers) ? parsed.mcpServers : {};
	return { path, text, parsed, servers };
}

function usesOAuth(config: Record<string, unknown>): boolean {
	if (typeof config.url !== "string" || config.auth !== undefined) return false;
	const headers = isRecord(config.headers) ? config.headers : {};
	return !Object.keys(headers).some(header => header.toLowerCase() === "authorization");
}

/** Mirrors pi's `updateMcpServerConfig`: preserves formatting and deletes `enabled` when re-enabling. */
export function setMcpEnabled(agentDir: string, name: string, enabled: boolean): void {
	const { path, text, parsed, servers } = readGlobalConfig(agentDir);
	const server = servers[name];
	if (!isRecord(server)) throw new Error(`${path} does not define MCP server "${name}"`);
	if (enabled) delete server.enabled;
	else server.enabled = false;
	const indent = (/^([ \t]+)\S/m.exec(text)?.[1]) || "  ";
	const next = `${JSON.stringify(parsed, null, indent)}\n`;
	// Replace the file a link points to, so mcp.json can stay a link.
	const target = realpathSync(path);
	const tmp = join(dirname(target), `.mcp.json.${process.pid}.${randomBytes(6).toString("hex")}.tmp`);
	try {
		writeFileSync(tmp, next, { mode: statSync(target).mode & 0o777 });
		renameSync(tmp, target);
	} catch (e) {
		try {
			unlinkSync(tmp);
		} catch {}
		throw e;
	}
}

/**
 * When `reauth` is true, clear stored credentials and probe unauthenticated first so pi captures a
 * fresh `WWW-Authenticate` challenge instead of reusing a stored refresh token.
 */
export async function signInMcp(
	ctx: ExtensionCommandContext,
	agentDir: string,
	name: string,
	reauth = false,
): Promise<void> {
	const { path, servers } = readGlobalConfig(agentDir);
	const raw = servers[name];
	if (!isRecord(raw)) throw new Error(`No MCP server named "${name}" in ${path}`);
	if (raw.enabled === false) throw new Error(`MCP server "${name}" is disabled`);
	if (isRecord(raw.auth) && typeof raw.auth.provider === "string") {
		throw new Error(`MCP server "${name}" uses provider "${raw.auth.provider}". Sign in under Accounts instead.`);
	}
	if (!usesOAuth(raw)) {
		throw new Error(`MCP server "${name}" does not use OAuth.`);
	}

	const entry: McpServerEntry = {
		name,
		config: raw as unknown as McpServerConfig,
		source: path,
		scope: "global",
	};
	const loaded: LoadedMcpConfig = { servers: [entry], errors: [] };

	const handlers = new Map<string, Array<(event: unknown, ctx: unknown) => unknown>>();
	let mcpCommand: Omit<RegisteredCommand, "name"> | undefined;
	const tools = new Map<string, ToolDefinition>();
	// Keeps pi's ensureDiscoveryActive quiet about codemode/tool_search during this isolated sign-in.
	const codemodeStub = { name: "codemode", reachesTools: () => "all" } as unknown as ToolDefinition;
	tools.set("codemode", codemodeStub);
	let activeTools = ["codemode"];

	const fakePi = {
		on(event: string, handler: (event: unknown, ctx: unknown) => unknown) {
			const list = handlers.get(event) ?? [];
			list.push(handler);
			handlers.set(event, list);
		},
		registerCommand(cmd: string, options: Omit<RegisteredCommand, "name">) {
			if (cmd === "mcp") mcpCommand = options;
		},
		getMcpServers: () => [],
		registerPendingNamespace(_namespace: unknown, ready: Promise<unknown>) {
			// No scripts wait for tools during sign-in. The MCP command reports connection errors.
			void ready.catch(() => undefined);
		},
		registerTool(def: ToolDefinition) {
			tools.set(def.name, def);
		},
		registerToolRenderer() {},
		getAllTools: () => [...tools.values()],
		getActiveTools: () => [...activeTools],
		setActiveTools(names: string[]) {
			activeTools = [...names];
		},
	} as unknown as ExtensionAPI;

	createMcpExtension({
		loadConfig: () => loaded,
		openUrl: url => {
			ctx.ui.notify(JSON.stringify({ pironSignIn: { event: { type: "auth_url", url } } }), "info");
		},
	})(fakePi);

	type Notice = { message: string; type?: string };
	let lastNotice: Notice | undefined;
	const mcpCtx = {
		cwd: ctx.cwd,
		hasUI: true,
		mode: "rpc",
		modelRegistry: ctx.modelRegistry,
		ui: {
			notify(message: string, type?: string) {
				lastNotice = { message, type };
			},
			async input(_title: string, placeholder?: string, options?: { signal?: AbortSignal }) {
				const ask = JSON.stringify({
					pironSignIn: {
						prompt: { type: "manual_code", message: "Paste the redirect URL from your browser" },
					},
				});
				const value = await ctx.ui.input(ask, placeholder, options);
				if (value === undefined && options?.signal?.aborted) {
					ctx.ui.notify(JSON.stringify({ pironSignIn: { ended: true } }), "info");
				}
				return value;
			},
			select: ctx.ui.select.bind(ctx.ui),
		},
	} as unknown as ExtensionCommandContext;

	const emit = async (event: string) => {
		for (const handler of handlers.get(event) ?? []) {
			await handler({ type: event }, mcpCtx);
		}
	};
	const runMcp = async (args: string): Promise<Notice | undefined> => {
		if (!mcpCommand) throw new Error("pi's MCP extension did not register /mcp");
		lastNotice = undefined;
		await mcpCommand.handler(args, mcpCtx);
		return lastNotice;
	};

	try {
		await emit("session_start");
		if (reauth) {
			await runMcp(`logout ${name}`);
			// Probe unauthenticated so the server's 401 challenge populates resource metadata and scope.
			await runMcp(`reconnect ${name}`);
		}
		const notice = await runMcp(`login ${name}`);
		if (notice?.type === "error") throw new Error(notice.message);
		if (notice?.message === "Sign-in cancelled.") throw new Error("Sign-in cancelled");
	} finally {
		await emit("session_shutdown");
	}
}
