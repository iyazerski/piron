import { expect, test } from "bun:test";
import { lstat, mkdtemp, readdir, readFile, rename, rm, stat, symlink, writeFile } from "node:fs/promises";
import { join } from "node:path";
import type { ExtensionCommandContext } from "@earendil-works/pi-coding-agent";
import { setMcpEnabled, signInMcp } from "../lib/mcp.ts";

test("toggles enabled in mcp.json while preserving private permissions, formatting and unrelated entries", async () => {
	const dir = await mkdtemp(join("/tmp", "pi-mcp-test-"));
	try {
		const path = join(dir, "mcp.json");
		const original =
			'{\n\t"autoEnableCodemode": true,\n\t"mcpServers": {\n\t\t"sentry": {\n\t\t\t"url": "https://mcp.sentry.dev/mcp"\n\t\t},\n\t\t"local": {\n\t\t\t"command": "echo",\n\t\t\t"args": ["hi"]\n\t\t}\n\t}\n}\n';
		await writeFile(path, original, { mode: 0o600 });

		setMcpEnabled(dir, "sentry", false);
		expect((await stat(path)).mode & 0o777).toBe(0o600);
		const disabledText = await readFile(path, "utf8");
		expect(disabledText).toContain('\t"mcpServers"');
		expect(JSON.parse(disabledText)).toEqual({
			autoEnableCodemode: true,
			mcpServers: {
				sentry: { url: "https://mcp.sentry.dev/mcp", enabled: false },
				local: { command: "echo", args: ["hi"] },
			},
		});

		setMcpEnabled(dir, "sentry", true);
		expect(await readdir(dir)).toEqual(["mcp.json"]);
		expect(JSON.parse(await readFile(path, "utf8"))).toEqual({
			autoEnableCodemode: true,
			mcpServers: {
				sentry: { url: "https://mcp.sentry.dev/mcp" },
				local: { command: "echo", args: ["hi"] },
			},
		});

		const shared = join(dir, "shared.json");
		await rename(path, shared);
		await symlink(shared, path);
		setMcpEnabled(dir, "local", false);
		expect((await lstat(path)).isSymbolicLink()).toBe(true);
		expect(JSON.parse(await readFile(shared, "utf8")).mcpServers.local.enabled).toBe(false);

		expect(() => setMcpEnabled(dir, "missing", false)).toThrow(/does not define/);

		await writeFile(path, "{ broken");
		expect(() => setMcpEnabled(dir, "sentry", false)).toThrow();
		expect(await readFile(path, "utf8")).toBe("{ broken");
	} finally {
		await rm(dir, { recursive: true, force: true });
	}
});

const ctx = { cwd: "/", ui: { notify() {}, input: async () => undefined, select: async () => undefined } } as unknown as ExtensionCommandContext;

test.each([
	{ exposure: undefined, reauth: false },
	{ exposure: "deferred", reauth: true },
])("signInMcp reaches OAuth client registration with pending tools (%o)", async ({ exposure, reauth }) => {
	const dir = await mkdtemp(join("/tmp", "pi-mcp-signin-test-"));
	const prevAgentDir = process.env.PI_CODING_AGENT_DIR;
	const server = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: () => new Response("Registration denied", { status: 403 }) });
	try {
		process.env.PI_CODING_AGENT_DIR = dir;
		const mcpServers = { sample: { url: server.url.href, exposure } };
		await writeFile(join(dir, "mcp.json"), JSON.stringify({ mcpServers }));
		await expect(signInMcp(ctx, dir, "sample", reauth)).rejects.toThrow("Registration denied");
	} finally {
		if (prevAgentDir === undefined) delete process.env.PI_CODING_AGENT_DIR;
		else process.env.PI_CODING_AGENT_DIR = prevAgentDir;
		await server.stop(true);
		await rm(dir, { recursive: true, force: true });
	}
});

test("signInMcp rejects disabled, stdio, static-header, and provider-auth servers", async () => {
	const dir = await mkdtemp(join("/tmp", "pi-mcp-signin-test-"));
	try {
		await writeFile(
			join(dir, "mcp.json"),
			JSON.stringify({
				mcpServers: {
					stdio: { command: "echo" },
					bearer: { url: "https://example.com/mcp", headers: { Authorization: "Bearer tok" } },
					provider: { url: "https://example.com/mcp", auth: { provider: "radius" } },
					off: { url: "https://example.com/mcp", enabled: false },
				},
			}),
		);
		await expect(signInMcp(ctx, dir, "missing")).rejects.toThrow(/No MCP server/);
		await expect(signInMcp(ctx, dir, "off")).rejects.toThrow(/disabled/);
		await expect(signInMcp(ctx, dir, "stdio")).rejects.toThrow(/does not use OAuth/);
		await expect(signInMcp(ctx, dir, "bearer")).rejects.toThrow(/does not use OAuth/);
		await expect(signInMcp(ctx, dir, "provider")).rejects.toThrow(/Accounts/);
	} finally {
		await rm(dir, { recursive: true, force: true });
	}
});
