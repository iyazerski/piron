import { expect, test } from "bun:test";
import { createServer } from "node:net";
import { fauxAssistantMessage as reply, fauxProvider, fauxToolCall, getCurrentSystemPrompt, getCurrentTools } from "@earendil-works/pi-ai";
import chat from "../chat.ts";
import codemodeOnly from "../codemode-only.ts";
import { withTestSession } from "./helpers.ts";

async function withJobs(run: (socket: string) => Promise<void>) {
	const previousSocket = process.env.PIRON_ENGINE_SOCKET;
	const previousEnabled = process.env.PIRON_BACKGROUND_JOBS;
	const socket = "/tmp/piron-" + crypto.randomUUID() + ".sock";
	process.env.PIRON_ENGINE_SOCKET = socket;
	delete process.env.PIRON_BACKGROUND_JOBS;
	try {
		await run(socket);
	} finally {
		if (previousSocket === undefined) delete process.env.PIRON_ENGINE_SOCKET;
		else process.env.PIRON_ENGINE_SOCKET = previousSocket;
		if (previousEnabled === undefined) delete process.env.PIRON_BACKGROUND_JOBS;
		else process.env.PIRON_BACKGROUND_JOBS = previousEnabled;
	}
}

test("job continuations use the current chat's tools, even when jobs have since been disabled", async () => {
	await withJobs(async () => {
		for (const mode of ["direct", "codemode", "disabled"]) {
			if (mode === "disabled") process.env.PIRON_BACKGROUND_JOBS = "0";
			const faux = fauxProvider();
			const extensions = mode === "direct" ? [chat] : [chat, codemodeOnly];
			await withTestSession([...extensions, (pi) => pi.registerProvider(faux.provider)], async (session) => {
				await session.bindExtensions({});
				await session.setModel(faux.getModel());
				const seen = Promise.withResolvers<{ tools: string[]; prompt: string; content: string }>();
				faux.setResponses([({ messages }) => {
					const user = messages.find((m) => m.role === "user");
					seen.resolve({
						tools: getCurrentTools(messages).map((tool) => tool.name),
						prompt: getCurrentSystemPrompt(messages),
						content: Array.isArray(user?.content) && user.content[0]?.type === "text" ? user.content[0].text : "",
					});
					return reply("done");
				}]);
				const job = { id: "job-1", title: "Check", status: "Succeeded", next: "Report the result." };
				await session.prompt("/piron-job-result " + JSON.stringify(job));
				const { tools, prompt, content } = await seen.promise;
				await session.agent.waitForIdle();
				expect(content).toContain(job.next);
				if (mode === "direct") {
					expect(tools).toContain("background_job");
					expect(content).toContain('background_job {"action":"status","id":"job-1"}');
				} else {
					expect(tools).toEqual(["codemode"]);
					if (mode === "disabled") {
						expect(session.getActiveToolNames()).not.toContain("background_job");
						expect(content + prompt).not.toContain("background_job");
					} else {
						expect(prompt).toContain('tools.background_job({action: "start", title, command, timeout_seconds, on_success: {notify_user: true}');
						expect(prompt).toContain('action: "update"');
						expect(content).toContain('return await tools.background_job({"action":"status","id":"job-1"})');
					}
				}
			});
		}
	});
});

test("polling hints reach the model once per running job without changing script JSON", async () => {
	await withJobs(async (socket) => {
		const server = createServer((client) => {
			client.once("data", (line) => {
				const { id, action } = JSON.parse(line.toString()).args.request;
				const job = { id, status: id === "done" ? "succeeded" : "running" };
				client.end(JSON.stringify({ ok: { job, updated: action === "update" } }) + "\n");
			});
		});
		await new Promise<void>((resolve) => server.listen(socket, resolve));
		try {
			const faux = fauxProvider();
			await withTestSession([chat, codemodeOnly, (pi) => pi.registerProvider(faux.provider)], async (session) => {
				await session.bindExtensions({});
				await session.setModel(faux.getModel());
				const poll = (...ids: string[]) => reply(fauxToolCall("codemode", { code: `
for (const id of ${JSON.stringify(ids)}) {
	const result = JSON.parse(await tools.background_job({ action: "status", id }));
	if (!result.job.status) throw Error("missing status");
}
return "filtered"` }), { stopReason: "toolUse" });
				faux.setResponses([
					poll("a", "b", "a", "b", "done", "done", "done"),
					poll("a", "a"),
					poll("a"),
					reply(fauxToolCall("codemode", { code: `
return await tools.background_job({ action: "update", id: "b", on_success: { resume_chat: "Report." } })` }), { stopReason: "toolUse" }),
					poll("b"),
					reply("done"),
				]);
				await session.prompt("check");
				const results = session.messages.filter((m) => m.role === "toolResult");
				expect(results.every((m) => !m.isError)).toBe(true);
				const outputs = results.map((m) => m.content.map((p) => p.type === "text" ? p.text : "").join("\n"));
				expect(outputs.filter((text) => text.includes("Hint [polling]"))).toEqual([outputs[1]]);
				expect(outputs[1]).toContain("Still running: a.");
				expect(outputs[1]).toContain("tools.background_job");
				expect(outputs[1]).toContain('action: "update"');
				expect(outputs[3]).toContain('"updated":true');
			});

			const direct = fauxProvider();
			await withTestSession([chat, (pi) => pi.registerProvider(direct.provider)], async (session) => {
				await session.bindExtensions({});
				await session.setModel(direct.getModel());
				const poll = () => reply(fauxToolCall("background_job", { action: "status", id: "a" }), { stopReason: "toolUse" });
				direct.setResponses([poll(), poll(), reply("done"), poll(), poll(), poll(), reply("done")]);
				await session.prompt("check");
				await session.prompt("check again");
				const results = session.messages.filter((m) => m.role === "toolResult");
				const hints = results.map((m) => JSON.stringify(m.content).includes("Hint [polling]"));
				expect(hints).toEqual([false, false, false, false, true]);
				expect(JSON.stringify(results[4].content)).toContain("use `background_job`");
			});
		} finally {
			server.close();
		}
	});
});
