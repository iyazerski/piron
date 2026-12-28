// The engine replaces this snapshot on every pi launch. Only the context limit updates live.
export interface ExtensionConfig {
	settingsPath?: string;
	contextWindowLimit?: number | null;
	socket?: string;
	backgroundJobs?: boolean;
	chatModels?: string[];
	gui?: Record<string, string>;
	subagent?: { model?: string | null; thinking?: string | null };
	role?: string;
}

export function extensionConfig(): ExtensionConfig {
	return JSON.parse(process.env.PIRON_EXTENSION_CONFIG || "{}") ?? {};
}

export function subagentEnv(role: string): NodeJS.ProcessEnv {
	return { ...process.env, PIRON_EXTENSION_CONFIG: JSON.stringify({ ...extensionConfig(), role }) };
}
