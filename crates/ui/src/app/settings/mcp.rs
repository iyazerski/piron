use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::{AddMcpForm, AddMcpKind, McpOp, SignInTarget, State};
use crate::data::{McpList, McpServer, McpState, SignIn};

impl State {
    fn mcp_idle(&self) -> bool {
        self.settings_page()
            .is_some_and(|p| !p.mcp.op.is_busy() && !p.mcp.sign_in.is_running())
    }

    fn finish_mcp_mutation(
        &mut self,
        id: u64,
        result: Result<McpList, String>,
        fail_title: &'static str,
    ) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        if page.mcp.op.id() != Some(id) {
            return;
        }
        page.mcp.op = McpOp::Idle;
        match result {
            Ok(list) => page.mcp.list = Some(Ok(list)),
            Err(e) => {
                self.fail(fail_title, e);
                self.load_mcp_servers();
            }
        }
    }

    pub fn open_add_mcp_server(&mut self) {
        if !self.mcp_idle() {
            return;
        }
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        let mut form = AddMcpForm::default();
        form.name.focused = true;
        page.mcp.add = Some(form);
    }

    pub fn close_add_mcp_server(&mut self) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        if page.mcp.op.is_adding() {
            return;
        }
        page.mcp.add = None;
    }

    pub fn set_add_mcp_kind(&mut self, kind: AddMcpKind) {
        if !self.mcp_idle() {
            return;
        }
        if let Some(form) = self.settings_page_mut().and_then(|p| p.mcp.add.as_mut()) {
            form.kind = kind;
            form.error = None;
        }
    }

    pub fn clear_add_mcp_error(&mut self) {
        if let Some(form) = self.settings_page_mut().and_then(|p| p.mcp.add.as_mut()) {
            form.error = None;
        }
    }

    pub fn add_mcp_server(&mut self) {
        if !self.mcp_idle() {
            return;
        }
        let id = self.mcp_ops + 1;
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        let existing = match &page.mcp.list {
            Some(Ok(list)) => list.servers.as_slice(),
            _ => &[],
        };
        let Some(form) = page.mcp.add.as_mut() else {
            return;
        };
        let payload = match build_add_mcp_payload(form, existing) {
            Ok(payload) => {
                form.error = None;
                payload
            }
            Err(why) => {
                form.error = Some(why);
                return;
            }
        };
        page.mcp.op = McpOp::Adding(id);
        self.mcp_ops = id;
        self.api.call(
            "add_mcp_server",
            payload,
            move |s, result: Result<McpList, String>, _| {
                let Some(page) = s.settings_page_mut() else {
                    return;
                };
                if page.mcp.op != McpOp::Adding(id) {
                    return;
                }
                page.mcp.op = McpOp::Idle;
                match result {
                    Ok(list) => {
                        page.mcp.list = Some(Ok(list));
                        page.mcp.add = None;
                    }
                    Err(why) => {
                        if let Some(form) = page.mcp.add.as_mut() {
                            form.error = Some(why);
                        } else {
                            s.fail("Couldn't add MCP server", why);
                        }
                    }
                }
            },
        );
    }

    pub fn load_mcp_servers(&mut self) {
        if !self.mcp_idle() {
            return;
        }
        self.mcp_ops += 1;
        let id = self.mcp_ops;
        if let Some(page) = self.settings_page_mut() {
            page.mcp.op = McpOp::Loading(id);
        }
        self.api.call(
            "list_mcp_servers",
            json!({}),
            move |s, result: Result<McpList, String>, _| {
                if let Some(page) = s.settings_page_mut()
                    && page.mcp.op == McpOp::Loading(id)
                {
                    page.mcp.list = Some(result);
                    page.mcp.op = McpOp::Idle;
                }
            },
        );
    }

    pub fn toggle_mcp_server(&mut self, name: &str) {
        if !self.mcp_idle() {
            return;
        }
        let id = self.mcp_ops + 1;
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        let Some(Ok(list)) = page.mcp.list.as_mut() else {
            return;
        };
        let Some(item) = list.servers.iter_mut().find(|s| s.name == name) else {
            return;
        };
        item.enabled = !item.enabled;
        let enabled = item.enabled;
        item.error = None;
        if enabled {
            item.state = McpState::Connecting;
        } else {
            item.state = McpState::Disabled;
            item.tools.clear();
        }
        if page.mcp.sign_in.state.provider.as_deref() == Some(name)
            && page.mcp.sign_in.state.result.is_some()
        {
            page.mcp.sign_in.state = SignIn::default();
        }
        page.mcp.op = McpOp::Toggling(id);
        self.mcp_ops = id;
        self.api.call(
            "set_mcp_server",
            json!({"server": name, "enabled": enabled}),
            move |s, result: Result<McpList, String>, _| {
                s.finish_mcp_mutation(id, result, "Couldn't change pi's MCP settings");
            },
        );
    }

    pub fn start_mcp_sign_in(&mut self, server: &str, reauth: bool) {
        if !self.mcp_idle() {
            return;
        }
        self.start_sign_in_flow(
            SignInTarget::Mcp,
            server.to_owned(),
            "mcp_sign_in",
            json!({"server": server, "reauth": reauth}),
        );
    }

    pub fn mcp_sign_out(&mut self, server: &str) {
        if !self.mcp_idle() {
            return;
        }
        self.close_sign_in_flow(SignInTarget::Mcp);
        self.mcp_ops += 1;
        let id = self.mcp_ops;
        if let Some(page) = self.settings_page_mut() {
            page.mcp.op = McpOp::SigningOut {
                id,
                server: server.to_owned(),
            };
        }
        self.api.call(
            "mcp_sign_out",
            json!({"server": server}),
            move |s, result: Result<McpList, String>, _| {
                s.finish_mcp_mutation(id, result, "Couldn't sign out of MCP server");
            },
        );
    }
}

