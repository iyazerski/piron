import { setTimeout as delay } from "node:timers/promises";
import {
	fauxAssistantMessage as reply,
	fauxProvider,
	fauxText,
	fauxToolCall,
	type FauxResponseFactory,
} from "@earendil-works/pi-ai";
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";

function bash(command: string) {
	return reply(fauxToolCall("bash", { command }), { stopReason: "toolUse" });
}

export default function (pi: ExtensionAPI) {
	const faux = fauxProvider({
		api: "faux",
		models: [
			{ id: "deep", name: "Deep", reasoning: true, contextWindow: 200_000 },
			{ id: "quick", name: "Quick", contextWindow: 100_000 },
		],
	});
	pi.registerProvider(faux.provider);
	pi.registerCommand("name-draft", {
		description: "Name the session before its first message",
		handler: async () => pi.setSessionName("From extension"),
	});

	// Hold a real compaction open while the user switches models.
	pi.on("session_before_compact", async () => {
		await delay(10_000);
	});

	let ui: ExtensionContext["ui"];
	pi.on("session_start", (_, ctx) => {
		ui = ctx.ui;
	});

	const respond: FauxResponseFactory = async (context, options, _, model) => {
		faux.appendResponses([respond]);
		const last = context.messages.at(-1);
		if (last?.role === "toolResult" && last.toolCallId === "window") return reply(String(model.contextWindow));
		if (last?.role !== "user") return reply("Done.");
		const text = typeof last.content === "string"
			? last.content
			: last.content.map((block) => (block.type === "text" ? block.text : "")).join("");
		if (process.argv.includes("-p")) {
			if (text.startsWith("{")) {
				const { transcript, vocabulary } = JSON.parse(text);
				return reply(JSON.stringify({ transcript, vocabulary, model: model.id, contextWindow: model.contextWindow, thinking: options?.reasoning }));
			}
			return reply(text.split(/\s+/).slice(0, 3).join(" "));
		}
		if (text.startsWith("Piron background job:") || text === "context window") {
			return reply(String(model.contextWindow));
		}
		switch (text) {
			case "window after tool":
				await ui.select("Continue?", ["yes"], { signal: options?.signal });
				return reply(fauxToolCall("bash", { command: "true" }, { id: "window" }), { stopReason: "toolUse" });
			case "ask":
			case "ask-briefly": {
				const answer = await ui.select("Pick one", ["red", "blue"], {
					timeout: text === "ask-briefly" ? 500 : undefined,
					signal: options?.signal,
				});
				return reply(`You picked ${answer ?? "nothing"}.`);
			}
			case "budget":
				return reply("", { stopReason: "error", errorMessage: "monthly spend limit" });
			case "quota":
				ui.setStatus("piron-quota", JSON.stringify({
					provider: model.provider,
					windows: [
						{ label: "5h", used: 0.5, resetsAt: 1000 },
						{ label: "Week", used: 0.25, resetsAt: 4102444800000 },
					],
				}));
				break;
			case "prs":
				return reply("Opened https://github.com/acme/repo/pull/7, https://github.com/acme/repo/pull/8, https://github.com/acme/repo/pull/9 and https://bitbucket.org/acme/web/pull-requests/3.");
			case "hi":
				return reply(
					[fauxText("Hello!"), fauxToolCall("bash", { command: "printf a.txt" }, { id: "c1" })],
					{ stopReason: "toolUse" },
				);
			case "edit":
				return bash("echo changed >> a.txt; echo new > new.txt; echo new > secret.env");
			case "commit":
				return bash("echo again >> a.txt && git add -A && git -c user.name=t -c user.email=t@t commit -qm work");
		}
		return reply("Done.");
	};
	faux.setResponses([respond]);
}
