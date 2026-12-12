import { expect, test } from "bun:test";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { runPi } from "../lib/child-pi.ts";

test.each(["running", "exited"])("timeout settles with inherited pipes (sidecar %s in our process group)", async (state) => {
	const dir = fs.mkdtempSync(path.join(os.tmpdir(), "piron-child-pi-"));
	const script = path.join(dir, "fake-sidecar.ts");
	const pidFile = path.join(dir, "descendant.pid");
	const pgidFile = path.join(dir, "sidecar.pgid");
	fs.writeFileSync(
		script,
		`import { spawn, spawnSync } from "node:child_process";
import * as fs from "node:fs";
const pgid = spawnSync("ps", ["-o", "pgid=", "-p", String(process.pid)], { encoding: "utf8" }).stdout.trim();
fs.writeFileSync(${JSON.stringify(pgidFile)}, pgid);
const child = spawn("sleep", ["4"], { stdio: "inherit" });
fs.writeFileSync(${JSON.stringify(pidFile)}, String(child.pid));
if (process.argv.includes("--exit")) process.exit(0);
setInterval(() => {}, 1000);
`,
	);
	const prevArgv1 = process.argv[1];
	process.argv[1] = script;
	const started = Date.now();
	try {
		await expect(
			runPi({
				name: "sidecar",
				args: state === "exited" ? ["--exit"] : [],
				input: "",
				cwd: dir,
				timeoutMs: 250,
			}),
		).rejects.toThrow("sidecar timed out");
		expect(Date.now() - started).toBeLessThan(3000);
		const ourPgid = Bun.spawnSync(["ps", "-o", "pgid=", "-p", String(process.pid)]).stdout.toString().trim();
		expect(fs.readFileSync(pgidFile, "utf8").trim()).toBe(ourPgid);
		expect(fs.existsSync(pidFile)).toBe(true);
	} finally {
		const descendantPid = fs.existsSync(pidFile) && Number(fs.readFileSync(pidFile, "utf8"));
		if (descendantPid) {
			try {
				process.kill(descendantPid, "SIGKILL");
			} catch {}
		}
		process.argv[1] = prevArgv1;
		fs.rmSync(dir, { recursive: true, force: true });
	}
});
