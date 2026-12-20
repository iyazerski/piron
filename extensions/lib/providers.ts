import type { ModelRuntime } from "@earendil-works/pi-coding-agent";

const FETCH_TIMEOUT_MS = 15_000;

export interface FetchModelsRequest {
	api: string;
	baseUrl: string;
	apiKey?: string;
	authHeader?: boolean;
	provider?: string;
}

export interface DiscoveredModel {
	id: string;
	name?: string;
}

/** Stores a literal API key in auth.json, or clears any stored credential when key is null. */
export async function setProviderKey(runtime: ModelRuntime, id: string, key: string | null): Promise<void> {
	if (key === null) {
		const stored = await runtime.listCredentials();
		if (stored.some(credential => credential.providerId === id)) {
			await runtime.logout(id);
		}
		return;
	}
	const trimmed = key.trim();
	if (!trimmed) throw new Error("API key can't be empty");
	const provider = runtime.getProvider(id);
	if (!provider?.auth.apiKey?.login) {
		throw new Error(`pi can't store an API key for ${id}`);
	}
	let answered = false;
	await runtime.login(provider.id, "api_key", {
		async prompt() {
			if (answered) throw new Error(`${provider.name} asked for extra sign-in input`);
			answered = true;
			return trimmed;
		},
		notify() {},
	});
}

function resolveEnvKey(raw: string): string {
	if (raw.startsWith("!")) {
		throw new Error("Command API keys can't be run to fetch models. Paste a key or enter model IDs manually.");
	}
	const match = /^\$(?:\{([A-Za-z_][A-Za-z0-9_]*)\}|([A-Za-z_][A-Za-z0-9_]*))$/.exec(raw);
	if (!match) return raw;
	const name = match[1] ?? match[2]!;
	const value = process.env[name]?.trim();
	if (!value) throw new Error(`Environment variable ${name} isn't set`);
	return value;
}

function modelsUrl(api: string, baseUrl: string): string {
	const trimmed = baseUrl.trim().replace(/\/+$/, "");
	let parsed: URL;
	try {
		parsed = new URL(trimmed);
	} catch {
		throw new Error("Enter an http:// or https:// base URL.");
	}
	if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
		throw new Error("Enter an http:// or https:// base URL.");
	}
	if (api === "anthropic-messages") {
		return trimmed.endsWith("/v1") ? `${trimmed}/models` : `${trimmed}/v1/models`;
	}
	if (api === "google-generative-ai") {
		return /\/v1(beta)?$/.test(trimmed) ? `${trimmed}/models` : `${trimmed}/v1beta/models`;
	}
	return `${trimmed}/models`;
}

function authHeaders(api: string, key: string | undefined, authHeader: boolean): Record<string, string> {
	const headers: Record<string, string> = {};
	if (api === "anthropic-messages") {
		headers["anthropic-version"] = "2023-06-01";
		if (key) {
			if (authHeader) headers.Authorization = `Bearer ${key}`;
			else headers["x-api-key"] = key;
		}
		return headers;
	}
	if (api === "google-generative-ai") {
		if (key) {
			if (authHeader) headers.Authorization = `Bearer ${key}`;
			else headers["x-goog-api-key"] = key;
		}
		return headers;
	}
	if (key) headers.Authorization = `Bearer ${key}`;
	return headers;
}

function parseModels(api: string, body: unknown): DiscoveredModel[] {
	const seen = new Set<string>();
	const out: DiscoveredModel[] = [];
	const push = (id: unknown, name: unknown) => {
		if (typeof id !== "string") return;
		const cleanId = id.trim();
		if (!cleanId || seen.has(cleanId)) return;
		seen.add(cleanId);
		const model: DiscoveredModel = { id: cleanId };
		if (typeof name === "string" && name.trim() && name.trim() !== cleanId) {
			model.name = name.trim();
		}
		out.push(model);
	};

	const record = typeof body === "object" && body !== null ? (body as Record<string, unknown>) : undefined;
	if (api === "google-generative-ai") {
		const list = Array.isArray(record?.models) ? record.models : [];
		for (const item of list) {
			if (typeof item !== "object" || item === null) continue;
			const entry = item as Record<string, unknown>;
			const rawName = typeof entry.name === "string" ? entry.name.replace(/^models\//, "") : undefined;
			push(rawName, entry.displayName);
		}
	} else {
		const list = Array.isArray(record?.data) ? record.data : [];
		for (const item of list) {
			if (typeof item !== "object" || item === null) continue;
			const entry = item as Record<string, unknown>;
			push(entry.id, entry.display_name ?? entry.name);
		}
	}
	return out.sort((a, b) => a.id.localeCompare(b.id));
}

export async function fetchProviderModels(
	runtime: ModelRuntime | undefined,
	request: FetchModelsRequest,
	fetcher: typeof fetch = fetch,
): Promise<DiscoveredModel[]> {
	const url = modelsUrl(request.api, request.baseUrl);
	let key = request.apiKey?.trim() ? resolveEnvKey(request.apiKey.trim()) : undefined;
	if (!key && request.provider && runtime) {
		const result = await runtime.getAuth(request.provider);
		key = result?.auth.apiKey?.trim() || undefined;
	}
	const response = await fetcher(url, {
		headers: authHeaders(request.api, key, Boolean(request.authHeader)),
		signal: AbortSignal.timeout(FETCH_TIMEOUT_MS),
	});
	if (!response.ok) {
		throw new Error(`${url} answered ${response.status}`);
	}
	const body: unknown = await response.json();
	return parseModels(request.api, body);
}
