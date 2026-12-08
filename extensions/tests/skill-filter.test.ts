import { expect, test } from "bun:test";
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import skillFilter from "../lib/skill-filter.ts";
import { withTestSession } from "./helpers.ts";

async function writeSkill(dir: string, name: string, frontmatter: string): Promise<string> {
	const skillDir = join(dir, name);
	await mkdir(skillDir, { recursive: true });
	const filePath = join(skillDir, "SKILL.md");
	await writeFile(filePath, `---\nname: ${name}\ndescription: Test skill\n${frontmatter}---\nBody\n`);
	return filePath;
}

function skillEntry(name: string, filePath: string) {
	return {
		name,
		description: "Test skill",
		filePath,
		baseDir: join(filePath, ".."),
		sourceInfo: { path: filePath, source: "local", scope: "user" as const, origin: "top-level" as const },
		disableModelInvocation: false,
	};
}

test("filters skills by metadata.when-cwd and metadata.when-files up to git root", async () => {
	await withTestSession([skillFilter], async (session, root) => {
		const skillsDir = join(root, "skills");
		const workDir = join(root, "work");
		const repoDir = join(workDir, "app");
		const subDir = join(repoDir, "crates", "core");
		const siblingDir = join(root, "work-other");
		await mkdir(join(repoDir, ".git"), { recursive: true });
		await mkdir(subDir, { recursive: true });
		await mkdir(siblingDir, { recursive: true });
		await writeFile(join(repoDir, "Cargo.toml"), "[package]\n");
		await writeFile(join(siblingDir, "script.py"), "print(1)\n");

		const skills = [
			skillEntry("always", await writeSkill(skillsDir, "always", "")),
			skillEntry("work-only", await writeSkill(skillsDir, "work-only", `metadata:\n  when-cwd: ${workDir}\n`)),
			skillEntry("rust", await writeSkill(skillsDir, "rust", "metadata:\n  when-files: Cargo.toml, *.rs\n")),
			skillEntry("python", await writeSkill(skillsDir, "python", "metadata:\n  when-files: pyproject.toml, *.py\n")),
			skillEntry("git-work", await writeSkill(skillsDir, "git-work", `metadata:\n  when-cwd: ${workDir}\n  when-files: .git\n`)),
		];

		// Nested inside git repo under workDir: matches always, work-only, rust (via repo root Cargo.toml), git-work.
		const inRepo = await session.extensionRunner.emitBeforeAgentStart(
			{ messageType: "user", prompt: "hi" },
			{ cwd: subDir, selectedTools: session.getActiveToolNames(), skills },
		);
		expect(inRepo.systemPromptOptions.skills.map((s) => s.name)).toEqual([
			"always",
			"work-only",
			"rust",
			"git-work",
		]);

		// Sibling directory (work-other) must not match workDir prefix, and matches *.py directly.
		const inSibling = await session.extensionRunner.emitBeforeAgentStart(
			{ messageType: "user", prompt: "hi" },
			{ cwd: siblingDir, selectedTools: session.getActiveToolNames(), skills },
		);
		expect(inSibling.systemPromptOptions.skills.map((s) => s.name)).toEqual([
			"always",
			"python",
		]);
	});
});
