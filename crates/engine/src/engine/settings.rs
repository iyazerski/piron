use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use super::Engine;
use crate::agent_tools;
use crate::instructions::{self, Instructions};
use crate::login;
use crate::mcp;
use crate::packages;
use crate::pi_setup;
use crate::settings::Settings;
use crate::sign_in::{self, SignIn};

impl Engine {
    pub fn settings(&self) -> Settings {
        self.0
            .settings
            .lock()
            .expect("the settings lock isn't poisoned")
            .clone()
    }

    pub fn agent_tool_context(&self) -> agent_tools::ToolContext {
        agent_tools::ToolContext {
            pi: self.0.config.pi.clone(),
            agent_dir: self.0.config.agent_dir(),
        }
    }

    pub async fn set_up_agent_tool(&self, tool: agent_tools::AgentTool) -> agent_tools::Setup {
        let ctx = self.agent_tool_context();
        if tool != agent_tools::AgentTool::Web {
            return tool.set_up(&ctx).await;
        }
        let _one = self.0.resources.lock().await;
        let setup = tool.set_up(&ctx).await;
        if matches!(
            setup,
            agent_tools::Setup::Done(agent_tools::Status::Disabled)
        ) {
            return match async {
                self.pi_setup(json!({"topic": "setWebAccess", "enabled": true}))
                    .await?;
                tool.status(&ctx).await
            }
            .await
            {
                Ok(status) => agent_tools::Setup::Done(status),
                Err(e) => agent_tools::Setup::Failed {
                    error: format!("{e:#}"),
                    log: None,
                },
            };
        }
        setup
    }

    pub async fn update_agent_tool(
        &self,
        tool: agent_tools::AgentTool,
    ) -> agent_tools::UpdateOutcome {
        let ctx = self.agent_tool_context();
        if tool == agent_tools::AgentTool::Web {
            let _one = self.0.resources.lock().await;
            return tool.update(&ctx).await;
        }
        tool.update(&ctx).await
    }

    pub async fn set_web_access(&self, enabled: bool) -> Result<agent_tools::Status> {
        let _one = self.0.resources.lock().await;
        self.pi_setup(json!({"topic": "setWebAccess", "enabled": enabled}))
            .await?;
        agent_tools::AgentTool::Web
            .status(&self.agent_tool_context())
            .await
    }

    /// The user's skills and extensions, after `change` if given. Chats pick changes up when their
    /// pi next starts.
    pub async fn resources(&self, change: Option<&pi_setup::Change>) -> Result<Value> {
        let _one = self.0.resources.lock().await;
        self.pi_setup(json!({"topic": "resources", "change": change}))
            .await
    }

    /// Installs a package of extensions and skills, or takes nothing back when it brought neither,
    /// since a package that lists nothing here couldn't be removed here either.
    pub async fn install_package(&self, input: &str) -> Result<Value> {
        let source = packages::source(input, &self.0.config.home)?;
        let _one = self.0.resources.lock().await;
        let ctx = self.agent_tool_context();
        let before = packages::configured(&ctx.agent_dir);
        packages::install(&ctx, &source).await?;
        let list = self.pi_setup(json!({"topic": "resources"})).await?;
        let after = packages::configured(&ctx.agent_dir);
        // pi replaces a package it already has, maybe under another spelling, so only a longer
        // list holds a new one.
        let added: Vec<&String> = if after.len() > before.len() {
            after.iter().filter(|s| !before.contains(s)).collect()
        } else {
            Vec::new()
        };
        let listed = |group: &str| {
            list.as_array().is_some_and(|list| {
                list.iter()
                    .any(|r| r["package"] == true && r["group"] == group)
            })
        };
        if !added.is_empty() && !added.iter().any(|s| listed(s)) {
            packages::remove(&ctx, &source).await?;
            bail!("{source} has no extensions or skills for pi, so it wasn't kept.");
        }
        Ok(list)
    }

    pub async fn remove_package(&self, source: &str) -> Result<Value> {
        let _one = self.0.resources.lock().await;
        let ctx = self.agent_tool_context();
        // pi saves a local path relative to its settings, but reads one given to it from its cwd.
        let source = if source.starts_with('.') {
            ctx.agent_dir.join(source).display().to_string()
        } else {
            source.to_owned()
        };
        packages::remove(&ctx, &source).await?;
        self.pi_setup(json!({"topic": "resources"})).await
    }

