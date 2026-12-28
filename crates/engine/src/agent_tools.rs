use std::fmt;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use semver::Version;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::process::Command;

use crate::settings::{GuiMode, Settings};
use piron_pi::packages::Installation;

/// Cua Driver's permission guide waits for the user to flip both switches.
const SETUP_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const PROBE_TIMEOUT: Duration = Duration::from_secs(30);
const BROWSE_STORE: &str =
    "https://chromewebstore.google.com/detail/mfnicocicmmlkpjnaffgihfjhdgjkdjg";
const WEB_ACCESS_PACKAGE: &str = "pi-web-access";
const WEB_ACCESS_SOURCE: &str = "npm:pi-web-access";
const WEB_ACCESS_REGISTRY: &str = "https://registry.npmjs.org/pi-web-access/latest";

const BROWSER_PAIRING_CODE: bool = cfg!(target_os = "linux");
const COMPUTER_USE: bool = cfg!(any(target_os = "macos", windows));
const CHECK_FAILED: &str = "Couldn't check for updates";

struct SearchTool {
    binary: &'static str,
    repo: &'static str,
    tag_prefix: &'static str,
    asset_prefix: &'static str,
}

const SEARCH_TOOLS: [SearchTool; 2] = [
    SearchTool {
        binary: "rg",
        repo: "BurntSushi/ripgrep",
        tag_prefix: "",
        asset_prefix: "ripgrep-",
    },
    SearchTool {
        binary: "fd",
        repo: "sharkdp/fd",
        tag_prefix: "v",
        asset_prefix: "fd-v",
    },
];

/// Ensure `rg` and `fd` are available in pi's managed `bin/` folder when not already on `PATH`.
/// Terminal pi downloads them in interactive mode, not RPC mode, so Piron runs this on engine start.
pub async fn ensure_search_tools(agent_dir: PathBuf) {
    if is_offline() {
        return;
    }
    let Some(target) = search_tool_target() else {
        return;
    };
    let bin_dir = agent_dir.join("bin");
    let run_one = |tool: &'static SearchTool| {
        let bin_dir = &bin_dir;
        async move {
            if let Err(e) = ensure_search_tool(tool, bin_dir, target).await {
                eprintln!("installing {}: {e:#}", tool.binary);
            }
        }
    };
    tokio::join!(run_one(&SEARCH_TOOLS[0]), run_one(&SEARCH_TOOLS[1]));
}

fn is_offline() -> bool {
    std::env::var("PI_OFFLINE")
        .is_ok_and(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
}

const fn search_tool_target() -> Option<&'static str> {
    if cfg!(all(windows, target_arch = "x86_64")) {
        Some("x86_64-pc-windows-msvc")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("aarch64-apple-darwin")
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some("x86_64-apple-darwin")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("x86_64-unknown-linux-musl")
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some("aarch64-unknown-linux-musl")
    } else {
        None
    }
}

fn parse_github_release_tag(redirect_url: &str) -> Option<String> {
    let (_, rest) = redirect_url.split_once("/releases/tag/")?;
    let raw = rest.split(['?', '#']).next()?.trim().trim_end_matches('/');
    if raw.is_empty() || raw.contains('/') {
        return None;
    }
    let version = raw.strip_prefix('v').unwrap_or(raw);
    (!version.is_empty()).then(|| version.to_owned())
}

fn search_tool_url(tool: &SearchTool, version: &str, target: &str) -> (String, String) {
    let archive = if cfg!(windows) { "zip" } else { "tar.gz" };
    let asset = format!("{}{version}-{target}.{archive}", tool.asset_prefix);
    let url = format!(
        "https://github.com/{}/releases/download/{}{version}/{asset}",
        tool.repo, tool.tag_prefix
    );
    (asset, url)
}

