import { expect, test } from "bun:test";
import { fauxAssistantMessage as reply, fauxProvider, getCurrentSystemPrompt, getCurrentTools } from "@earendil-works/pi-ai";
import chat from "../chat.ts";
import codemodeOnly from "../codemode-only.ts";
import { withTestSession } from "./helpers.ts";

test("job continuations use the current chat's tools, even when jobs have since been disabled", async () => {
	const previousSocket = process.env.PIRON_ENGINE_SOCKET;
	const previousEnabled = process.env.PIRON_BACKGROUND_JOBS;
	process.env.PIRON_ENGINE_SOCKET = "/tmp/piron-test.sock";
	delete process.env.PIRON_BACKGROUND_JOBS;
	try {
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
						expect(prompt).toContain('tools.background_job({action: "start", title, command, timeout_seconds})');
						expect(content).toContain('return await tools.background_job({"action":"status","id":"job-1"})');
					}
				}
			});
		}
	} finally {
		if (previousSocket === undefined) delete process.env.PIRON_ENGINE_SOCKET;
		else process.env.PIRON_ENGINE_SOCKET = previousSocket;
		if (previousEnabled === undefined) delete process.env.PIRON_BACKGROUND_JOBS;
		else process.env.PIRON_BACKGROUND_JOBS = previousEnabled;
	}
});
