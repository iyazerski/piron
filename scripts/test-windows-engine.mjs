// Drive the same private pipe protocol as the Windows desktop, with real pi
// and the offline model provider from the engine tests.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as delay } from "node:timers/promises";

const dir = mkdtempSync(join(tmpdir(), "Piron native "));
const cli = resolve("extensions/node_modules/@earendil-works/pi-coding-agent/dist/bundle/cli.js");
const provider = resolve("extensions/tests/provider.ts");

async function engine(test) {
    const child = spawn(resolve("target/debug/piron.exe"), ["engine"], {
        env: {
            ...process.env, PIRON_DIR: dir, PI_CODING_AGENT_DIR: dir,
            PI_OFFLINE: "1", PATH: dir + ";" + process.env.PATH,
        },
        stdio: ["pipe", "pipe", "inherit"],
        timeout: 60000,
    });
    const exited = once(child, "exit");
    const lines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
    async function call(call, args = {}) {
        child.stdin.write(JSON.stringify({ id: 1, call, args }) + "\n");
        const result = JSON.parse((await lines.next()).value);
        assert.equal(result.error, undefined);
        return result.ok;
    }
    try {
        assert.equal((await lines.next()).value, "", "engine did not start");
        await test(call);
    } finally {
        child.stdin.end();
        assert.equal((await exited)[0], 0);
    }
}

try {
    writeFileSync(join(dir, "pi.cmd"), `@node "${cli}" --no-mcp --no-extensions --extension "${provider}" %*\r\n`);
    writeFileSync(join(dir, "auth.json"), '{"faux":{"type":"api_key","key":"offline"}}');
    writeFileSync(join(dir, "settings.json"), '{"defaultProvider":"faux","defaultModel":"deep"}');
    let id;
    await engine(async call => {
        const chat = await call("create_chat", { project: dir, prompt: "hi", model: "faux/deep" });
        assert.equal(chat.sendError, undefined);
        id = chat.chatId;
        for (let i = 0; i < 100; i++) {
            const [row] = (await call("list_chats")).chats;
            if (row?.status === "idle" && row.firstPrompt === "hi") return;
            await delay(200);
        }
        assert.fail("pi did not finish the turn");
    });
    await engine(async call => {
        const [chat] = (await call("list_chats")).chats;
        assert.equal(chat.id, id);
        assert.equal(chat.firstPrompt, "hi");
    });
} finally {
    rmSync(dir, { recursive: true, force: true, maxRetries: 3 });
}
