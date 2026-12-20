use std::collections::{BTreeMap, HashMap};
use std::io::ErrorKind;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::process::Command;
use url::Url;

const LIST_TIMEOUT: Duration = Duration::from_secs(60);
const LOGOUT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpList {
    #[serde(default)]
    pub servers: Vec<McpServer>,
    #[serde(default)]
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServer {
    pub name: String,
    pub enabled: bool,
    pub state: McpState,
    pub transport: String,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub oauth: bool,
    #[serde(default)]
    pub has_stored_auth: bool,
    pub auth_provider: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddMcpServer {
    pub name: String,
    pub transport: AddMcpTransport,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum AddMcpTransport {
    Http {
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, String>,
    },
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: BTreeMap<String, String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum McpState {
    Disabled,
    Connecting,
    Connected,
    Disconnected,
    NeedsAuth,
    Failed,
    Closed,
    #[serde(other)]
    Unknown,
}

pub async fn list(program: &Path, agent_dir: &Path) -> Result<McpList> {
    let output = run(program, agent_dir, &["mcp", "list", "--json"], LIST_TIMEOUT).await?;
    // `pi mcp list --json` exits 1 whenever an enabled server isn't connected or a config entry is
    // invalid, while still printing the JSON report to stdout.
    let mut list: McpList = match serde_json::from_slice(&output.stdout) {
        Ok(list) => list,
        Err(parse_err) => {
            if !output.status.success() {
                return Err(command_error(&output));
            }
            return Err(parse_err).context("parsing `pi mcp list --json` output");
        }
    };
    let dir = agent_dir.to_owned();
    let auth_info = tokio::task::spawn_blocking(move || read_auth_info(&dir))
        .await
        .context("reading MCP auth info")?;

    for server in &mut list.servers {
        let (oauth, has_stored_auth) = auth_info
            .get(&server.name)
            .copied()
            .unwrap_or((false, false));
        server.oauth = oauth;
        server.has_stored_auth = has_stored_auth;
    }
    list.servers.sort_by(|a, b| {
        a.name
            .bytes()
            .map(|c| c.to_ascii_lowercase())
            .cmp(b.name.bytes().map(|c| c.to_ascii_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(list)
}

pub fn add(agent_dir: &Path, spec: AddMcpServer) -> Result<()> {
    let name = spec.name.trim();
    if name.is_empty() {
        bail!("Enter a server name.");
    }
    if !is_safe_id(name) {
        bail!("Server name can only use letters, numbers, `_`, and `-`.");
    }

    let entry = match spec.transport {
        AddMcpTransport::Http { url, headers } => {
            let url = url.trim();
            if !is_http_url(url) {
                bail!("Enter an http:// or https:// URL.");
            }
            let clean_headers = clean_kv_map(headers, "Header", false)?;
            let mut obj = serde_json::Map::new();
            obj.insert("url".to_owned(), Value::String(url.to_owned()));
            if !clean_headers.is_empty() {
                obj.insert("headers".to_owned(), Value::Object(clean_headers));
            }
            Value::Object(obj)
        }
        AddMcpTransport::Stdio { command, args, env } => {
            let command = command.trim();
            if command.is_empty() {
                bail!("Enter a command.");
            }
            let clean_env = clean_kv_map(env, "Environment variable", true)?;
            let mut obj = serde_json::Map::new();
            obj.insert("command".to_owned(), Value::String(command.to_owned()));
            if !args.is_empty() {
                obj.insert(
                    "args".to_owned(),
                    Value::Array(args.into_iter().map(Value::String).collect()),
                );
            }
            if !clean_env.is_empty() {
                obj.insert("env".to_owned(), Value::Object(clean_env));
            }
            Value::Object(obj)
        }
    };

    let path = agent_dir.join("mcp.json");
    let (mut root, indent) = match read_json_file(&path, "mcpServers")? {
        Some(file) => (file.root, file.indent),
        None => (serde_json::Map::new(), "  ".to_owned()),
    };

    let Value::Object(servers) = root
        .entry("mcpServers")
        .or_insert_with(|| Value::Object(serde_json::Map::new()))
    else {
        bail!(
            "{}: expected an object with an \"mcpServers\" object",
            path.display()
        );
    };

    if servers.contains_key(name) {
        bail!("MCP server \"{name}\" already exists.");
    }
    let normalized = name.replace('-', "_");
    if let Some(existing) = servers
        .keys()
        .find(|existing| existing.replace('-', "_") == normalized)
    {
        bail!(
            "MCP server \"{name}\" conflicts with \"{existing}\" (names can't differ only in `-` and `_`)."
        );
    }

    servers.insert(name.to_owned(), entry);

    write_json_file(&path, &root, &indent)
}

fn clean_kv_map(
    entries: BTreeMap<String, String>,
    label: &str,
    forbid_eq: bool,
) -> Result<serde_json::Map<String, Value>> {
    let mut out = serde_json::Map::new();
    for (raw_key, raw_value) in entries {
        let key = raw_key.trim();
        if key.is_empty()
            || (forbid_eq && key.contains('='))
            || key.chars().any(char::is_whitespace)
        {
            bail!("{label} names can't be empty or contain spaces.");
        }
        if raw_value.contains(['\r', '\n']) {
            bail!("{label} values can't contain line breaks.");
        }
        out.insert(key.to_owned(), Value::String(raw_value));
    }
    Ok(out)
}

pub(crate) struct JsonFile {
    pub root: serde_json::Map<String, Value>,
    pub indent: String,
    pub bytes: Vec<u8>,
}

pub(crate) fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub(crate) fn is_http_url(raw: &str) -> bool {
    // WHATWG URL parsing strips ASCII newlines instead of rejecting them.
    !raw.contains(['\r', '\n'])
        && Url::parse(raw)
            .ok()
            .is_some_and(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
}

pub(crate) fn read_json_file(path: &Path, expected_key: &str) -> Result<Option<JsonFile>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err).with_context(|| format!("reading {}", path.display())),
    };
    let text = std::str::from_utf8(&bytes)
        .with_context(|| format!("{} isn't valid UTF-8", path.display()))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let indent = detect_indent(text).unwrap_or("  ").to_owned();
    let parsed: Value =
        serde_json::from_str(text).with_context(|| format!("parsing {}", path.display()))?;
    let Value::Object(root) = parsed else {
        bail!(
            "{}: expected an object with a \"{expected_key}\" object",
            path.display()
        );
    };
    Ok(Some(JsonFile {
        root,
        indent,
        bytes,
    }))
}

pub(crate) fn write_json_file(
    path: &Path,
    root: &serde_json::Map<String, Value>,
    indent: &str,
) -> Result<()> {
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(indent.as_bytes());
    let mut ser = serde_json::Serializer::with_formatter(&mut out, formatter);
    root.serialize(&mut ser)?;
    out.push(b'\n');
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    piron_json_file::save_bytes(path, &out)
}

fn detect_indent(text: &str) -> Option<&str> {
    for line in text.lines() {
        let trimmed = line.trim_start_matches([' ', '\t']);
        if !trimmed.is_empty() && trimmed.len() < line.len() {
            return Some(&line[..line.len() - trimmed.len()]);
        }
    }
    None
}

pub async fn sign_out(program: &Path, agent_dir: &Path, server: &str) -> Result<()> {
    let output = run(
        program,
        agent_dir,
        &["mcp", "logout", "--", server],
        LOGOUT_TIMEOUT,
    )
    .await?;
    if !output.status.success() {
        return Err(command_error(&output));
    }
    Ok(())
}

async fn run(
    program: &Path,
    agent_dir: &Path,
    args: &[&str],
    timeout: Duration,
) -> Result<std::process::Output> {
    let run = Command::new(program)
        .args(args)
        .env("PI_CODING_AGENT_DIR", agent_dir)
        .current_dir("/")
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();
    tokio::time::timeout(timeout, run)
        .await
        .map_err(|_| anyhow!("pi mcp didn't finish in {timeout:?}"))?
        .with_context(|| format!("running {}", program.display()))
}

fn command_error(output: &std::process::Output) -> anyhow::Error {
    for bytes in [&output.stderr, &output.stdout] {
        let message = String::from_utf8_lossy(bytes);
        let message = message.trim();
        if !message.is_empty() {
            return anyhow!("{message}");
        }
    }
    anyhow!("pi mcp exited with {}", output.status)
}

fn read_auth_info(agent_dir: &Path) -> HashMap<String, (bool, bool)> {
    let Some(Value::Object(servers)) = read_json_object(&agent_dir.join("mcp.json"))
        .and_then(|mut root| root.remove("mcpServers"))
    else {
        return HashMap::new();
    };
    let auth_states = read_json_object(&agent_dir.join("mcp-auth.json"));
    let mut info = HashMap::with_capacity(servers.len());
    for (name, config) in servers {
        let Some(config) = config.as_object() else {
            continue;
        };
        let oauth_url = oauth_server_url(config);
        let has_stored_auth = oauth_url.is_some_and(|url| {
            auth_states
                .as_ref()
                .is_some_and(|states| has_stored_tokens(states, &name, url))
        });
        info.insert(name, (oauth_url.is_some(), has_stored_auth));
    }
    info
}

fn read_json_object(path: &Path) -> Option<serde_json::Map<String, Value>> {
    let text = std::fs::read_to_string(path).ok()?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    serde_json::from_str(text).ok()
}

/// HTTP servers authenticate with OAuth unless `auth` or an `Authorization` header is configured.
fn oauth_server_url(config: &serde_json::Map<String, Value>) -> Option<&str> {
    if config.contains_key("auth") {
        return None;
    }
    let url = config.get("url")?.as_str()?;
    let has_auth_header = config
        .get("headers")
        .and_then(Value::as_object)
        .is_some_and(|headers| {
            headers
                .keys()
                .any(|key| key.eq_ignore_ascii_case("authorization"))
        });
    (!has_auth_header).then_some(url)
}

/// Mirrors pi's `McpOAuthCredentialStore` keys: `mcp__<namespace>|<canonical_url>` and legacy `<canonical_url>`.
fn has_stored_tokens(states: &serde_json::Map<String, Value>, name: &str, url: &str) -> bool {
    let Ok(parsed) = Url::parse(url) else {
        return false;
    };
    let legacy_key = parsed.as_str();
    let namespace = format!("mcp__{}", name.replace('-', "_"));
    let key = format!("{namespace}|{legacy_key}");
    states
        .get(&key)
        .or_else(|| states.get(legacy_key))
        .and_then(|entry| entry.get("tokens"))
        .is_some_and(Value::is_object)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_oauth_servers_and_stored_tokens() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("mcp.json"),
            serde_json::json!({
                "mcpServers": {
                    "my-sentry": { "url": "https://mcp.sentry.dev" },
                    "legacy-app": { "url": "https://legacy.example.com/mcp" },
                    "public-http": { "url": "https://public.example.com/mcp" },
                    "bearer": { "url": "https://api.example.com/mcp", "headers": { "authorization": "Bearer x" } },
                    "radius": { "url": "https://radius.example.com/mcp", "auth": { "provider": "radius" } },
                    "local": { "command": "npx", "args": ["server"] }
                }
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("mcp-auth.json"),
            serde_json::json!({
                "mcp__my_sentry|https://mcp.sentry.dev/": { "tokens": { "access_token": "abc" } },
                "https://legacy.example.com/mcp": { "tokens": { "access_token": "old" } },
                "mcp__public_http|https://public.example.com/mcp": { "clientInformation": { "client_id": "1" } }
            })
            .to_string(),
        )
        .unwrap();

        let info = read_auth_info(dir.path());
        assert_eq!(info.get("my-sentry"), Some(&(true, true)));
        assert_eq!(info.get("legacy-app"), Some(&(true, true)));
        assert_eq!(info.get("public-http"), Some(&(true, false)));
        assert_eq!(info.get("bearer"), Some(&(false, false)));
        assert_eq!(info.get("radius"), Some(&(false, false)));
        assert_eq!(info.get("local"), Some(&(false, false)));
    }

    #[test]
    fn add_creates_and_updates_mcp_json_with_validation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mcp.json");

        add(
            dir.path(),
            AddMcpServer {
                name: "sentry".into(),
                transport: AddMcpTransport::Http {
                    url: "https://mcp.sentry.dev/mcp".into(),
                    headers: BTreeMap::new(),
                },
            },
        )
        .unwrap();

        let created: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            created,
            serde_json::json!({
                "mcpServers": {
                    "sentry": { "url": "https://mcp.sentry.dev/mcp" }
                }
            })
        );

        // Preserve tab indentation and unrelated keys.
        std::fs::write(
            &path,
            "{\n\t\"autoEnableCodemode\": true,\n\t\"mcpServers\": {\n\t\t\"my-sentry\": {\n\t\t\t\"url\": \"https://mcp.sentry.dev/mcp\"\n\t\t}\n\t}\n}\n",
        )
        .unwrap();

        add(
            dir.path(),
            AddMcpServer {
                name: "filesystem".into(),
                transport: AddMcpTransport::Stdio {
                    command: "npx".into(),
                    args: vec![
                        "-y".into(),
                        "@modelcontextprotocol/server-filesystem".into(),
                        ".".into(),
                    ],
                    env: BTreeMap::from([("API_KEY".into(), "${FS_KEY}".into())]),
                },
            },
        )
        .unwrap();

        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("\t\"mcpServers\""));
        let updated: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(updated["autoEnableCodemode"], true);
        assert_eq!(updated["mcpServers"]["filesystem"]["command"], "npx");
        assert_eq!(
            updated["mcpServers"]["filesystem"]["args"],
            serde_json::json!(["-y", "@modelcontextprotocol/server-filesystem", "."])
        );
        assert_eq!(
            updated["mcpServers"]["filesystem"]["env"]["API_KEY"],
            "${FS_KEY}"
        );

        for (name, url) in [
            ("my-sentry", "https://example.com/mcp"),
            ("my_sentry", "https://example.com/mcp"),
            ("bad name", "https://example.com/mcp"),
            ("bad-url", "ftp://example.com/mcp"),
        ] {
            let spec = AddMcpServer {
                name: name.into(),
                transport: AddMcpTransport::Http {
                    url: url.into(),
                    headers: BTreeMap::new(),
                },
            };
            assert!(add(dir.path(), spec).is_err(), "accepted {name} at {url}");
        }
        assert_eq!(std::fs::read_to_string(path).unwrap(), raw);
    }
}
