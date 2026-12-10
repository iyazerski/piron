import { accessSync, constants, statSync } from "node:fs";
import * as path from "node:path";
import { type ExtensionAPI, getAgentDir, getDocsPath } from "@earendil-works/pi-coding-agent";

/**
 * Trims pi's default prompt overhead (verbose docs and prescriptive file-tool rules), routes
 * multi-step work through codemode, and exposes deferred web tools.
 */

export interface CliTools {
	rg: boolean;
	fd: boolean;
	jq: boolean;
	git: boolean;
}

function searchDirs(): string[] {
	const binDir = path.join(getAgentDir(), "bin");
	const envPath = (process.env.PATH ?? "").split(path.delimiter).filter(Boolean);
	return envPath.includes(binDir) ? envPath : [binDir, ...envPath];
}

export function hasCommand(name: string, dirs: readonly string[] = searchDirs()): boolean {
	for (const dir of dirs) {
		const candidate = path.join(dir, name);
		try {
			if (!statSync(candidate).isFile()) continue;
			accessSync(candidate, constants.X_OK);
			return true;
		} catch {}
	}
	return false;
}

function detectCliTools(): CliTools {
	const dirs = searchDirs();
	return {
		rg: hasCommand("rg", dirs),
		fd: hasCommand("fd", dirs),
		jq: hasCommand("jq", dirs),
		git: hasCommand("git", dirs),
	};
}

function bashSnippet(tools: CliTools): string {
	const examples = [
		tools.rg ? "rg" : "grep",
		tools.fd ? "fd" : "find",
		...(tools.jq ? ["jq"] : []),
		...(tools.git ? ["git"] : []),
		"etc.",
	];
	return `Execute bash commands in the cwd, fresh each call (${examples.join(", ")})`;
}

const TOOL_ROUTING_LINES = [
	"Minimize tool turns and returned output.",
	"- Batch independent lookups, dependent steps, MCP/deferred/web calls, and edits with checks in `codemode`. Calls in one message run in parallel; chain dependent steps inside one script. Call `await api(...)` to inspect unfamiliar namespaces or tools before first use.",
	"- Bound returned results: slice large reads with `offset`/`limit` and filter/project in JS before returning (output over ~10k tokens loses its middle).",
	"- Waiting: keep short waits bounded in one command. Don't sleep across turns.",
];

const BACKGROUND = "- Long waits: use `background_job` for CI watches (`gh pr checks --watch`, `gh run watch`) or long detached work instead of blocking in Bash.";

// With `"toolExposure": "deferred"` and `"toolActivation": "none"` in web-search.json, pi-web-access
// hides its schemas (~1k tokens) from direct tools and codemode alike, so scripts need this pointer.
const WEB_TOOLS = ["web_search", "source_check", "fetch_content", "get_search_content"];

function webToolsBullet(registered: Set<string>): string | undefined {
	const available = WEB_TOOLS.filter((name) => registered.has(name));
	if (available.length === 0) return undefined;
	return `- Web tools (deferred, codemode): ${available.map((name) => `\`tools.${name}()\``).join(", ")} for web research, docs, URLs, GitHub repos, PDFs, and videos.`;
}

export default function (pi: ExtensionAPI) {
	// Snapshot installed CLIs once per session so the system prompt stays cache-stable.
	let cliTools: CliTools | undefined;
	pi.on("before_agent_start", (event) => {
		cliTools ??= detectCliTools();
		const options = event.systemPromptOptions;
		if (options.toolSnippets.bash) options.toolSnippets.bash = bashSnippet(cliTools);
		// Pi ignores an empty section override, so replace the ~320-token docs block with a pointer.
		if (!options.sections.docs) {
			options.sections.docs = `Pi harness docs: ${getDocsPath()} (read only when asked about pi itself).`;
		}
		// Drop prescriptive built-in file-tool rules; tool schemas already describe each tool.
		options.toolGuidelines.read = (options.toolGuidelines.read ?? []).filter(
			(rule) => !rule.startsWith("Use read to examine files"),
		);
		options.toolGuidelines.edit = (options.toolGuidelines.edit ?? []).filter(
			(rule) => !rule.startsWith("Use edit for targeted changes") && !rule.startsWith("Each edits[].oldText"),
		);
		options.toolGuidelines.write = (options.toolGuidelines.write ?? []).filter(
			(rule) => !rule.startsWith("Use write only for"),
		);
		const active = pi.getActiveTools();
		// The list routes work through codemode, so it only applies while codemode is available.
		if (!active.includes("codemode")) return;
		const web = webToolsBullet(
			new Set(pi.getAllTools().filter((tool) => tool.exposure === "deferred").map((tool) => tool.name)),
		);
		const lines = [...TOOL_ROUTING_LINES, ...(active.includes("background_job") ? [BACKGROUND] : []), ...(web ? [web] : [])];
		const existing = options.sections.tool_routing;
		options.sections.tool_routing = existing ? `${lines.join("\n")}\n${existing}` : lines.join("\n");
		options.toolGuidelines.codemode = (options.toolGuidelines.codemode ?? []).filter(
			(rule) => !rule.startsWith("Use codemode to batch"),
		);
	});
}
