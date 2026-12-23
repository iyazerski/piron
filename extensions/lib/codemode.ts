import { accessSync, constants, statSync } from "node:fs";
import * as path from "node:path";
import { type ExtensionAPI, getAgentDir, getDocsPath } from "@earendil-works/pi-coding-agent";
import { signatures, withHelpers } from "./script.ts";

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

const TOOL_HEADER = "`codemode` is the only direct tool. Use helpers and other tools inside its JavaScript sandbox.";

// pi's default description assumes that scripts and direct tools are both available.
function scriptDescription(description: string): string {
	return description
		.replace("Tools are `await tools.<name>(args)`: the tools you are offered, and the tools and namespaces in the `codemode` section.", "Call helpers directly with `await`. Call other tools with `await tools.<name>(args)`.")
		.replace("Before first use, `return await api(...)`", "For unfamiliar tools, `return await api(...)`")
		.replace("Only what you `return` or `text()` comes back, so filter, join and count inside the script.", "Use `return` or `text()` for values and `image()` for images.");
}

export default function codemodeOnly(pi: ExtensionAPI) {
	let native = false;
	let helpers = new Set<string>();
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
			if (!sections) continue;
			// Pi's own "only" mode inlines native tool schemas, including their original rules.
			if (sections.codemode) {
				sections.codemode = sections.codemode.replace(/\n### `(\w+)`\n[\s\S]*?\n```\n/g,
					(block, name) => helpers.has(name) ? "" : block);
				if (/^<codemode>\s*<\/codemode>$/.test(sections.codemode)) delete sections.codemode;
			}
			// The helper guidance replaces pi's file rules, even when replaying a less restricted turn.
			if (sections.rules) {
				sections.rules = sections.rules.replace(
					/^- (?:Use bash(?: or PowerShell)? for file operations|Use read to examine files|Use edit for targeted changes|Each edits\[\]\.oldText|Use write only for ).*\n/gm, "",
				);
			}
			if (sections.skills) sections.skills = sections.skills.replace(/Use (?:bash|the read tool) to load a skill's file/,
				helpers.has("read") ? "Use `await read(path)` to load a skill's file" : "Load a skill's file via codemode");

			// Providers with mid-chat updates replay earlier tool lists and Piron instructions too.
			if (sections.tools?.includes("Additional tools may be available.")) sections.tools = `<tools>\n${TOOL_HEADER}\n</tools>`;
			if (sections.tool_routing?.includes("return await sh(")) delete sections.tool_routing;
			if (sections.tool_guidance) {
				sections.tool_guidance = sections.tool_guidance.replace(/^- (?:Files: `tools\.read\(|Prefer `tools\.read\(|`return await sh\().*\n/gm, "");
			}
		}
	});

	pi.on("tool_call", (event) => {
		if (native && event.toolName === "codemode" && typeof event.input.code === "string") {
			event.input.code = withHelpers(event.input.code, helpers);
		}
	});

	pi.on("before_agent_start", ({ systemPromptOptions: options }) => {
		options.sections.docs ||= `Pi harness docs: ${getDocsPath()} (for questions about pi or troubleshooting Codemode).`;
		const active = pi.getActiveTools();
		if (!native || !active.includes("codemode")) return;

		options.sections.tools ||= TOOL_HEADER;
		options.toolGuidelines.codemode = (options.toolGuidelines.codemode ?? []).filter(
			(rule) => !rule.startsWith("Use codemode to batch"),
		);

		const tools = pi.getAllTools();
		helpers = new Set(tools.filter(({ name, sourceInfo }) =>
			sourceInfo.source === "builtin" && active.includes(name) && Object.hasOwn(signatures, name),
		).map(({ name }) => name));
		const lines = [
			"Minimize tool turns and returned output.",
			"- Chain dependent steps with `await` in one script. Use `Promise.allSettled()` for independent work if one failure shouldn't cancel the rest. Filter output before returning it.",
			'- Save self-contained functions with `define("name", fn)`. Call `use("name")(...args)` or list names with `return use()`. Pass data as arguments or use `load(key)`. New definitions and `store()` updates persist only on success. Failed scripts do not undo tool calls.',
		];
		if (helpers.size) lines.push("Async helpers (no prefix, throw on failure):");
		if (helpers.has("read")) lines.push("- `read(path, offset?, limit?)` instead of cat or sed. Returns the whole file up to 1MB, or a range (1-based line offset, line count) that may end with a `[… Use offset=…]` notice. Images work with `image(await read(path))`.");
		if (helpers.has("edit")) lines.push("- `edit(path, [[oldText, newText], ...])` for targeted changes. Batch exact, unique, non-overlapping matches against the original file. No need to reread known text.");
		if (helpers.has("write")) lines.push("- `write(path, content)` only for new files or complete rewrites.");
		if (helpers.has("bash")) {
			examples ??= shellExamples();
			lines.push(`- \`return await bash("pwd")\`: \`bash(command, timeoutSeconds?)\` runs fresh Bash (${examples}), returns text and throws on nonzero exit (\`error.exit_code\`, \`error.output\`). Add \`|| true\` to searches that may match nothing.`);
		}

		if (pi.getSettings().codemode?.mode !== "only") {
			const other = tools.filter(({ name, exposure }) => exposure === "direct" && active.includes(name)
				&& !helpers.has(name) && name !== "background_job");
			if (other.length) lines.push(`- Other tools (inspect with \`await api(...)\`): ${other.map(({ name }) => name).join(", ")}.`);
		}
		if (active.includes("background_job")) lines.push('- For CI watches and long waits: `return await tools.background_job({action: "start", title, command, timeout_seconds, on_success: {notify_user: true}, on_failure: {resume_chat: "prompt"}})`. Both hooks take either field, at start or via `action: "update"` with `id` instead of polling or sleeping.');
		const web = webToolsBullet(new Set(tools.filter((tool) => tool.exposure === "deferred").map((tool) => tool.name)));
		if (web) lines.push(web);
		if (options.sections.tool_guidance) lines.push(options.sections.tool_guidance);
		options.sections.tool_guidance = lines.join("\n");
	});
}