async fn ensure_search_tool(tool: &SearchTool, bin_dir: &Path, target: &str) -> Result<()> {
    let binary = format!("{}{}", tool.binary, std::env::consts::EXE_SUFFIX);
    let destination = bin_dir.join(&binary);
    if which::which(&destination).is_ok() || which::which_global(&binary).is_ok() {
        return Ok(());
    }
    // Newer fd releases dropped macOS x86_64 binaries; match pi's pinned version.
    let version = if tool.binary == "fd" && target == "x86_64-apple-darwin" {
        "10.3.0".to_owned()
    } else {
        let latest = format!("https://github.com/{}/releases/latest", tool.repo);
        let redirect = run(Command::new("curl").args([
            "-fsSI",
            "-o",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
            "-w",
            "%{redirect_url}",
            "--max-time",
            "15",
            &latest,
        ]))
        .await
        .with_context(|| format!("resolving latest {} release", tool.repo))?;
        parse_github_release_tag(&redirect)
            .with_context(|| format!("unexpected redirect for {}: {redirect:?}", tool.repo))?
    };

    let (asset, url) = search_tool_url(tool, &version, target);
    std::fs::create_dir_all(bin_dir).with_context(|| format!("creating {}", bin_dir.display()))?;
    let work = tempfile::tempdir_in(bin_dir).context("creating temp dir")?;
    let archive = work.path().join(&asset);
    run(Command::new("curl")
        .args(["-fsSL", "--max-time", "120", &url, "-o"])
        .arg(&archive))
    .await
    .with_context(|| format!("downloading {asset}"))?;

    let extract = work.path().join("extract");
    std::fs::create_dir(&extract).context("creating extract dir")?;
    // Windows ships bsdtar. Git Bash's tar may come first on PATH and can't unpack ZIP.
    #[cfg(windows)]
    let tar = PathBuf::from(std::env::var_os("SystemRoot").context("missing SystemRoot")?)
        .join("System32/tar.exe");
    #[cfg(unix)]
    let tar = "tar";
    run(Command::new(tar)
        .arg("-xf")
        .arg(&archive)
        .arg("-C")
        .arg(&extract))
    .await
    .with_context(|| format!("extracting {asset}"))?;

    let found = walkdir::WalkDir::new(&extract)
        .into_iter()
        .flatten()
        .find(|entry| entry.file_type().is_file() && entry.file_name() == binary.as_str())
        .map(walkdir::DirEntry::into_path)
        .with_context(|| format!("{} not found inside {asset}", tool.binary))?;
    #[cfg(unix)]
    std::fs::set_permissions(&found, std::fs::Permissions::from_mode(0o755))
        .with_context(|| format!("marking {} executable", tool.binary))?;
    std::fs::rename(&found, destination)
        .with_context(|| format!("installing {} into {}", tool.binary, bin_dir.display()))?;
    Ok(())
}

