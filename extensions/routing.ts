import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import skillFilter from "./lib/skill-filter.ts";
import toolHints from "./lib/tool-hints.ts";
import toolResults from "./lib/tool-results.ts";
import toolRouting from "./lib/tool-routing.ts";

export default function (pi: ExtensionAPI) {
	toolRouting(pi);
	toolResults(pi);
	toolHints(pi);
	skillFilter(pi);
}
