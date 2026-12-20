use std::sync::MutexGuard;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use super::Engine;
use crate::agent_tools;
use crate::login;
use crate::settings::Settings;
use piron_pi::instructions::{self, Instructions};
use piron_pi::mcp;
use piron_pi::packages::{self, Installation};
use piron_pi::providers;
use piron_pi::setup::{self, Request};
use piron_pi::sign_in::{self, SignIn};

impl Engine {
    fn settings_guard(&self) -> MutexGuard<'_, Settings> {
        self.0
            .settings
            .lock()
            .expect("the settings lock isn't poisoned")
    }

    pub fn settings(&self) -> Settings {
        self.settings_guard().clone()
    }

    pub(crate) fn context_window_limit(&self) -> Option<u64> {
        self.settings_guard()
            .context_window_limit
            .map(|limit| u64::from(limit.get()))
    }

    pub fn agent_tool_context(&self) -> Installation {
        Installation {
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
                self.pi_setup(Request::SetWebAccess { enabled: true })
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
        self.pi_setup(Request::SetWebAccess { enabled }).await?;
        agent_tools::AgentTool::Web
            .status(&self.agent_tool_context())
            .await
    }

    /// The user's skills and extensions, after `change` if given. Chats pick changes up when their
    /// pi next starts.
    pub async fn resources(&self, change: Option<&setup::Change>) -> Result<Value> {
        let _one = self.0.resources.lock().await;
        self.pi_setup(Request::Resources { change }).await
    }

    /// Installs a package of extensions and skills, or takes nothing back when it brought neither,
    /// since a package that lists nothing here couldn't be removed here either.
    pub async fn install_package(&self, input: &str) -> Result<Value> {
        let source = packages::source(input, &self.0.config.home)?;
        let _one = self.0.resources.lock().await;
        let ctx = self.agent_tool_context();
        let before = packages::configured(&ctx.agent_dir);
        agent_tools::run_package(ctx.install(&source)?, &format!("Couldn't install {source}"))
            .await?;
        let list = self.pi_setup(Request::Resources { change: None }).await?;
        let after = packages::configured(&ctx.agent_dir);
        if packages::unlisted_install(&before, &after, &list) {
            agent_tools::run_package(ctx.remove(&source)?, &format!("Couldn't remove {source}"))
                .await?;
            bail!("{source} has no extensions or skills for pi, so it wasn't kept.");
        }
        Ok(list)
    }

    pub async fn remove_package(&self, source: &str) -> Result<Value> {
        let _one = self.0.resources.lock().await;
        let ctx = self.agent_tool_context();
        agent_tools::run_package(ctx.remove(source)?, &format!("Couldn't remove {source}")).await?;
        self.pi_setup(Request::Resources { change: None }).await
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
        self.pi_setup(Request::Accounts).await
    }

    pub async fn account_quota(&self) -> Result<Value> {
        self.pi_setup(Request::Quota).await
    }

    async fn pi_setup(&self, request: Request<'_>) -> Result<Value> {
        let config = &self.0.config;
        setup::ask(&config.pi, &config.extensions, config.grace, request).await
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
        self.pi_setup(Request::SignOut { provider }).await?;
        self.accounts().await
    }

    pub async fn custom_providers(&self) -> Result<Vec<providers::CustomProvider>> {
        let dir = self.0.config.agent_dir();
        tokio::task::spawn_blocking(move || providers::list(&dir))
            .await
            .context("listing custom providers")?
    }

    pub async fn save_custom_provider(
        &self,
        spec: providers::SaveProvider,
    ) -> Result<Vec<providers::CustomProvider>> {
        let _one = self.0.custom_providers.lock().await;
        let id = spec.id.trim().to_owned();
        let dir = self.0.config.agent_dir();
        let saved = tokio::task::spawn_blocking({
            let dir = dir.clone();
            move || providers::save(&dir, &spec)
        })
        .await
        .context("saving custom provider")??;

        let key_result = match saved.key_action {
            providers::KeyAction::Keep => Ok(()),
            providers::KeyAction::Store(key) => self
                .pi_setup(Request::SetProviderKey {
                    provider: &id,
                    key: Some(&key),
                })
                .await
                .map(drop),
            providers::KeyAction::ClearStored => self
                .pi_setup(Request::SetProviderKey {
                    provider: &id,
                    key: None,
                })
                .await
                .map(drop),
        };
        if let Err(err) = key_result {
            let rollback_dir = dir.clone();
            let _ = tokio::task::spawn_blocking(move || {
                providers::restore(&rollback_dir, saved.previous.as_deref())
            })
            .await;
            return Err(err);
        }
        let _ = self.0.catalog.sources();
        tokio::task::spawn_blocking(move || providers::list(&dir))
            .await
            .context("listing custom providers")?
    }

    pub async fn remove_custom_provider(
        &self,
        provider: &str,
    ) -> Result<Vec<providers::CustomProvider>> {
        let _one = self.0.custom_providers.lock().await;
        let id = provider.to_owned();
        let dir = self.0.config.agent_dir();
        tokio::task::spawn_blocking({
            let dir = dir.clone();
            let id = id.clone();
            move || providers::remove(&dir, &id)
        })
        .await
        .context("removing custom provider")??;
        if let Err(err) = self
            .pi_setup(Request::SetProviderKey {
                provider: &id,
                key: None,
            })
            .await
        {
            eprintln!("clearing stored key for {id}: {err:#}");
        }
        let _ = self.0.catalog.sources();
        tokio::task::spawn_blocking(move || providers::list(&dir))
            .await
            .context("listing custom providers")?
    }

    pub async fn fetch_provider_models(
        &self,
        api: &str,
        base_url: &str,
        api_key: Option<&str>,
        auth_header: bool,
        provider: Option<&str>,
    ) -> Result<Value> {
        self.pi_setup(Request::FetchProviderModels {
            api,
            base_url,
            api_key,
            auth_header,
            provider,
        })
        .await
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
        self.pi_setup(Request::SetMcpEnabled { server, enabled })
            .await?;
        self.mcp_servers().await
    }

    pub fn start_mcp_sign_in(&self, server: &str, reauth: bool) -> Result<sign_in::State> {
        let config = &self.0.config;
        self.0
            .mcp_sign_in
            .start_mcp(&config.pi, &config.extensions, server, reauth)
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
            if self.models().await?.find(model).is_none() {
                bail!("pi has no model {model}");
            }
        }
        let config = &self.0.config;
        let mut saved = self.settings_guard();
        login::apply(&config.home, config.app.as_deref(), settings.open_at_login)?;
        settings.save(&config.state_dir)?;
        let picked = saved.chat_models != settings.chat_models;
        let window_changed = saved.context_window_limit != settings.context_window_limit;
        if saved.dictation != settings.dictation {
            self.configure_dictation(settings.dictation);
        }
        *saved = settings.clone();
        drop(saved);
        if picked {
            self.0.catalog.changed();
        }
        if window_changed {
            // Idle chat feeds would otherwise wait for another message.
            for chat in self.state().chats.values() {
                if chat.changes.receiver_count() > 0 {
                    chat.changed();
                }
            }
        }
        Ok(settings)
    }
}
