import { spawn } from "node:child_process";
import * as fs from "node:fs";
import * as path from "node:path";
import { fileURLToPath } from "node:url";
import type { Message, Usage } from "@earendil-works/pi-ai";
import type { ExtensionContext } from "@earendil-works/pi-coding-agent";

const STDERR_TAIL = 2000;

export const THINKING_LEVELS = ["off", "minimal", "low", "medium", "high", "xhigh", "max"] as const;
export type Thinking = typeof THINKING_LEVELS[number];

interface ChildOptions {
	name: string;
	args: string[];
	/** Goes through stdin, so pi never reads a leading `-` as an option or `@path` as a file. */
	input: string;
	cwd: string;
	env?: NodeJS.ProcessEnv;
	signal?: AbortSignal;
	/** A stuck child keeps paying for tokens: stop it after this long. */
	timeoutMs?: number;
	onToolStart?: (tool: string) => void;
}

interface ChildResult {
	text: string;
	failed: boolean;
	usage: Usage;
}

/**
 * Resolve a model to an available `provider/model`.
 *
 * A bare model ID fails in the child when more than one logged-in provider offers it (such as
 * openai and openai-codex), so the parent picks one: the current model's provider when it offers
 * the model, else the first. Explicit provider selections never fall back to another provider.
 */
export function resolveModel(ctx: ExtensionContext, requested: string): { id: string; images: boolean } | undefined {
	const matches = ctx.modelRegistry.getAvailable().filter((model) => requested.includes("/")
		? `${model.provider}/${model.id}` === requested : model.id === requested);
	const match = matches.find((model) => model.provider === ctx.model?.provider) ?? matches[0];
	return match && { id: `${match.provider}/${match.id}`, images: match.input.includes("image") };
}

export async function runPi(options: ChildOptions): Promise<ChildResult> {
	const { signal, name, timeoutMs = 20 * 60_000 } = options;
	if (signal?.aborted) throw new Error(`${name} was aborted`);
	const usage = emptyUsage();
	let report = "";
	let stopReason: string | undefined;
	let error: string | undefined;
	let stderr = "";
	const contextWindow = fileURLToPath(new URL("./context-window.js", import.meta.url));
	const { command, args } = piInvocation(["--mode", "json", "-p", ...options.args, "-e", contextWindow]);
	const exitCode = await new Promise<number>((resolve, reject) => {
		// Keep the sidecar in the parent process group so Piron's kill_group(pi.pid) reaps it on crash or stop.
		const child = spawn(command, args, {
			cwd: options.cwd,
			env: options.env ?? process.env,
			stdio: ["pipe", "pipe", "pipe"],
		});
		// A child stopped or failed before reading its input closes the pipe: its exit reports that.
		child.stdin.on("error", () => {});
		child.stdin.end(options.input);
		let buffer = "";
		let timedOut = false;
		let parseError: Error | undefined;
		let killTimer: ReturnType<typeof setTimeout> | undefined;
		let stopping = false;
		let settled = false;
		const stop = (): void => {
			if (stopping) return;
			stopping = true;
			// The child may already have exited while a descendant still holds the pipes.
			if (child.exitCode !== null || child.signalCode !== null) return finish(child.exitCode);
			child.kill("SIGTERM");
			killTimer = setTimeout(() => child.kill("SIGKILL"), 5000);
			killTimer.unref();
		};
		const cleanup = (): void => {
			clearTimeout(timer);
			if (killTimer) clearTimeout(killTimer);
			signal?.removeEventListener("abort", stop);
		};
		const finish = (code: number | null): void => {
			if (settled) return;
			settled = true;
			cleanup();
			if (stopping) {
				child.stdout.destroy();
				child.stderr.destroy();
			}
			if (parseError) reject(parseError);
			else if (signal?.aborted) reject(new Error(`${name} was aborted`));
			else if (timedOut) reject(new Error(`${name} timed out after ${timeoutMs / 60_000} minutes`));
			else resolve(code ?? 1);
		};
		const timer = setTimeout(() => {
			timedOut = true;
			stop();
		}, timeoutMs);
		signal?.addEventListener("abort", stop, { once: true });

		const handle = (event: { type: string; [key: string]: unknown }): void => {
			if (event.type === "tool_execution_start") {
				options.onToolStart?.(event.toolName as string);
			} else if (event.type === "message_end") {
				const message = event.message as Message;
				if (message.role !== "assistant") return;
				addUsage(usage, message.usage);
				const text = message.content
					.filter((part) => part.type === "text")
					.map((part) => part.text)
					.join("\n")
					.trim();
				if (text) report = text;
				stopReason = message.stopReason;
				error = message.errorMessage;
			}
		};
		const processLine = (raw: string): void => {
			const line = raw.replace(/\r$/, "");
			if (!line.trim()) return;
			try {
				handle(JSON.parse(line));
			} catch (cause) {
				parseError = new Error(`${name} got invalid output from pi: ${String(cause)}`);
				stop();
			}
		};
		// JSONL records end with LF only; Unicode line separators may appear inside strings.
		child.stdout.setEncoding("utf8");
		child.stdout.on("data", (chunk: string) => {
			const lines = (buffer + chunk).split("\n");
			buffer = lines.pop() ?? "";
			for (const raw of lines) processLine(raw);
		});
		child.stdout.on("end", () => {
			if (!stopping && buffer) {
				processLine(buffer);
				buffer = "";
			}
		});
		child.stderr.setEncoding("utf8");
		child.stderr.on("data", (chunk: string) => {
			stderr = (stderr + chunk).slice(-STDERR_TAIL);
		});
		child.on("error", (err) => {
			if (settled) return;
			settled = true;
			cleanup();
			reject(err);
		});
		child.on("exit", (code) => {
			if (stopping) finish(code);
		});
		child.on("close", finish);
	});
	const failed = exitCode !== 0 || stopReason === "error" || stopReason === "aborted";
	const text = failed
		? `${name} failed (exit ${exitCode}, ${stopReason ?? "no response"}): ${error ?? (stderr.trim() || report || "no output")}`
		: report || `(${name} returned no report)`;
	return { text, failed, usage };
}

function piInvocation(args: string[]): { command: string; args: string[] } {
	const script = process.argv[1];
	// A compiled pi (Bun) has its entry point inside the executable.
	if (script && !script.startsWith("/$bunfs/") && fs.existsSync(script)) {
		return { command: process.execPath, args: [script, ...args] };
	}
	if (!/^(node|bun)(\.exe)?$/i.test(path.basename(process.execPath))) {
		return { command: process.execPath, args };
	}
	return { command: "pi", args };
}

function emptyUsage(): Usage {
	return {
		input: 0,
		output: 0,
		cacheRead: 0,
		cacheWrite: 0,
		totalTokens: 0,
		cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, total: 0 },
	};
}

function addUsage(total: Usage, usage: Usage): void {
	total.input += usage.input;
	total.output += usage.output;
	total.cacheRead += usage.cacheRead;
	total.cacheWrite += usage.cacheWrite;
	total.totalTokens += usage.totalTokens;
	total.cost.input += usage.cost.input;
	total.cost.output += usage.cost.output;
	total.cost.cacheRead += usage.cost.cacheRead;
	total.cost.cacheWrite += usage.cost.cacheWrite;
	total.cost.total += usage.cost.total;
}