pub fn pi_options(dir: &Path, settings: &Settings) -> (Vec<PathBuf>, Vec<(String, String)>) {
    // Job results must still reach the chat after the user disables new jobs.
    let mut extensions = vec![dir.join("chat.js")];
    let mut env = vec![piron_pi::models::context_window_env(
        settings.context_window_limit,
    )];
    if !settings.background_jobs {
        env.push(("PIRON_BACKGROUND_JOBS".to_owned(), "0".to_owned()));
    }
    if settings.codemode_only {
        extensions.push(dir.join("codemode-only.js"));
    }
    if settings.second_opinion {
        extensions.push(dir.join("second-opinion.js"));
        if !settings.chat_models.is_empty() {
            env.push((
                "PIRON_CHAT_MODELS".to_owned(),
                settings.chat_models.join(","),
            ));
        }
    }
    let mut gui = Vec::new();
    for (enabled, role, command, key) in [
        (settings.browser_use, "browser", "browse", "PIRON_BROWSE"),
        (
            settings.computer_use && COMPUTER_USE,
            "computer",
            "cua-driver",
            "PIRON_CUA_DRIVER",
        ),
    ] {
        if !enabled {
            continue;
        }
        // The parent PATH predates installation. Both MCP modes need the exact
        // executable we probed, not a similarly named program in the project.
        if cfg!(windows) {
            let Ok(path) = gui_program(command) else {
                continue;
            };
            env.push((key.to_owned(), path.to_string_lossy().into_owned()));
        }
        gui.push(role);
    }
    if !gui.is_empty() {
        extensions.push(dir.join("gui.js"));
        env.push(("PIRON_GUI_TOOLS".to_owned(), gui.join(",")));
        if settings.gui_mode == GuiMode::Subagent {
            env.push(("PIRON_GUI_MODE".to_owned(), "subagent".to_owned()));
            if let Some(model) = &settings.gui_model {
                env.push(("PIRON_GUI_MODEL".to_owned(), model.clone()));
            }
            if let Some(thinking) = &settings.gui_thinking {
                env.push(("PIRON_GUI_THINKING".to_owned(), thinking.clone()));
            }
        }
    }
    (extensions, env)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentTool {
    Web,
    Browser,
    Computer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Missing,
    /// Installed in pi's packages, but its extension is disabled in pi's settings.
    Disabled,
    NeedsPermissions,
    /// browse is installed, but no browser has added its extension, so its tools can't run yet.
    Unpaired,
    Ready,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolErrors {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub computer: Option<String>,
}

impl ToolErrors {
    fn is_empty(&self) -> bool {
        self.web.is_none() && self.browser.is_none() && self.computer.is_none()
    }
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStatuses {
    pub browser_pairing_code: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web: Option<Status>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser: Option<Status>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub computer: Option<Status>,
    #[serde(skip_serializing_if = "ToolErrors::is_empty")]
    pub errors: ToolErrors,
}

/// Check every agent tool independently so one failing probe doesn't hide the others.
pub async fn statuses(ctx: &Installation) -> ToolStatuses {
    let mut out = ToolStatuses {
        browser_pairing_code: BROWSER_PAIRING_CODE,
        ..ToolStatuses::default()
    };
    let (web, browser, computer) = tokio::join!(
        AgentTool::Web.status(ctx),
        AgentTool::Browser.status(ctx),
        AgentTool::Computer.status(ctx),
    );

    fn split(result: Result<Status>) -> (Option<Status>, Option<String>) {
        match result {
            Ok(status) => (Some(status), None),
            Err(e) => (None, Some(format!("{e:#}"))),
        }
    }
    (out.web, out.errors.web) = split(web);
    (out.browser, out.errors.browser) = split(browser);
    if COMPUTER_USE {
        (out.computer, out.errors.computer) = split(computer);
    }
    out
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheck {
    pub installed: Option<String>,
    pub available: Option<String>,
    pub error: Option<String>,
}

impl UpdateCheck {
    fn new(installed: Option<String>, available: Result<Option<String>>) -> Self {
        let (available, error) = match available {
            Ok(available) => (available, None),
            Err(e) => (None, Some(format!("{e:#}"))),
        };
        Self {
            installed,
            available,
            error,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum UpdateOutcome {
    Done {
        version: Option<String>,
        status: Status,
    },
    Failed {
        error: String,
        log: Option<String>,
    },
}

/// How a setup ended. A failure keeps the command's output for the user to copy, not to read inline.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Setup {
    Done(Status),
    /// The user adds browse's extension from `url` and enters `code` there, which stays good for
    /// 10 minutes.
    Pair {
        code: String,
        url: String,
    },
    Failed {
        error: String,
        log: Option<String>,
    },
}

#[derive(Debug)]
struct CommandFailed {
    status: ExitStatus,
    log: String,
}

impl fmt::Display for CommandFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.status.code() {
            Some(code) => write!(f, "it exited with code {code}"),
            None => write!(f, "it was stopped by a signal"),
        }
    }
}

impl std::error::Error for CommandFailed {}

#[derive(Deserialize)]
struct Permissions {
    accessibility: Option<bool>,
    screen_recording: Option<bool>,
    status: Option<String>,
    reason: Option<String>,
    refusal: Option<PermissionsRefusal>,
}

#[derive(Deserialize)]
struct PermissionsRefusal {
    message: Option<String>,
}

fn parse_cua_permissions(output: &str) -> Result<Status> {
    let granted: Permissions =
        serde_json::from_str(output).context("reading cua-driver's permissions")?;
    if let (Some(accessibility), Some(screen_recording)) =
        (granted.accessibility, granted.screen_recording)
    {
        return Ok(if accessibility && screen_recording {
            Status::Ready
        } else {
            Status::NeedsPermissions
        });
    }
    if granted.status.as_deref() == Some("unknown") {
        // When CuaDriver.app hasn't been granted permissions yet (or isn't answering its
        // socket), `cua-driver permissions status --json` exits 0 with `status: "unknown"`
        // and no boolean fields, and recommends `cua-driver permissions grant`.
        return Ok(Status::NeedsPermissions);
    }
    if let Some(message) = granted
        .refusal
        .and_then(|refusal| refusal.message)
        .or(granted.reason)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
    {
        bail!("{message}");
    }
    bail!("reading cua-driver's permissions: missing accessibility or screen_recording");
}

#[derive(Deserialize)]
struct CuaUpdateCheck {
    current_version: String,
    latest_version: Option<String>,
    update_available: bool,
    error: Option<String>,
}

fn gui_program(command: &str) -> Result<PathBuf> {
    if command == "cua-driver" && !COMPUTER_USE {
        bail!("Computer use requires macOS or native Windows");
    }
    #[cfg(not(windows))]
    return Ok(which::which_global(command)?);

    #[cfg(windows)]
    {
        let exe = format!("{command}.exe");
        if let Ok(path) = which::which_global(&exe) {
            return Ok(path);
        }
        // Match the installers' per-user defaults and overrides without waiting for a restart.
        let absolute = |name| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
        };
        let dir = match command {
            "browse" => absolute("XDG_BIN_HOME")
                .or_else(|| absolute("USERPROFILE").map(|p| p.join(".local/bin"))),
            "cua-driver" => absolute("CUA_DRIVER_RS_INSTALL_DIR").or_else(|| {
                absolute("LOCALAPPDATA").map(|p| p.join("Programs/Cua/cua-driver/bin"))
            }),
            _ => None,
        };
        dir.map(|p| p.join(exe))
            .filter(|p| p.is_file())
            .context("executable not found")
    }
}

impl AgentTool {
    pub async fn status(self, ctx: &Installation) -> Result<Status> {
        match self {
            Self::Web => Ok(web_status(&ctx.agent_dir)),
            Self::Browser => {
                let Ok(program) = gui_program("browse") else {
                    return Ok(Status::Missing);
                };
                let paired = run_for(
                    Command::new(program).args(["pair", "--list"]),
                    PROBE_TIMEOUT,
                )
                .await
                .context("browse couldn't list its paired browsers")?;
                Ok(if paired.starts_with("No paired browsers") {
                    Status::Unpaired
                } else {
                    Status::Ready
                })
            }
            Self::Computer => {
                let Ok(program) = gui_program("cua-driver") else {
                    return Ok(Status::Missing);
                };
                if cfg!(windows) {
                    run_for(Command::new(program).arg("--version"), PROBE_TIMEOUT)
                        .await
                        .context("cua-driver couldn't start")?;
                    return Ok(Status::Ready);
                }
                let output = run_for(
                    Command::new(program).args(["permissions", "status", "--json"]),
                    PROBE_TIMEOUT,
                )
                .await
                .context("cua-driver couldn't check its permissions")?;
                parse_cua_permissions(&output)
            }
        }
    }

    pub async fn set_up(self, ctx: &Installation) -> Setup {
        match self.try_set_up(ctx).await {
            Ok(setup) => setup,
            Err(e) => {
                let (error, log) = failure_parts(e);
                Setup::Failed { error, log }
            }
        }
    }

    async fn try_set_up(self, ctx: &Installation) -> Result<Setup> {
        let command = match self {
            Self::Web => {
                let mut status = web_status(&ctx.agent_dir);
                if status == Status::Missing {
                    run(&mut ctx.install(WEB_ACCESS_SOURCE)?)
                        .await
                        .context("pi install npm:pi-web-access failed")?;
                    status = web_status(&ctx.agent_dir);
                }
                if status == Status::Missing {
                    bail!(
                        "pi-web-access finished installing, but it wasn't found in pi's settings."
                    );
                }
                return Ok(Setup::Done(status));
            }
            Self::Browser => "browse",
            Self::Computer if COMPUTER_USE => "cua-driver",
            Self::Computer => bail!("Computer use requires macOS or native Windows"),
        };
        if gui_program(command).is_err() {
            #[cfg(windows)]
            let mut installer = {
                let mut cmd = piron_process::windows::powershell(include_str!(
                    "../../../scripts/windows-gui-install.ps1"
                ))?;
                cmd.env("PIRON_GUI_INSTALL", command);
                cmd
            };
            #[cfg(unix)]
            let mut installer = {
                let mut cmd = Command::new("/bin/bash");
                cmd.args(["-c", if self == Self::Browser {
                    "curl -fsSL https://opencode.ai/browse/install | bash -s -- --agent none --no-wait --no-open"
                } else {
                    "curl -fsSL https://cua.ai/driver/install.sh | bash"
                }]);
                cmd
            };
            run(&mut installer)
                .await
                .with_context(|| format!("{command}'s installer failed"))?;
        }
        let Ok(program) = gui_program(command) else {
            bail!(
                "{command} installed, but it isn't on PATH. Add its folder to PATH, then restart Piron."
            );
        };
        let status = match self.status(ctx).await? {
            Status::NeedsPermissions => {
                run(Command::new(program).args(["permissions", "grant"]))
                    .await
                    .context("cua-driver couldn't ask for Accessibility and Screen Recording")?;
                self.status(ctx).await?
            }
            // In WSL, the browser runs on Windows, where browse can't find or open it. Its
            // extension still reaches the relay inside WSL, which forwards localhost.
            Status::Unpaired if BROWSER_PAIRING_CODE => {
                let output =
                    match run(Command::new(program).args(["pair", "--wait-seconds", "0"])).await {
                        Ok(stdout) => stdout,
                        // With no time to wait, it can't confirm the pairing, so it exits with 1.
                        Err(e) => e.downcast::<CommandFailed>()?.log,
                    };
                let code = output
                    .lines()
                    .find_map(|line| line.strip_prefix("Pairing code: "));
                return Ok(match code {
                    Some(code) => Setup::Pair {
                        code: code.trim().to_owned(),
                        url: BROWSE_STORE.to_owned(),
                    },
                    None => Setup::Failed {
                        error: "browse didn't print a pairing code".to_owned(),
                        log: Some(output),
                    },
                });
            }
            Status::Unpaired => {
                let paired = run(Command::new(program).args([
                    "install",
                    "--agent",
                    "none",
                    "--no-modify-path",
                    "--wait-seconds",
                    "180",
                ]))
                .await;
                let status = self.status(ctx).await?;
                if status == Status::Unpaired {
                    paired.context(
                        "no browser connected in time. Add the browse extension in your browser, then try again",
                    )?;
                }
                status
            }
            other => other,
        };
        Ok(Setup::Done(status))
    }

    async fn installed_version(self, ctx: &Installation) -> Option<String> {
        match self {
            Self::Web => find_web_package(&ctx.agent_dir)?.version(&ctx.agent_dir),
            Self::Browser => cli_version("browse").await,
            Self::Computer => cli_version("cua-driver").await,
        }
    }

    pub async fn check_update(self, ctx: &Installation, force: bool) -> UpdateCheck {
        match self {
            Self::Web => check_web_update(&ctx.agent_dir).await,
            Self::Browser => {
                let Ok(program) = gui_program("browse") else {
                    return UpdateCheck::default();
                };
                let installed = cli_version_of(&program, "browse").await;
                let output = run_for(
                    Command::new(&program).args(["update", "--check"]),
                    PROBE_TIMEOUT,
                )
                .await
                .context(CHECK_FAILED);
                let available = output.map(|output| {
                    parse_browse_available(&output)
                        .filter(|next| installed.as_deref() != Some(next.as_str()))
                });
                UpdateCheck::new(installed, available)
            }
            Self::Computer => {
                let Ok(program) = gui_program("cua-driver") else {
                    return UpdateCheck::default();
                };
                let installed = cli_version_of(&program, "cua-driver").await;
                let mut cmd = Command::new(&program);
                cmd.args(["check-update", "--json"]);
                if force {
                    cmd.arg("--no-cache");
                }
                let output = run_for(&mut cmd, PROBE_TIMEOUT).await.context(CHECK_FAILED);
                let check = match output.and_then(|output| read_check::<CuaUpdateCheck>(&output)) {
                    Ok(check) => check,
                    Err(e) => return UpdateCheck::new(installed, Err(e)),
                };
                let current = normalize_version(&check.current_version)
                    .map(str::to_owned)
                    .or(installed);
                let error = check
                    .error
                    .map(|e| e.trim().to_owned())
                    .filter(|e| !e.is_empty());
                let available = check
                    .update_available
                    .then_some(check.latest_version)
                    .flatten()
                    .and_then(|v| normalize_version(&v).map(str::to_owned))
                    .filter(|next| current.as_deref() != Some(next.as_str()));
                UpdateCheck {
                    installed: current,
                    available,
                    error,
                }
            }
        }
    }

    pub async fn update(self, ctx: &Installation) -> UpdateOutcome {
        match self.try_update(ctx).await {
            Ok(outcome) => outcome,
            Err(e) => {
                let (error, log) = failure_parts(e);
                UpdateOutcome::Failed { error, log }
            }
        }
    }

    async fn try_update(self, ctx: &Installation) -> Result<UpdateOutcome> {
        match self {
            Self::Web => {
                let pkg = installed_web_package(&ctx.agent_dir)
                    .context("pi-web-access isn't installed")?;
                run(&mut ctx.update(&pkg.source)?)
                    .await
                    .context("pi-web-access update failed")?;
            }
            Self::Browser => {
                let program = gui_program("browse").context("browse isn't installed")?;
                run(Command::new(&program).arg("update"))
                    .await
                    .context("browse update failed")?;
            }
            Self::Computer => {
                let program = gui_program("cua-driver").context("cua-driver isn't installed")?;
                run(Command::new(&program).args(["update", "--apply"]))
                    .await
                    .context("cua-driver update failed")?;
            }
        }
        let version = self.installed_version(ctx).await;
        let status = self.status(ctx).await?;
        Ok(UpdateOutcome::Done { version, status })
    }
}

fn failure_parts(mut e: anyhow::Error) -> (String, Option<String>) {
    // The log has the command's own words, so only the failing step is shown in `error`.
    match e.downcast_mut::<CommandFailed>() {
        Some(failed) => {
            let log = std::mem::take(&mut failed.log);
            (e.to_string(), Some(log))
        }
        None => (format!("{e:#}"), None),
    }
}

async fn cli_version(command: &str) -> Option<String> {
    let program = gui_program(command).ok()?;
    cli_version_of(&program, command).await
}

async fn cli_version_of(program: &Path, command: &str) -> Option<String> {
    let output = run_for(Command::new(program).arg("--version"), PROBE_TIMEOUT)
        .await
        .ok()?;
    parse_version(command, &output)
}

struct WebPackage {
    source: String,
    kind: WebPackageKind,
    enabled: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum WebPackageKind {
    Npm { pinned: bool },
    Git { rel_path: PathBuf },
}

impl WebPackage {
    fn package_json(&self, agent_dir: &Path) -> PathBuf {
        match &self.kind {
            WebPackageKind::Npm { .. } => agent_dir
                .join("npm/node_modules")
                .join(WEB_ACCESS_PACKAGE)
                .join("package.json"),
            WebPackageKind::Git { rel_path } => {
                agent_dir.join("git").join(rel_path).join("package.json")
            }
        }
    }

    fn version(&self, agent_dir: &Path) -> Option<String> {
        let content = std::fs::read_to_string(self.package_json(agent_dir)).ok()?;
        let json: Value = serde_json::from_str(&content).ok()?;
        normalize_version(json.get("version")?.as_str()?).map(str::to_owned)
    }
}

fn installed_web_package(agent_dir: &Path) -> Option<WebPackage> {
    find_web_package(agent_dir).filter(|pkg| pkg.package_json(agent_dir).is_file())
}

fn web_status(agent_dir: &Path) -> Status {
    let Some(pkg) = installed_web_package(agent_dir) else {
        return Status::Missing;
    };
    if pkg.enabled {
        Status::Ready
    } else {
        Status::Disabled
    }
}

async fn check_web_update(agent_dir: &Path) -> UpdateCheck {
    let Some(pkg) = installed_web_package(agent_dir) else {
        return UpdateCheck::default();
    };
    let installed = pkg.version(agent_dir);
    if !matches!(pkg.kind, WebPackageKind::Npm { pinned: false }) {
        return UpdateCheck::new(installed, Ok(None));
    }
    let available = newer_web_version(installed.as_deref()).await;
    UpdateCheck::new(installed, available)
}

async fn newer_web_version(installed: Option<&str>) -> Result<Option<String>> {
    #[derive(Deserialize)]
    struct RegistryLatest {
        version: String,
    }
    let body = run(Command::new("curl").args([
        "-fsSL",
        "-H",
        "Accept: application/json",
        "--max-time",
        "30",
        WEB_ACCESS_REGISTRY,
    ]))
    .await
    .context(CHECK_FAILED)?;
    let latest: RegistryLatest = read_check(&body)?;
    Ok(normalize_version(&latest.version)
        .filter(|next| installed.is_none_or(|current| is_newer_semver(next, current)))
        .map(str::to_owned))
}

fn read_check<T: DeserializeOwned>(output: &str) -> Result<T> {
    serde_json::from_str(output).context("Couldn't read update check")
}

fn is_newer_semver(candidate: &str, current: &str) -> bool {
    match (Version::parse(candidate), Version::parse(current)) {
        (Ok(next), Ok(cur)) => next > cur,
        _ => candidate != current,
    }
}

fn find_web_package(agent_dir: &Path) -> Option<WebPackage> {
    let raw = std::fs::read_to_string(agent_dir.join("settings.json")).ok()?;
    let settings: Value = serde_json::from_str(&raw).ok()?;
    let packages = settings.get("packages")?.as_array()?;
    for entry in packages {
        let (source, extensions) = match entry {
            Value::String(source) => (source.as_str(), None),
            Value::Object(map) => (
                map.get("source").and_then(Value::as_str)?,
                map.get("extensions").and_then(Value::as_array),
            ),
            _ => continue,
        };
        let Some(kind) = parse_web_access_source(source) else {
            continue;
        };
        let enabled = extensions.is_none_or(|patterns| web_extension_enabled(patterns));
        return Some(WebPackage {
            source: source.to_owned(),
            kind,
            enabled,
        });
    }
    None
}

fn parse_web_access_source(source: &str) -> Option<WebPackageKind> {
    if let Some(spec) = source.strip_prefix("npm:") {
        let spec = spec.trim();
        if spec == WEB_ACCESS_PACKAGE {
            return Some(WebPackageKind::Npm { pinned: false });
        }
        if let Some(version) = spec.strip_prefix(&format!("{WEB_ACCESS_PACKAGE}@")) {
            let pinned = Version::parse(version.trim().trim_start_matches('v')).is_ok();
            return Some(WebPackageKind::Npm { pinned });
        }
        return None;
    }
    let source = source.strip_prefix("git:").unwrap_or(source).trim();
    let without_scheme = source
        .strip_prefix("https://")
        .or_else(|| source.strip_prefix("http://"))
        .or_else(|| source.strip_prefix("ssh://"))
        .unwrap_or(source);
    // Strip a trailing `@ref` without touching `git@host:...`.
    let without_ref = match without_scheme.rsplit_once('@') {
        Some((head, tail)) if !tail.contains('/') && !tail.contains(':') => head,
        _ => without_scheme,
    };
    let without_user = without_ref
        .split_once('@')
        .map_or(without_ref, |(_, rest)| rest);
    let trimmed = without_user.trim_end_matches('/');
    let normalized = trimmed
        .strip_suffix(".git")
        .unwrap_or(trimmed)
        .replacen(':', "/", 1);
    let last = normalized.rsplit('/').next()?;
    (last == WEB_ACCESS_PACKAGE).then(|| WebPackageKind::Git {
        rel_path: PathBuf::from(normalized),
    })
}

fn web_extension_enabled(patterns: &[Value]) -> bool {
    if patterns.is_empty() {
        return false;
    }
    let mut has_plain = false;
    let mut matched_plain = false;
    let mut excluded = false;
    let mut forced_on = false;
    let mut forced_off = false;
    for pat in patterns.iter().filter_map(Value::as_str) {
        if let Some(p) = pat.strip_prefix('!') {
            excluded |= matches_dist_pattern(p);
        } else if let Some(p) = pat.strip_prefix('+') {
            forced_on |= matches_dist_exact(p);
        } else if let Some(p) = pat.strip_prefix('-') {
            forced_off |= matches_dist_exact(p);
        } else {
            has_plain = true;
            matched_plain |= matches_dist_pattern(pat);
        }
    }
    let enabled = (!has_plain || matched_plain) && !excluded;
    (enabled || forced_on) && !forced_off
}

fn matches_dist_exact(pattern: &str) -> bool {
    let p = pattern.trim().trim_start_matches("./");
    matches!(p, "dist" | "dist/index.js")
}

fn matches_dist_pattern(pattern: &str) -> bool {
    let p = pattern.trim().trim_start_matches("./");
    glob::Pattern::new(p).is_ok_and(|pattern| {
        let options = glob::MatchOptions {
            require_literal_separator: true,
            ..Default::default()
        };
        ["dist", "index.js", "dist/index.js"]
            .iter()
            .any(|path| pattern.matches_with(path, options))
    })
}

fn normalize_version(raw: &str) -> Option<&str> {
    let v = raw.trim().trim_start_matches('v');
    (!v.is_empty()).then_some(v)
}

fn parse_version(command: &str, output: &str) -> Option<String> {
    let line = output.lines().find(|l| !l.trim().is_empty())?.trim();
    let rest = line.strip_prefix(command).map(str::trim).unwrap_or(line);
    let token = rest.split_whitespace().next()?;
    normalize_version(token).map(str::to_owned)
}

fn parse_browse_available(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("browse ")?;
        let version = rest
            .strip_suffix(" is available")
            .or_else(|| rest.split_once(" is available ").map(|(v, _)| v))?;
        normalize_version(version).map(str::to_owned)
    })
}

pub(crate) async fn run_package(mut command: Command, what: &str) -> Result<()> {
    run(&mut command)
        .await
        .map(drop)
        .map_err(|e| failure(e, what))
}

/// pi's own reason, which is its last line, such as `Error: Path does not exist: …`.
fn failure(e: anyhow::Error, what: &str) -> anyhow::Error {
    let reason = e
        .downcast_ref::<CommandFailed>()
        .and_then(|failed| failed.log.lines().rev().find(|l| !l.trim().is_empty()))
        .map(|line| line.trim().trim_start_matches("Error: "));
    match reason {
        Some(reason) => anyhow::anyhow!("{what}: {reason}"),
        None => anyhow::anyhow!("{what}: {e:#}"),
    }
}

async fn run(command: &mut Command) -> Result<String> {
    run_for(command, SETUP_TIMEOUT).await
}

async fn run_for(command: &mut Command, timeout: Duration) -> Result<String> {
    #[cfg(windows)]
    command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    let run = command.stdin(Stdio::null()).kill_on_drop(true).output();
    let output = tokio::time::timeout(timeout, run).await.with_context(|| {
        if timeout >= Duration::from_secs(60) {
            format!("it took over {} minutes", timeout.as_secs() / 60)
        } else {
            format!("it took over {} seconds", timeout.as_secs())
        }
    })??;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    if !output.status.success() {
        let both = format!("{stdout}{}", String::from_utf8_lossy(&output.stderr));
        return Err(CommandFailed {
            status: output.status,
            log: piron_process::plain(&both),
        }
        .into());
    }
    Ok(stdout)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{
        AgentTool, Installation, Status, WebPackageKind, find_web_package, parse_browse_available,
        parse_cua_permissions, parse_github_release_tag, parse_version, parse_web_access_source,
        web_status,
    };

    #[test]
    fn parses_tool_versions_and_browse_update_output() {
        assert_eq!(parse_version("browse", "0.3.0\n").as_deref(), Some("0.3.0"));
        assert_eq!(
            parse_version("cua-driver", "cua-driver 0.73.0\n").as_deref(),
            Some("0.73.0")
        );
        assert_eq!(
            parse_browse_available("browse 0.3.0 is up to date (stable channel).\n"),
            None
        );
        assert_eq!(
            parse_browse_available("browse 0.4.0 is available (running 0.3.0).\n").as_deref(),
            Some("0.4.0")
        );
    }

    #[test]
    fn inspects_web_access_package_status_and_version() {
        let dir = tempfile::tempdir().unwrap();
        let agent = dir.path();
        assert_eq!(web_status(agent), Status::Missing);

        // In settings.json, but package files are missing on disk.
        std::fs::write(
            agent.join("settings.json"),
            r#"{"packages":["npm:pi-web-access"]}"#,
        )
        .unwrap();
        assert_eq!(web_status(agent), Status::Missing);

        let pkg = agent.join("npm/node_modules/pi-web-access");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(pkg.join("package.json"), r#"{"version":"0.48.0"}"#).unwrap();
        assert_eq!(web_status(agent), Status::Ready);
        assert_eq!(
            find_web_package(agent)
                .and_then(|pkg| pkg.version(agent))
                .as_deref(),
            Some("0.48.0")
        );

        std::fs::write(
            agent.join("settings.json"),
            r#"{"packages":[{"source":"npm:pi-web-access","extensions":["-dist/index.js"]}]}"#,
        )
        .unwrap();
        assert_eq!(web_status(agent), Status::Disabled);

        std::fs::write(
            agent.join("settings.json"),
            r#"{"packages":[{"source":"npm:pi-web-access","extensions":["+dist/index.js"]}]}"#,
        )
        .unwrap();
        assert_eq!(web_status(agent), Status::Ready);

        std::fs::write(
            agent.join("settings.json"),
            r#"{"packages":[{"source":"npm:pi-web-access","extensions":["dist/i?dex.[jt]s"]}]}"#,
        )
        .unwrap();
        assert_eq!(web_status(agent), Status::Ready);

        std::fs::write(
            agent.join("settings.json"),
            r#"{"packages":[{"source":"npm:pi-web-access","extensions":[]}]}"#,
        )
        .unwrap();
        assert_eq!(web_status(agent), Status::Disabled);

        assert_eq!(
            parse_web_access_source("npm:pi-web-access"),
            Some(WebPackageKind::Npm { pinned: false })
        );
        assert_eq!(
            parse_web_access_source("npm:pi-web-access@0.48.0"),
            Some(WebPackageKind::Npm { pinned: true })
        );
        assert_eq!(
            parse_web_access_source("git:github.com/nicobailon/pi-web-access"),
            Some(WebPackageKind::Git {
                rel_path: PathBuf::from("github.com/nicobailon/pi-web-access"),
            })
        );
        assert_eq!(parse_web_access_source("npm:other-pkg"), None);
    }

    #[tokio::test]
    async fn web_status_finds_git_prefixed_https_installs() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Installation {
            pi: PathBuf::new(),
            agent_dir: dir.path().to_owned(),
        };
        std::fs::write(
            dir.path().join("settings.json"),
            r#"{"packages":["git:https://github.com/nicobailon/pi-web-access.git@v1"]}"#,
        )
        .unwrap();
        let pkg = dir.path().join("git/github.com/nicobailon/pi-web-access");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(pkg.join("package.json"), r#"{"version":"1.0.0"}"#).unwrap();
        assert_eq!(AgentTool::Web.status(&ctx).await.unwrap(), Status::Ready);
    }

    #[test]
    fn parses_search_tool_release_tags() {
        assert_eq!(
            parse_github_release_tag("https://github.com/BurntSushi/ripgrep/releases/tag/16.0.0")
                .as_deref(),
            Some("16.0.0")
        );
        assert_eq!(
            parse_github_release_tag("https://github.com/sharkdp/fd/releases/tag/v10.5.2\n")
                .as_deref(),
            Some("10.5.2")
        );
        assert_eq!(
            parse_github_release_tag("https://github.com/sharkdp/fd/releases"),
            None
        );
    }

    #[test]
    fn parses_cua_permissions_json_variants() {
        assert_eq!(
            parse_cua_permissions(r#"{"accessibility":true,"screen_recording":true}"#).unwrap(),
            Status::Ready
        );
        assert_eq!(
            parse_cua_permissions(r#"{"accessibility":true,"screen_recording":false}"#).unwrap(),
            Status::NeedsPermissions
        );
        assert_eq!(
            parse_cua_permissions(
                r#"{
  "daemon_running": false,
  "next_step": "run `cua-driver permissions grant`",
  "reason": "Couldn't read Cua Driver's permissions: the app didn't answer.",
  "status": "unknown"
}"#
            )
            .unwrap(),
            Status::NeedsPermissions
        );
        let refused = parse_cua_permissions(
            r#"{"refusal":{"code":"invalid_arguments","message":"bad prompt arg"},"status":"refused"}"#,
        )
        .unwrap_err();
        assert_eq!(refused.to_string(), "bad prompt arg");
        assert!(parse_cua_permissions("{}").is_err());
    }
}
