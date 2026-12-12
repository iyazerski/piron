#!/usr/bin/env bun
/**
 * Show how often agents break the tool rules at each context size, to check where they drift.
 *
 *   bun scripts/context-stats.ts [days|session-id|path.jsonl]
 *
 * Defaults to all sessions. Shell classification is heuristic, not a count of every read or edit.
 * Context is the prompt size of the calling message, including cache reads and writes.
 * Splitting by the previous same-kind call helps distinguish habit from context drift.
 *
 * Environment:
 *   PI_CODING_AGENT_DIR  pi's agent directory (default: ~/.pi/agent)
 */
import { recordedCalls, sessionFiles, type RecordedCall } from "../lib/session-calls.ts";

type Kind = "edit" | "read" | "search";

interface Call {
	kind: Kind;
	broke: boolean;
	context: number;
	session: string;
	model: string;
	message: number;
	afterCompaction: boolean;
}

const KINDS: Kind[] = ["edit", "read", "search"];
const BUCKETS = [0, 25e3, 50e3, 75e3, 100e3, 125e3, 150e3, 200e3, 250e3, Number.POSITIVE_INFINITY];
const COMPACTION_WINDOW = 40;

function classifyCall(call: RecordedCall): { kind: Kind; broke: boolean }[] {
	if (call.name === "edit" || call.name === "read") return [{ kind: call.name, broke: false }];
	if (call.name !== "bash" || typeof call.arguments.command !== "string") return [];
	const cmd = call.arguments.command;
	const events: { kind: Kind; broke: boolean }[] = [];
	if (/(?:^|[;&|\n])\s*(?:sed|perl)\s+-[0-9a-zA-Z]*i\b/.test(cmd)) events.push({ kind: "edit", broke: true });
	if (/^(?:cd\s+\S+\s*(?:&&|;)\s*)?(?:cat\s+(?!<<)[^\s|<>-]|head\s|sed\s+-n\s+['"]?\d)/.test(cmd.trim())) events.push({ kind: "read", broke: true });
	for (const match of cmd.matchAll(/(?:^|[;&|\n])\s*(rg|fd|grep|find)\b/g)) {
		events.push({ kind: "search", broke: match[1] === "grep" || match[1] === "find" });
	}
	return events;
}

async function loadCalls(files: string[]): Promise<Call[]> {
	const calls: Call[] = [];
	for (const file of files) {
		for await (const call of recordedCalls(file)) {
			if (!call.context) continue;
			for (const event of classifyCall(call)) {
				calls.push({ ...event, context: call.context, session: file, model: call.model, message: call.message, afterCompaction: call.afterCompaction });
			}
		}
	}
	return calls;
}

function rate(calls: Call[]): string {
	if (calls.length === 0) return "-".padStart(6).padEnd(14);
	const broke = calls.filter((call) => call.broke).length;
	return `${((100 * broke) / calls.length).toFixed(1)}%`.padStart(6).concat(` (${calls.length})`).padEnd(14);
}

function bucketLabel(index: number): string {
	const upper = BUCKETS[index + 1];
	return `${BUCKETS[index] / 1e3}k-${upper === Number.POSITIVE_INFINITY ? "" : `${upper / 1e3}k`}`;
}

function printByContext(calls: Call[]): void {
	console.log("\nBreak rate by context size, as rate (calls):");
	console.log("context".padEnd(11), "sessions".padStart(8), ...KINDS.map((kind) => kind.padStart(6).padEnd(14)));
	for (let i = 0; i < BUCKETS.length - 1; i++) {
		const inBucket = calls.filter((call) => call.context >= BUCKETS[i] && call.context < BUCKETS[i + 1]);
		const sessions = new Set(inBucket.map((call) => call.session)).size;
		console.log(
			bucketLabel(i).padEnd(11),
			String(sessions).padStart(8),
			...KINDS.map((kind) => rate(inBucket.filter((call) => call.kind === kind))),
		);
	}
}

function printWithinSessions(calls: Call[]): void {
	const long = new Set(calls.filter((call) => call.context >= 150e3).map((call) => call.session));
	console.log(`\nSame ${long.size} sessions that reach 150k: <75k, 75k-150k, >=150k`);
	for (const kind of KINDS) {
		const own = calls.filter((call) => long.has(call.session) && call.kind === kind);
		const parts = [
			own.filter((call) => call.context < 75e3),
			own.filter((call) => call.context >= 75e3 && call.context < 150e3),
			own.filter((call) => call.context >= 150e3),
		];
		console.log(kind.padEnd(7), ...parts.map(rate));
	}
}

function printAroundCompaction(calls: Call[]): void {
	const before: Call[] = [];
	const after: Call[] = [];
	let compacted = 0;
	for (const own of Map.groupBy(calls, call => call.session).values()) {
		const first = own.find(call => call.afterCompaction);
		if (!first) continue;
		compacted++;
		for (const call of own) {
			if (!call.afterCompaction && call.message >= first.message - COMPACTION_WINDOW) before.push(call);
			else if (call.afterCompaction && call.message < first.message + COMPACTION_WINDOW) after.push(call);
		}
	}
	console.log(`\n${compacted} compacted sessions: ${COMPACTION_WINDOW} messages before and after the first compaction`);
	for (const kind of KINDS) {
		console.log(kind.padEnd(7), "before", rate(before.filter(call => call.kind === kind)), "after", rate(after.filter(call => call.kind === kind)));
	}
}

function printHabit(calls: Call[]): void {
	const byModel = Object.entries(Object.groupBy(calls, (call) => call.model));
	const [model, own = []] = byModel.sort((a, b) => (b[1]?.length ?? 0) - (a[1]?.length ?? 0))[0] ?? [];
	if (!model) return;
	console.log(`\n${model} only: break rate by the previous same-kind call, at <100k, 100k-175k, >=175k`);
	for (const kind of ["edit", "read"] as Kind[]) {
		const previous = new Map<string, boolean>();
		const groups = { broke: [[], [], []] as Call[][], followed: [[], [], []] as Call[][] };
		for (const call of own.filter((candidate) => candidate.kind === kind)) {
			const last = previous.get(call.session);
			previous.set(call.session, call.broke);
			if (last === undefined) continue;
			const bucket = call.context < 100e3 ? 0 : call.context < 175e3 ? 1 : 2;
			groups[last ? "broke" : "followed"][bucket].push(call);
		}
		console.log(`${kind}, previous broke`.padEnd(26), ...groups.broke.map(rate));
		console.log(`${kind}, previous followed`.padEnd(26), ...groups.followed.map(rate));
	}
}

const selector = process.argv[2] ?? "Infinity";
const calls = await loadCalls(await sessionFiles(selector));
const sessions = new Set(calls.map((call) => call.session)).size;
console.log(`${calls.length} classified calls from ${sessions} sessions (${selector})`);
printByContext(calls);
printWithinSessions(calls);
printAroundCompaction(calls);
printHabit(calls);
