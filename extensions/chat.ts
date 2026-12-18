import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import backgroundJobs from "./background-jobs.ts";
import { installContextWindow } from "./context-window.ts";
import quota from "./quota.ts";

export default function (pi: ExtensionAPI) {
	const refreshWindow = installContextWindow(pi);
	backgroundJobs(pi, refreshWindow);
	quota(pi);
}