fn build_add_mcp_payload(form: &AddMcpForm, existing: &[McpServer]) -> Result<Value, String> {
    let name = form.name.text.trim();
    if name.is_empty() {
        return Err("Enter a server name.".to_owned());
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("Server name can only use letters, numbers, `_`, and `-`.".to_owned());
    }
    if existing.iter().any(|s| s.name == name) {
        return Err(format!("MCP server \"{name}\" already exists."));
    }
    let normalized = name.replace('-', "_");
    if let Some(other) = existing
        .iter()
        .map(|s| &s.name)
        .find(|s| s.replace('-', "_") == normalized)
    {
        return Err(format!(
            "MCP server \"{name}\" conflicts with \"{other}\" (names can't differ only in `-` and `_`)."
        ));
    }

    let transport = match form.kind {
        AddMcpKind::Http => {
            let url = form.url.text.trim();
            let rest = url
                .strip_prefix("https://")
                .or_else(|| url.strip_prefix("http://"));
            if rest.is_none_or(|r| r.is_empty() || r.chars().any(char::is_whitespace)) {
                return Err("Enter an http:// or https:// URL.".to_owned());
            }
            let headers = parse_headers(&form.headers.text)?;
            json!({
                "type": "http",
                "url": url,
                "headers": headers,
            })
        }
        AddMcpKind::Command => {
            let parts = split_command(&form.command.text)?;
            let Some((command, args)) = parts.split_first() else {
                return Err("Enter a command.".to_owned());
            };
            let env = parse_env(&form.env.text)?;
            json!({
                "type": "stdio",
                "command": command,
                "args": args,
                "env": env,
            })
        }
    };

    Ok(json!({
        "name": name,
        "transport": transport,
    }))
}

fn split_command(input: &str) -> Result<Vec<String>, String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut in_word = false;
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            c if c.is_ascii_whitespace() => {
                if in_word {
                    parts.push(std::mem::take(&mut current));
                    in_word = false;
                }
            }
            '\'' => {
                in_word = true;
                let mut closed = false;
                for next in chars.by_ref() {
                    if next == '\'' {
                        closed = true;
                        break;
                    }
                    current.push(next);
                }
                if !closed {
                    return Err("Command has an unclosed single quote.".to_owned());
                }
            }
            '"' => {
                in_word = true;
                let mut closed = false;
                while let Some(next) = chars.next() {
                    match next {
                        '"' => {
                            closed = true;
                            break;
                        }
                        '\\' => match chars.peek().copied() {
                            Some('"' | '\\') => current.push(chars.next().unwrap()),
                            Some(_) => current.push('\\'),
                            None => return Err("Command has an unclosed double quote.".to_owned()),
                        },
                        other => current.push(other),
                    }
                }
                if !closed {
                    return Err("Command has an unclosed double quote.".to_owned());
                }
            }
            '\\' => {
                let Some(next) = chars.next() else {
                    return Err("Command ends with an unfinished escape.".to_owned());
                };
                in_word = true;
                current.push(next);
            }
            other => {
                in_word = true;
                current.push(other);
            }
        }
    }
    if in_word {
        parts.push(current);
    }
    Ok(parts)
}

fn parse_headers(input: &str) -> Result<BTreeMap<String, String>, String> {
    let mut headers = BTreeMap::new();
    for raw in input.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let split = match line.find(':') {
            Some(colon)
                if !line[..colon].contains('=')
                    && !line[..colon].chars().any(char::is_whitespace) =>
            {
                Some((&line[..colon], &line[colon + 1..]))
            }
            _ => line.split_once('='),
        };
        let Some((key, value)) = split else {
            return Err("Headers must be Name: value, one per line.".to_owned());
        };
        let key = key.trim();
        if key.is_empty() {
            return Err("Headers must be Name: value, one per line.".to_owned());
        }
        if key.chars().any(char::is_whitespace) {
            return Err(format!("Header name \"{key}\" can't contain spaces."));
        }
        headers.insert(key.to_owned(), value.trim().to_owned());
    }
    Ok(headers)
}

fn parse_env(input: &str) -> Result<BTreeMap<String, String>, String> {
    let mut env = BTreeMap::new();
    for raw in input.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err("Environment variables must be KEY=VALUE, one per line.".to_owned());
        };
        let key = key.trim();
        if key.is_empty() || key.chars().any(char::is_whitespace) {
            return Err("Environment variables must be KEY=VALUE, one per line.".to_owned());
        }
        env.insert(key.to_owned(), value.to_owned());
    }
    Ok(env)
}