    pub async fn instructions(&self) -> Result<Instructions> {
        let (dir, home) = (self.0.config.agent_dir(), self.0.config.home.clone());
        tokio::task::spawn_blocking(move || instructions::read(&dir, &home)).await?
    }

    pub async fn save_instructions(
        &self,
        content: String,
        expected: Option<String>,
    ) -> Result<Instructions> {
        let (dir, home) = (self.0.config.agent_dir(), self.0.config.home.clone());
        tokio::task::spawn_blocking(move || {
            instructions::save(&dir, &home, &content, expected.as_deref())
        })
        .await?
    }

    pub async fn link_instructions(&self, agent: String) -> Result<Instructions> {
        let (dir, home) = (self.0.config.agent_dir(), self.0.config.home.clone());
        tokio::task::spawn_blocking(move || instructions::link(&dir, &home, &agent)).await?
    }

    pub async fn accounts(&self) -> Result<Value> {
        self.pi_setup(json!({"topic": "accounts"})).await
    }

    pub async fn account_quota(&self) -> Result<Value> {
        self.pi_setup(json!({"topic": "quota"})).await
    }

    async fn pi_setup(&self, request: Value) -> Result<Value> {
        let config = &self.0.config;
        pi_setup::ask(&config.pi, &config.extensions, config.grace, request).await
    }

    pub fn sign_in(&self, target: sign_in::Target) -> &SignIn {
        match target {
            sign_in::Target::Accounts => &self.0.sign_in,
            sign_in::Target::Mcp => &self.0.mcp_sign_in,
        }
    }

    pub fn start_sign_in(&self, provider: &str, api_key: bool) -> Result<sign_in::State> {
        let config = &self.0.config;
        self.0
            .sign_in
            .start(&config.pi, &config.extensions, provider, api_key)
    }

    /// Removes the credentials pi stored for `provider`. Environment variables and models.json stay.
    pub async fn sign_out(&self, provider: &str) -> Result<Value> {
        self.pi_setup(json!({"topic": "signOut", "provider": provider}))
            .await?;
        self.accounts().await
    }

    pub async fn mcp_servers(&self) -> Result<mcp::McpList> {
        let config = &self.0.config;
        mcp::list(&config.pi, &config.agent_dir()).await
    }

    pub async fn add_mcp_server(&self, spec: mcp::AddMcpServer) -> Result<mcp::McpList> {
        let _one = self.0.mcp_servers.lock().await;
        let dir = self.0.config.agent_dir();
        tokio::task::spawn_blocking(move || mcp::add(&dir, spec))
            .await
            .context("saving MCP server")??;
        self.mcp_servers().await
    }

    pub async fn set_mcp_server(&self, server: &str, enabled: bool) -> Result<mcp::McpList> {
        let _one = self.0.mcp_servers.lock().await;
        self.pi_setup(json!({"topic": "setMcpEnabled", "server": server, "enabled": enabled}))
            .await?;
        self.mcp_servers().await
    }

    pub fn start_mcp_sign_in(&self, server: &str, reauth: bool) -> Result<sign_in::State> {
        let config = &self.0.config;
        self.0.mcp_sign_in.start_request(
            &config.pi,
            &config.extensions,
            server,
            json!({"topic": "mcpSignIn", "server": server, "reauth": reauth}),
        )
    }

    pub async fn mcp_sign_out(&self, server: &str) -> Result<mcp::McpList> {
        let config = &self.0.config;
        mcp::sign_out(&config.pi, &config.agent_dir(), server).await?;
        self.mcp_servers().await
    }

    pub async fn set_settings(&self, settings: Settings) -> Result<Settings> {
        // Only check changed models: a saved one can vanish after a sign-out, and that mustn't
        // block changing other settings.
        let current = self.settings();
        let changed = [
            (&settings.sidecar_model, &current.sidecar_model),
            (&settings.gui_model, &current.gui_model),
        ]
        .into_iter()
        .filter(|(new, old)| new != old)
        .filter_map(|(new, _)| new.as_ref());
        for model in changed {
            if self.0.catalog.find(model).await?.is_none() {
                bail!("pi has no model {model}");
            }
        }
        let config = &self.0.config;
        let mut saved = self
            .0
            .settings
            .lock()
            .expect("the settings lock isn't poisoned");
        login::apply(&config.home, config.app.as_deref(), settings.open_at_login)?;
        settings.save(&config.state_dir)?;
        let picked = saved.chat_models != settings.chat_models;
        *saved = settings.clone();
        drop(saved);
        if picked {
            self.0.catalog.changed();
        }
        Ok(settings)
    }
}
