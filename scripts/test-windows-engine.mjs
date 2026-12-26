// Drive the same private pipe protocol as the Windows desktop, with real pi
// and the offline model provider from the engine tests.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as delay } from "node:timers/promises";

const dir = mkdtempSync(join(tmpdir(), "Piron native "));
const cli = resolve("extensions/node_modules/@earendil-works/pi-coding-agent/dist/bundle/cli.js");
const provider = resolve("extensions/tests/provider.ts");
const tools = join(dir, "GUI tools");

async function engine(test) {
    const child = spawn(resolve("target/debug/piron.exe"), ["engine"], {
        env: {
            ...process.env, PIRON_DIR: dir, PI_CODING_AGENT_DIR: dir,
            PI_OFFLINE: "1", PATH: dir + ";" + process.env.PATH,
            XDG_BIN_HOME: tools, CUA_DRIVER_RS_INSTALL_DIR: tools,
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
    // Only replace the network download. pi skips Node and Git prompts if its
    // own PowerShell inherits the desktop's redirected input.
    const installer = readFileSync("scripts/windows-pi-install.ps1", "utf8");
    const offline = `
        function Invoke-WebRequest([switch]$UseBasicParsing, $TimeoutSec, $Uri, $OutFile) {
            Set-Content $OutFile 'if ([Console]::IsInputRedirected) { exit 1 }; exit 0'
        }
    `;
    const setup = spawnSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", offline + installer], {
        env: { ...process.env, TEMP: dir, TMP: dir },
        encoding: "utf8",
        windowsHide: true,
        timeout: 30000,
    });
    assert.equal(setup.status, 0, setup.stderr || String(setup.error));
    assert.match(setup.stdout, /Checking pi's version/);

    writeFileSync(join(dir, "pi.cmd"), `@node "${cli}" --no-mcp --no-extensions --extension "${provider}" %*\r\n`);
    writeFileSync(join(dir, "auth.json"), '{"faux":{"type":"api_key","key":"offline"}}');
    writeFileSync(join(dir, "settings.json"), '{"defaultProvider":"faux","defaultModel":"deep"}');
    mkdirSync(tools);
    writeFileSync(join(tools, "fake.rs"), `
        fn main() {
            let args: Vec<_> = std::env::args().skip(1).collect();
            match args.join(" ").as_str() {
                "--version" => println!("cua-driver 1.0.0"),
                "pair --list" if !std::env::current_exe().unwrap().with_extension("paired").exists() =>
                    println!("No paired browsers"),
                "pair --list" => println!("Chrome"),
                "install --agent none --no-modify-path --wait-seconds 180" =>
                    std::fs::write(std::env::current_exe().unwrap().with_extension("paired"), "").unwrap(),
                _ => panic!("unexpected GUI command: {:?}", args),
            }
        }
    `);
    const build = spawnSync("rustc", ["fake.rs"], { cwd: tools, encoding: "utf8" });
    assert.equal(build.status, 0, build.stderr);
    let id;
    await engine(async call => {
        // Simulate both downloads after engine startup, outside its inherited PATH.
        const script = readFileSync("scripts/windows-gui-install.ps1", "utf8");
        const fake = `
            function Invoke-RestMethod([switch]$UseBasicParsing, $TimeoutSec, $Uri) {
                if ($Uri -eq 'https://opencode.ai/browse/install.ps1') {
                    return 'if ($args[0] -ne "--no-setup") { throw "unexpected browser setup" }; Copy-Item fake.exe browse.exe'
                }
                if ($Uri -eq 'https://cua.ai/driver/install.ps1') {
                    return 'param([switch]$NoConnect, [switch]$NoTest) if (!$NoConnect -or !$NoTest) { throw "unexpected Cua setup" }; Copy-Item fake.exe cua-driver.exe'
                }
                throw $Uri
            }
        `;
        for (const tool of ["browse", "cua-driver"]) {
            const install = spawnSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", fake + script], {
                cwd: tools, env: { ...process.env, PIRON_GUI_INSTALL: tool }, encoding: "utf8",
            });
            assert.equal(install.status, 0, install.stderr);
        }
        const status = await call("agent_tool_status");
        assert.equal(status.computer, "ready");
        assert.equal(status.browser, "unpaired");
        assert.deepEqual(await call("set_up_agent_tool", { tool: "browser" }), { done: "ready" });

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
