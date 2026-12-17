import { accessSync, constants, statSync } from "node:fs";
import * as path from "node:path";
import { type ExtensionAPI, getAgentDir, getDocsPath } from "@earendil-works/pi-coding-agent";
import { PROGRESS_FRAMES } from "./tool-results.ts";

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

function shellExamples(): string {
	const dirs = searchDirs();
	return [
		hasCommand("rg", dirs) ? "rg" : "grep",
		hasCommand("fd", dirs) ? "fd" : "find",
		...(hasCommand("jq", dirs) ? ["jq"] : []),
		...(hasCommand("git", dirs) ? ["git"] : []),
	].join(", ");
}

// Hoisted in pi's async function body, so the helper can follow the script.
const SHELL_HELPER = String.raw`async function sh(command, timeout) {
	const result = await globalThis.tools.bash({ command, timeout });
	let output = result.output.replace(${PROGRESS_FRAMES}, "$1");
	if (result.full_output_path) output += "\n[Full output: " + result.full_output_path + "]";
	if (result.full_output_error) output += "\n[Could not save full output: " + result.full_output_error + "]";
	if (result.exit_code !== 0) {
		throw Object.assign(new Error("Bash exited with code " + result.exit_code + "\n" + output), result);
	}
	return output;
}`;

function withShell(code: string): string {
	// Keep pi's options first. A block lets local bindings shadow sh without a long prefix shifting error columns.
	const header = code.match(/^[^\S\n]*\/\/ @options:[^\n]*(?:\n|$)/)?.[0] ?? "";
	const body = code.slice(header.length);
	return body.trim() ? `${header}{${body}\n}\n${SHELL_HELPER}` : code;
}

const TOOL_ROUTING_LINES = [
	"- Calls in one message run in parallel. Batch lookups and chain dependent steps in `codemode`. Inspect unfamiliar tools with `await api(...)`.",
	"- Filter before returning results. Output over ~10k tokens loses its middle.",
];

const BACKGROUND = "- Use `background_job` for CI watches and long waits. Don't sleep across turns.";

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
	let examples: string | undefined;
	let routeShell = false;

	// Hide only the model-facing declaration. Deactivating Bash would also remove tools.bash().
	pi.on("context_with_system", ({ messages }) => {
		if (!routeShell) return;
		for (const message of messages) {
			if (message.role !== "system") continue;
			if (message.toolsAdded) message.toolsAdded = message.toolsAdded.filter((tool) => tool.name !== "bash");
			if (message.toolsRemoved) message.toolsRemoved = message.toolsRemoved.filter((tool) => tool.name !== "bash");
			const sections = message.sections;
			if (sections?.rules) sections.rules = sections.rules.replace(/^- Use bash(?: or PowerShell)? for file operations .*\n/m, "");
			if (sections?.skills) sections.skills = sections.skills.replace("Use bash to load a skill's file", "Load a skill's file via codemode");
			// In codemode-only mode pi also inlines the full Bash schema among the other tools.
			if (sections?.codemode) sections.codemode = sections.codemode.replace(/\n### `bash`\n[\s\S]*?\n```\n/, "");
		}
	});
	pi.on("tool_call", (event) => {
		if (routeShell && event.toolName === "codemode" && typeof event.input.code === "string") {
			event.input.code = withShell(event.input.code);
		}
	});
	pi.on("before_agent_start", (event) => {
		const options = event.systemPromptOptions;
		const active = pi.getActiveTools();
		const tools = pi.getAllTools();
		// Third-party replacements can have different runtimes or result schemas.
		routeShell = ["bash", "codemode"].every((name) => active.includes(name)
			&& tools.some((tool) => tool.name === name && tool.sourceInfo.source === "builtin"));
		examples ??= shellExamples();
		// Deleting the snippet lets pi restore its default on the next model call.
		if (routeShell) options.toolSnippets.bash = "";
		else if (options.toolSnippets.bash) options.toolSnippets.bash = `Execute bash commands in the cwd, fresh each call (${examples}, etc.)`;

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
		if (!active.includes("codemode")) return;
		const lines = ["Minimize tool turns and returned output."];
		if (routeShell) {
			if (["read", "edit", "write"].every((name) => active.includes(name))) {
				lines.push("- Prefer `read`, `edit` and `write` over shell commands for reading and changing files.");
			}
			lines.push(`- Run commands in \`codemode\`: \`return await sh("pwd")\`. \`sh(command, timeoutSeconds?)\` runs fresh Bash (${examples}), returns text and throws on nonzero exit (\`error.exit_code\`, \`error.output\`).`);
		}
		lines.push(...TOOL_ROUTING_LINES);
		if (active.includes("background_job")) lines.push(BACKGROUND);
		const web = webToolsBullet(new Set(tools.filter((tool) => tool.exposure === "deferred").map((tool) => tool.name)));
		if (web) lines.push(web);
		if (options.sections.tool_routing) lines.push(options.sections.tool_routing);
		options.sections.tool_routing = lines.join("\n");
		options.toolGuidelines.codemode = (options.toolGuidelines.codemode ?? []).filter(
			(rule) => !rule.startsWith("Use codemode to batch"),
		);
	});
}
