import { PROGRESS_FRAMES } from "./tool-results.ts";

// This code runs in pi's sandbox, never in the extension host. Only use(name) evaluates stored source.
const FUNCTIONS = String.raw`
function define(name, fn) {
	if (typeof name !== "string" || !name.trim() || typeof fn !== "function")
		throw new TypeError('Expected define("name", fn)');
	const source = Function.prototype.toString.call(fn);
	store("piron:functions", { ...load("piron:functions"), [name]: source });
}
function use(name) {
	const saved = load("piron:functions") ?? {};
	if (!arguments.length) return Object.keys(saved);
	if (!Object.hasOwn(saved, name)) throw new Error("Unknown function: " + name + ". List with use().");
	return eval("(" + saved[name] + "\n)");
}`;

// pi freezes the sandbox globals. Present a local view, forwarding dynamic lookups
// (including pending MCP namespaces) to pi. This is API guidance, not access control.
const SHELL = String.raw`
function shellView(host) {
	const { bash, ...visible } = host.tools;
	const hidden = key => typeof key === "string" && key.toLowerCase().replace(/[^a-z0-9]/g, "") === "bash";
	const tools = new Proxy(visible, {
		get(_, key) {
			if (hidden(key)) throw new Error("Use sh(command, timeoutSeconds?) to run commands.");
			return host.tools[key];
		}
	});
	async function sh(command, timeout) {
		const result = await bash({ command, timeout });
		let output = result.output.replace(${PROGRESS_FRAMES}, "$1");
		if (result.full_output_path) output += "\n[Full output: " + result.full_output_path + "]";
		if (result.full_output_error) output += "\n[Could not save full output: " + result.full_output_error + "]";
		if (result.exit_code !== 0) {
			throw Object.assign(new Error("Bash exited with code " + result.exit_code + "\n" + output), result);
		}
		return output;
	}
	return {
		__proto__: host,
		tools, sh,
		get globalThis() { return this; },
		ALL_TOOLS: host.ALL_TOOLS.filter(t => t.name !== "bash"),
		describeTool: async name => hidden(name) ? undefined : host.describeTool(name),
		searchTools: async (...args) => (await host.searchTools(...args)).filter(t => t.name !== "bash"),
		async api(...args) {
			const declarations = await host.api(...args);
			return declarations.replace(/^(?:\/\/ [^\n]*\n)*tools\.bash\(.*$/gm, "sh(command: string, timeoutSeconds?: number): Promise<string>;");
		},
	};
}`;

export function withHelpers(code: string, shell: boolean): string {
	// Keep pi's options first and helpers below the script to preserve source line numbers.
	const header = code.match(/^[^\S\n]*\/\/ @options:[^\n]*(?:\n|$)/)?.[0] ?? "";
	const body = code.slice(header.length);
	if (!body.trim()) return code;
	const script = `{${body}\n}\n${FUNCTIONS}`;
	if (!shell) return header + script;
	// pi runs a non-strict async body. Scope both user code and restored functions to the same view.
	return `${header}return (async function(){with(this){${script}\n}}).call(shellView(globalThis));\n${SHELL}`;
}
