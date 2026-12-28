import { extensionConfig } from "./lib/config.ts";
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";
import { StringEnum } from "@earendil-works/pi-ai";
import { createConnection } from "node:net";
import { Type } from "typebox";

const RESULT_COMMAND = "piron-job-result";
const actionProperties = {
	command: Type.Optional(Type.String({ description: "Bash hook in the project (start only, shares job timeout)." })),
	notify_user: Type.Optional(Type.Boolean({ description: "Notify desktop and linked phone." })),
	resume_chat: Type.Optional(Type.String({ description: "Prompt to resume the chat with the result." })),
};
const parameters = Type.Object({
	action: StringEnum(["start", "list", "status", "update", "cancel"] as const),
	id: Type.Optional(Type.String({ description: "Job ID (status, update, cancel)." })),
	title: Type.Optional(Type.String({ description: "Short title, no secrets (start)." })),
	command: Type.Optional(Type.String({ description: "Foreground Bash command; do not detach (start)." })),
	timeout_seconds: Type.Optional(Type.Integer({ minimum: 1, maximum: 86400, description: "Timeout for command and hook together (start)." })),
	on_success: Type.Optional(Type.Object(actionProperties, { description: "Run after exit 0; notify/resume only if the hook also succeeds." })),
	on_failure: Type.Optional(Type.Object(actionProperties, { description: "Run on non-zero exit before timeout; notify/resume on any failure or timeout." })),
});

function call(path: string, chat: string, request: unknown): Promise<unknown> {
	return new Promise((resolve, reject) => {
		const socket = createConnection(path);
		let reply = "";
		socket.setEncoding("utf8").setTimeout(5000);
		socket.on("connect", () => socket.write(JSON.stringify({ id: 1, call: "background_job", args: { chat, request } }) + "\n"));
		socket.on("error", reject);
		socket.on("timeout", () => socket.destroy(new Error("Piron did not answer in time. List jobs before retrying a start.")));
		socket.on("close", () => reject(new Error("Piron disconnected. List jobs before retrying a start.")));
		socket.on("data", (chunk: string) => {
			reply += chunk;
			const end = reply.indexOf("\n");
			if (end < 0) return;
			socket.destroy();
			try {
				const result = JSON.parse(reply.slice(0, end));
				if (typeof result.error === "string") reject(new Error(result.error));
				else resolve(result.ok);
			} catch (error) {
				reject(error);
			}
		});
	});
}

function pollingHints(pi: ExtensionAPI) {
	// Count checks per job, not across unrelated jobs or separate user requests.
	const polls = new Map<string, { since: number; count: number; hintFor?: string }>();
	pi.on("agent_start", () => polls.clear());
	pi.on("tool_result", (event) => {
		if (event.toolName === "background_job" && !event.isError) {
			const { action, id } = event.input;
			if (typeof id !== "string") return;
			if (action !== "status" || event.details !== "running") {
				polls.delete(id);
				return;
			}
			const now = performance.now();
			let poll = polls.get(id);
			if (!poll || now - poll.since >= 60_000) {
				poll = { since: now, count: 0 };
				polls.set(id, poll);
			}
			if (++poll.count === 3) poll.hintFor = event.parentToolCallId ?? event.toolCallId;
		}

		// Keep the JSON inside a script intact, even if the script filters out the job status.
		if (event.parentToolCallId || !polls.size) return;
		if (event.toolName !== "codemode" && event.toolName !== "background_job") return;
		const ids: string[] = [];
		for (const [id, poll] of polls) {
			if (poll.hintFor !== event.toolCallId) continue;
			delete poll.hintFor;
			ids.push(id);
		}
		if (!ids.length) return;
		const tool = event.toolName === "codemode" ? "tools.background_job" : "background_job";
		const hint = `Hint [polling]: Still running: ${ids.join(", ")}. Avoid polling and sleeping. `
			+ `If needed, use \`${tool}\` with \`action: "update"\`, \`id\` and \`resume_chat\` or \`notify_user\` under \`on_success\` or \`on_failure\`. `
			+ "Continue other work or end the turn to let the chat resume.";
		return { content: [...event.content, { type: "text", text: hint }], structuredContent: event.structuredContent };
	});
}

export default function (pi: ExtensionAPI, refreshWindow: (ctx: ExtensionContext) => Promise<void>) {
	const { socket, backgroundJobs } = extensionConfig();
	if (!socket) return;
	if (backgroundJobs) {
		pollingHints(pi);
		pi.registerTool({
			name: "background_job",
			label: "Background job",
			description: "Start, list, check status, update or cancel engine-owned Bash jobs. Start requires title, command and timeout_seconds and returns a job ID immediately. Instead of polling or sleeping, set notify_user or resume_chat under on_success/on_failure at start or with update and id while running. Update changes only supplied delivery fields, never commands or hooks. Follow the same approval rules as Bash.",
			promptSnippet: "Run long Bash work without blocking this turn.",
			parameters,
			async execute(_id, request, _signal, _update, ctx) {
				const result = await call(socket, ctx.sessionManager.getSessionId(), request);
				const details = request.action === "status" ? (result as { job: { status: string } }).job.status : undefined;
				return { content: [{ type: "text", text: JSON.stringify(result) }], details };
			},
		});
	}
	pi.registerCommand(RESULT_COMMAND, {
		description: "Deliver an engine background job result",
		async handler(args, ctx) {
			const { id, title, status, next } = JSON.parse(args);
			if (![id, title, status, next].every((field) => typeof field === "string")) throw new Error("Not a Piron background job result");

			// A continuation may reach a different pi process, with different tools.
			const active = pi.getActiveTools();
			const lines = [`Piron background job: ${title}`, `Status: ${status}`, `Job ID: ${id}`];
			if (active.includes("background_job")) {
				const request = JSON.stringify({ action: "status", id });
				const call = active.includes("codemode") ? `return await tools.background_job(${request})` : `background_job ${request}`;
				lines.push(`Read the output with \`${call}\`.`);
			}
			lines.push("", `Requested continuation: ${next}`);
			const content = lines.join("\n");

			// Extension commands bypass pi's input hook. Refresh before preflight compaction.
			await refreshWindow(ctx);
			pi.sendMessage({ customType: RESULT_COMMAND, content, display: true }, { triggerTurn: true, deliverAs: "followUp" });
		},
	});
}
