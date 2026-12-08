import { existsSync, readdirSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, resolve, sep } from "node:path";
import { type ExtensionAPI, parseFrontmatter } from "@earendil-works/pi-coding-agent";

/**
 * Filters skills out of the system prompt when their SKILL.md frontmatter declares unmet
 * `metadata.when-cwd` or `metadata.when-files` conditions. Manual `/skill:<name>` commands
 * stay available because they read from the resource loader rather than the prompt list.
 */

interface SkillConditions {
	cwd?: string[];
	files?: string[];
}

function parseList(value: unknown): string[] | undefined {
	const raw = typeof value === "string"
		? value.split(",")
		: Array.isArray(value)
			? value.filter((item): item is string => typeof item === "string")
			: [];
	const items = raw.map((item) => item.trim()).filter(Boolean);
	return items.length > 0 ? items : undefined;
}

function readConditions(filePath: string): SkillConditions | undefined {
	try {
		const { frontmatter } = parseFrontmatter<Record<string, unknown>>(readFileSync(filePath, "utf8"));
		const metadata = frontmatter.metadata;
		if (!metadata || typeof metadata !== "object" || Array.isArray(metadata)) return undefined;
		const record = metadata as Record<string, unknown>;
		const cwd = parseList(record["when-cwd"]);
		const files = parseList(record["when-files"]);
		return cwd || files ? { cwd, files } : undefined;
	} catch {
		return undefined;
	}
}

function expandHome(target: string): string {
	if (target === "~") return homedir();
	if (target.startsWith("~/")) return join(homedir(), target.slice(2));
	return target;
}

function matchesCwd(cwd: string, prefixes: string[]): boolean {
	const resolvedCwd = resolve(cwd);
	return prefixes.some((prefix) => {
		const resolvedPrefix = resolve(expandHome(prefix));
		const prefixWithSep = resolvedPrefix.endsWith(sep) ? resolvedPrefix : resolvedPrefix + sep;
		return resolvedCwd === resolvedPrefix || resolvedCwd.startsWith(prefixWithSep);
	});
}

/** Directories from `cwd` up to the enclosing git root (inclusive), or just `[cwd]` outside git. */
function ancestorDirsToGitRoot(cwd: string): string[] {
	const resolved = resolve(cwd);
	const visited: string[] = [];
	let dir = resolved;
	while (true) {
		visited.push(dir);
		if (existsSync(join(dir, ".git"))) return visited;
		const parent = dirname(dir);
		if (parent === dir) return [resolved];
		dir = parent;
	}
}

function globToRegExp(pattern: string): RegExp {
	const escaped = pattern.replace(/[.+^$()|[\]\\{}]/g, "\\$&").replace(/\*/g, ".*").replace(/\?/g, ".");
	return new RegExp(`^${escaped}$`);
}

function matchesFiles(entries: Set<string>, patterns: string[]): boolean {
	for (const pattern of patterns) {
		if (!pattern.includes("*") && !pattern.includes("?")) {
			if (entries.has(pattern)) return true;
			continue;
		}
		const re = globToRegExp(pattern);
		for (const entry of entries) {
			if (re.test(entry)) return true;
		}
	}
	return false;
}

function collectEntries(cwd: string): Set<string> {
	const entries = new Set<string>();
	for (const dir of ancestorDirsToGitRoot(cwd)) {
		try {
			for (const name of readdirSync(dir)) entries.add(name);
		} catch {}
	}
	return entries;
}

export function shouldIncludeSkill(filePath: string, cwd: string, entries?: Set<string>): boolean {
	const conditions = readConditions(filePath);
	if (!conditions) return true;
	if (conditions.cwd && !matchesCwd(cwd, conditions.cwd)) return false;
	if (conditions.files && !matchesFiles(entries ?? collectEntries(cwd), conditions.files)) return false;
	return true;
}

export default function (pi: ExtensionAPI) {
	// Snapshot visible skill paths once per cwd so the system prompt stays cache-stable.
	let cachedKey: string | undefined;
	let allowedPaths: Set<string> | undefined;

	pi.on("before_agent_start", (event) => {
		const options = event.systemPromptOptions;
		if (options.skills.length === 0) return;
		const key = `${options.cwd}\0${options.skills.map((skill) => skill.filePath).join("\0")}`;
		if (cachedKey !== key) {
			const entries = collectEntries(options.cwd);
			allowedPaths = new Set(
				options.skills
					.filter((skill) => shouldIncludeSkill(skill.filePath, options.cwd, entries))
					.map((skill) => skill.filePath),
			);
			cachedKey = key;
		}
		options.skills = options.skills.filter((skill) => allowedPaths!.has(skill.filePath));
	});
}
