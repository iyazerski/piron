import { accessSync, constants, statSync } from "node:fs";
import * as path from "node:path";
import { type ExtensionAPI, getAgentDir, getDocsPath } from "@earendil-works/pi-coding-agent";
import { withHelpers } from "./script.ts";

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

// With `"toolExposure": "deferred"` and `"toolActivation": "none"` in web-search.json, pi-web-access
// hides its schemas (~1k tokens) from direct tools and codemode alike, so scripts need this pointer.
const WEB_TOOLS = ["web_search", "source_check", "fetch_content", "get_search_content"];

function webToolsBullet(registered: Set<string>): string | undefined {
	const available = WEB_TOOLS.filter((name) => registered.has(name));
	if (available.length === 0) return undefined;
	return `- Web tools (deferred, codemode): ${available.map((name) => `\`tools.${name}()\``).join(", ")} for web research, docs, URLs, GitHub repos, PDFs, and videos.`;
}

export default function codemodeOnly(pi: ExtensionAPI) {
	let native = false;
	let shell = false;
	let examples: string | undefined;

	pi.on("session_start", () => {
		// Respect unavailable or third-party runtimes. Never change pi's global or project settings.
		native = pi.getAllTools().some((tool) => tool.name === "codemode" && tool.sourceInfo.source === "builtin");
		if (!native) return;
		const active = pi.getActiveTools();
		if (!active.includes("codemode")) pi.setActiveTools([...active, "codemode"]);
	});

	// Filter the whole declaration history, including updates from tools registered mid-turn.
	// Deactivating them would remove them from scripts and resumed sessions too.
	pi.on("context_with_system", ({ messages }) => {
		if (!native || !pi.getActiveTools().includes("codemode")) return;
		for (const message of messages) {
			if (message.role !== "system") continue;
			if (message.toolsAdded) message.toolsAdded = message.toolsAdded.filter((tool) => tool.name === "codemode");
			if (message.toolsRemoved) message.toolsRemoved = message.toolsRemoved.filter((tool) => tool.name === "codemode");
			const sections = message.sections;
			if (shell && sections?.codemode) sections.codemode = sections.codemode.replace(/\n### `bash`\n[\s\S]*?\n```\n/, "");
			if (sections?.rules) sections.rules = sections.rules.replace(/^- Use bash(?: or PowerShell)? for file operations .*\n/m, "");
			if (sections?.skills) sections.skills = sections.skills.replace(/Use (?:bash|the read tool) to load a skill's file/, "Load a skill's file via codemode");
		}
	});

	pi.on("tool_call", (event) => {
		if (native && event.toolName === "codemode" && typeof event.input.code === "string") {
			event.input.code = withHelpers(event.input.code, shell);
		}
	});

	pi.on("before_agent_start", ({ systemPromptOptions: options }) => {
		options.sections.docs ||= `Pi harness docs: ${getDocsPath()} (read only when asked about pi itself).`;
		const active = pi.getActiveTools();
		if (!native || !active.includes("codemode")) return;

		// Keep custom guidelines. Empty snippets prevent pi from restoring direct tool listings.
		for (const name of active) {
			if (name !== "codemode") options.toolSnippets[name] = "";
		}
		options.toolGuidelines.codemode = (options.toolGuidelines.codemode ?? []).filter(
			(rule) => !rule.startsWith("Use codemode to batch"),
		);

		const tools = pi.getAllTools();
		shell = active.includes("bash") && tools.some((tool) => tool.name === "bash" && tool.sourceInfo.source === "builtin");
		const lines = [
			"Minimize tool turns and returned output.",
			"- Scripts in one message run in parallel. Chain dependent steps in one script. Filter output before returning it.",
			'- Save self-contained functions with `define("name", fn)`. Call `use("name")(...args)` or list with `use()`. Pass data as arguments or use `load(key)`.',
		];

		// pi already inlines direct tools when its own "only" mode is on.
		if (pi.getSettings().codemode?.mode !== "only") {
			const direct = tools.filter(({ name, exposure }) => exposure === "direct" && active.includes(name) && !(shell && name === "bash"));
			if (direct.length) lines.push(`- Available via \`await tools.<name>(args)\`: ${direct.map(({ name }) => name).join(", ")}.`);
			if (["read", "edit", "write"].every((name) => active.includes(name))) {
				lines.push("- Prefer `tools.read({path})`, `tools.edit({path, edits: [{oldText, newText}]})` and `tools.write({path, content})` over shell commands for files. Show images with `image()`.");
			}
		}
		if (shell) {
			examples ??= shellExamples();
			lines.push(`- \`return await sh("pwd")\`: \`sh(command, timeoutSeconds?)\` runs fresh Bash (${examples}), returns text and throws on nonzero exit (\`error.exit_code\`, \`error.output\`).`);
		}
		if (active.includes("background_job")) lines.push("- Use `tools.background_job` for CI watches and long waits.");
		const web = webToolsBullet(new Set(tools.filter((tool) => tool.exposure === "deferred").map((tool) => tool.name)));
		if (web) lines.push(web);
		if (options.sections.tool_guidance) lines.push(options.sections.tool_guidance);
		options.sections.tool_guidance = lines.join("\n");
	});
}
