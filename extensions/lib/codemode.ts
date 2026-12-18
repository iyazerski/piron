import { accessSync, constants, statSync } from "node:fs";
import * as path from "node:path";
import { type ExtensionAPI, getAgentDir, getDocsPath } from "@earendil-works/pi-coding-agent";
import { withHelpers } from "./script.ts";

function searchDirs(): string[] {
	const binDir = path.join(getAgentDir(), "bin");
	const envPath = (process.env.PATH ?? "").split(path.delimiter).filter(Boolean);
	return envPath.includes(binDir) ? envPath : [binDir, ...envPath];
}

function hasCommand(name: string, dirs: readonly string[]): boolean {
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
	return `- Web tools (deferred, codemode): ${available.map((name) => `\`tools.${name}\``).join(", ")} for web research, docs, URLs, GitHub repos, PDFs, and videos.`;
}

// pi's default description assumes that scripts and direct tools are both available.
function scriptDescription(description: string): string {
	return description
		.replace("Tools are `await tools.<name>(args)`: the tools you are offered, and the tools and namespaces in the `codemode` section.", "Call tools with `await tools.<name>(args)`.")
		.replace("Only what you `return` or `text()` comes back, so filter, join and count inside the script.", "Use `return` or `text()` for values and `image()` for images.");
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
			if (message.toolsAdded) {
				message.toolsAdded = message.toolsAdded.filter((tool) => tool.name === "codemode")
					.map((tool) => ({ ...tool, description: scriptDescription(tool.description) }));
			}
			if (message.toolsRemoved) message.toolsRemoved = message.toolsRemoved.filter((tool) => tool.name === "codemode");
			const sections = message.sections;
			if (shell && sections?.codemode) sections.codemode = sections.codemode.replace(/\n### `bash`\n[\s\S]*?\n```\n/, "");
			if (sections?.rules) sections.rules = sections.rules.replace(/^- Use bash(?: or PowerShell)? for file operations .*\n/m, "");
			for (const section of ["rules", "codemode"] as const) {
				if (sections?.[section]) sections[section] = sections[section].replace(/^- Use (read|edit|write) /gm, "- Use `tools.$1` ");
			}
			if (sections?.skills) sections.skills = sections.skills.replace(/Use (?:bash|the read tool) to load a skill's file/, "Load a skill's file via codemode");
		}
	});

	pi.on("tool_call", (event) => {
		if (native && event.toolName === "codemode" && typeof event.input.code === "string") {
			event.input.code = withHelpers(event.input.code, shell);
		}
	});

	pi.on("before_agent_start", ({ systemPromptOptions: options }) => {
		options.sections.docs ||= `Pi harness docs: ${getDocsPath()} (for questions about pi or troubleshooting Codemode).`;
		const active = pi.getActiveTools();
		if (!native || !active.includes("codemode")) return;

		options.sections.tools ||= "`codemode` is the only direct tool. Call other tools inside its JavaScript sandbox.";
		options.toolGuidelines.codemode = (options.toolGuidelines.codemode ?? []).filter(
			(rule) => !rule.startsWith("Use codemode to batch"),
		);

		const tools = pi.getAllTools();
		shell = active.includes("bash") && tools.some((tool) => tool.name === "bash" && tool.sourceInfo.source === "builtin");
		const lines = [
			"Minimize tool turns and returned output.",
			"- Scripts in one message can run in parallel. Chain dependent steps with `await` in one script. Filter output before returning it.",
			'- Save self-contained functions with `define("name", fn)`. Call `use("name")(...args)` or list names with `return use()`. Pass data as arguments or use `load(key)`. New definitions and `store()` updates persist only on success. Failed scripts do not undo tool calls.',
		];

		// pi already inlines direct tools when its own "only" mode is on.
		if (pi.getSettings().codemode?.mode !== "only") {
			const files = ["read", "edit", "write"];
			const hasFiles = files.every((name) => active.includes(name));
			if (hasFiles) {
				lines.push("- Files: `tools.read({path})`, `tools.edit({path, edits: [{oldText, newText}]})`, `tools.write({path, content})`. Show images with `image(await tools.read({path}))`.");
			}
			const other = tools.filter(({ name, exposure }) => exposure === "direct" && active.includes(name)
				&& name !== "background_job" && !(shell && name === "bash") && !(hasFiles && files.includes(name)));
			if (other.length) lines.push(`- Other tools (inspect with \`await api(...)\`): ${other.map(({ name }) => name).join(", ")}.`);
		}
		if (shell) {
			examples ??= shellExamples();
			lines.push(`- \`return await sh("pwd")\`: \`sh(command, timeoutSeconds?)\` runs fresh Bash (${examples}), returns text and throws on nonzero exit (\`error.exit_code\`, \`error.output\`).`);
		}
		if (active.includes("background_job")) lines.push('- For CI watches and long waits: `return await tools.background_job({action: "start", title, command, timeout_seconds})`. See `await api("background_job")` for hooks and status.');
		const web = webToolsBullet(new Set(tools.filter((tool) => tool.exposure === "deferred").map((tool) => tool.name)));
		if (web) lines.push(web);
		if (options.sections.tool_guidance) lines.push(options.sections.tool_guidance);
		options.sections.tool_guidance = lines.join("\n");
	});
}
