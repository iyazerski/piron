import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";
import { StringEnum } from "@earendil-works/pi-ai";
import { createConnection } from "node:net";
import { Type } from "typebox";

const RESULT_COMMAND = "piron-job-result";
const actionProperties = {
	command: Type.Optional(Type.String({ description: "Bash hook in the project (shares job timeout)." })),
	notify_user: Type.Optional(Type.Boolean({ description: "Notify desktop and linked phone." })),
	resume_chat: Type.Optional(Type.String({ description: "Prompt to resume the chat with the result." })),
};
const parameters = Type.Object({
	action: StringEnum(["start", "list", "status", "cancel"] as const),
	id: Type.Optional(Type.String({ description: "Job ID (status, cancel)." })),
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

export default function (pi: ExtensionAPI, refreshWindow: (ctx: ExtensionContext) => Promise<void>) {
	const socket = process.env.PIRON_ENGINE_SOCKET;
	if (!socket) return;
	if (process.env.PIRON_BACKGROUND_JOBS !== "0") {
		pi.registerTool({
			name: "background_job",
			label: "Background job",
			description: "Start, list, inspect, or cancel engine-owned Bash jobs. Start returns a job ID immediately; use on_success/on_failure for hooks, notices, or chat continuation. Follow the same approval rules as Bash.",
			promptSnippet: "Run long Bash work without blocking this turn.",
			parameters,
			async execute(_id, request, _signal, _update, ctx) {
				const result = await call(socket, ctx.sessionManager.getSessionId(), request);
				return { content: [{ type: "text", text: JSON.stringify(result) }], details: undefined };
			},
		});
	}
	pi.registerCommand(RESULT_COMMAND, {
		description: "Deliver an engine background job result",
		async handler(args, ctx) {
			const content: unknown = JSON.parse(args);
			if (typeof content !== "string" || !content.startsWith("Piron background job: ")) throw new Error("Not a Piron background job result");
			// Extension commands bypass pi's input hook. Refresh before preflight compaction.
			await refreshWindow(ctx);
			pi.sendMessage({ customType: RESULT_COMMAND, content, display: true }, { triggerTurn: true, deliverAs: "followUp" });
		},
	});
}
