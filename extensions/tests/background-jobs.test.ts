import { expect, test } from "bun:test";
import chat from "../chat.ts";
import { withTestSession } from "./helpers.ts";

test("registers background_job by default and hides only the tool when disabled", async () => {
	const previousSocket = process.env.PIRON_ENGINE_SOCKET;
	const previousEnabled = process.env.PIRON_BACKGROUND_JOBS;
	process.env.PIRON_ENGINE_SOCKET = "/tmp/piron-test.sock";
	delete process.env.PIRON_BACKGROUND_JOBS;
	try {
		await withTestSession([chat], async (session) => {
			expect(session.getActiveToolNames()).toContain("background_job");
			expect(session.extensionRunner.getCommand("piron-job-result")).toBeDefined();
		});

		process.env.PIRON_BACKGROUND_JOBS = "0";
		await withTestSession([chat], async (session) => {
			expect(session.getActiveToolNames()).not.toContain("background_job");
			expect(session.extensionRunner.getCommand("piron-job-result")).toBeDefined();
		});
	} finally {
		if (previousSocket === undefined) delete process.env.PIRON_ENGINE_SOCKET;
		else process.env.PIRON_ENGINE_SOCKET = previousSocket;
		if (previousEnabled === undefined) delete process.env.PIRON_BACKGROUND_JOBS;
		else process.env.PIRON_BACKGROUND_JOBS = previousEnabled;
	}
});
