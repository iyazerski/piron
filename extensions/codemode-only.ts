import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import codemodeOnly from "./lib/codemode.ts";
import skillFilter from "./lib/skill-filter.ts";
import toolHints from "./lib/tool-hints.ts";
import toolResults from "./lib/tool-results.ts";

export default function (pi: ExtensionAPI) {
	codemodeOnly(pi);
	toolResults(pi);
	toolHints(pi);
	skillFilter(pi);
}
