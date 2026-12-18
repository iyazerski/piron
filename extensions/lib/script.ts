import { PROGRESS_FRAMES } from "./tool-results.ts";

export const signatures = {
	read: 'read(path: string, offset?: number, limit?: number): Promise<string | { type: "image"; data: string; mimeType: string; note: string }>;',
	edit: "edit(path: string, replacements: [oldText: string, newText: string][]): Promise<string>;",
	write: "write(path: string, content: string): Promise<string>;",
	bash: "bash(command: string, timeoutSeconds?: number): Promise<string>;",
};

// pi freezes the sandbox globals. Give scripts a scoped view, forwarding dynamic lookups
// (including pending MCP namespaces) to pi. This is API guidance, not access control.
const VIEW = String.raw`
function helperView(host, signatures) {
	const helpers = {
		read: (path, offset, limit) => host.tools.read({ path, offset, limit }),
		write: (path, content) => host.tools.write({ path, content }),
		async edit(path, replacements) {
			if (!Array.isArray(replacements) || !replacements.length || !replacements.every(pair =>
				Array.isArray(pair) && pair.length === 2 && pair.every(value => typeof value === "string")))
				throw new TypeError("Expected edit(path, [[oldText, newText], ...])");
			const edits = replacements.map(([oldText, newText]) => ({ oldText, newText }));
			return host.tools.edit({ path, edits });
		},
		async bash(command, timeout) {
			const result = await host.tools.bash({ command, timeout });
			let output = result.output.replace(${PROGRESS_FRAMES}, "$1");
			if (result.full_output_path) output += "\n[Full output: " + result.full_output_path + "]";
			if (result.full_output_error) output += "\n[Could not save full output: " + result.full_output_error + "]";
			if (result.exit_code !== 0)
				throw Object.assign(new Error("Bash exited with code " + result.exit_code + "\n" + output), result);
			return output;
		},
	};
	const visible = { ...host.tools };
	for (const name of Object.keys(helpers)) {
		if (Object.hasOwn(signatures, name)) delete visible[name];
		else delete helpers[name];
	}
	const signature = key => {
		if (typeof key !== "string") return;
		const name = key.toLowerCase().replace(/[^a-z0-9]/g, "");
		if (Object.hasOwn(signatures, name)) return signatures[name];
	};
	const tools = new Proxy(visible, {
		get(_, key) {
			const hint = signature(key);
			if (hint) throw new Error("Use the helper directly: " + hint);
			return host.tools[key];
		}
	});
	const view = {
		__proto__: host,
		...helpers, tools,
		get globalThis() { return this; },
		ALL_TOOLS: host.ALL_TOOLS.filter(t => !signature(t.name)),
		describeTool: async name => signature(name) ? undefined : host.describeTool(name),
		searchTools: async (...args) => (await host.searchTools(...args)).filter(t => !signature(t.name)),
		async api(...args) {
			const declarations = await host.api(...args);
			// Search results switch from documented tools.name(...) to bare name(...) summaries.
			return declarations.replace(/^(?:(?:\/\/ [^\n]*\n)*tools\.)?(\w+)\(.*$/gm,
				(declaration, name) => signature(name) ?? declaration);
		},
		define(name, fn) {
			if (typeof name !== "string" || !name.trim() || typeof fn !== "function")
				throw new TypeError('Expected define("name", fn)');
			const source = Function.prototype.toString.call(fn);
			store("piron:functions", { ...load("piron:functions"), [name]: { source } });
		},
	};
	// Evaluate only the requested function, in the same sandbox view as the calling script.
	with (view) {
		view.use = function(name) {
			const saved = load("piron:functions") ?? {};
			if (!arguments.length) return Object.keys(saved);
			if (!Object.hasOwn(saved, name)) throw new Error("Unknown function: " + name + ". List with use().");
			const entry = saved[name];
			// Earlier sessions stored bare source using sh() and pi's object-shaped file calls.
			if (typeof entry === "string") return ((tools, sh) => eval("(" + entry + "\n)"))(host.tools, helpers.bash);
			return eval("(" + entry.source + "\n)");
		};
	}
	return view;
}`;

export function withHelpers(code: string, active: Set<string>): string {
	// Keep pi's options first and helpers below the script to preserve source line numbers.
	const header = code.match(/^[^\S\n]*\/\/ @options:[^\n]*(?:\n|$)/)?.[0] ?? "";
	const body = code.slice(header.length);
	if (!body.trim()) return code;
	const available = Object.fromEntries(Object.entries(signatures).filter(([name]) => active.has(name)));
	return `${header}return (async function(){with(this){${body}\n}}).call(helperView(globalThis,${JSON.stringify(available)}));\n${VIEW}`;
}
