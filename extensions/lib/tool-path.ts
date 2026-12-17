import { homedir } from "node:os";
import { resolve } from "node:path";

export function toolPath(cwd: string, file: string): string {
	return resolve(cwd, file.replace(/^@/, "").replace(/^~(?=\/|$)/, homedir()));
}
