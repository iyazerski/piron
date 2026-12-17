use std::collections::HashMap;

use rune::{TextEdit, Tx};
use serde_json::{Value, json};

use super::{SignInFlow, SignInPhase, SignInTarget, State};
use crate::data::{Account, PromptKind, QuotaWindow, SignIn};

impl State {
    pub(in crate::app) fn load_accounts(&mut self) {
        self.api.call(
            "list_accounts",
            json!({}),
            |s, result: Result<Vec<Account>, String>, _| s.show_accounts(result),
        );
        self.api.call(
            "account_quota",
            json!({}),
            |s, result: Result<HashMap<String, Vec<QuotaWindow>>, String>, _| match result {
                Ok(quota) => {
                    if let Some(page) = s.settings_state_mut() {
                        page.accounts.quota = quota;
                    }
                }
                Err(e) => eprintln!("reading the accounts' quota: {e}"),
            },
        );
    }

    fn show_accounts(&mut self, result: Result<Vec<Account>, String>) {
        if let Some(page) = self.settings_state_mut() {
            let accounts = &mut page.accounts;
            accounts.signing_out = None;
            if let Ok(list) = &result
                && list
                    .iter()
                    .any(|a| Some(&a.provider) == accounts.chosen.as_ref() && a.source.is_some())
            {
                accounts.selected = accounts.chosen.take();
            }
            accounts.list = Some(result);
        }
    }

    pub fn choose_provider(&mut self, provider: &str) {
        self.close_sign_in();
        if let Some(page) = self.settings_state_mut() {
            page.accounts.chosen = Some(provider.to_owned());
        }
    }

    pub fn dismiss_provider(&mut self) {
        self.close_sign_in();
        if let Some(page) = self.settings_state_mut() {
            page.accounts.chosen = None;
        }
    }

    fn sign_in_flow_mut(&mut self, target: SignInTarget) -> Option<&mut SignInFlow> {
        let page = self.settings_state_mut()?;
        Some(match target {
            SignInTarget::Accounts => &mut page.accounts.sign_in,
            SignInTarget::Mcp => &mut page.mcp.sign_in,
        })
    }

    pub fn start_sign_in(&mut self, api_key: bool) {
        let Some(provider) = self
            .settings_state()
            .and_then(|p| p.accounts.chosen.clone())
        else {
            return;
        };
        let args = json!({"provider": provider, "apiKey": api_key});
        self.start_sign_in_flow(SignInTarget::Accounts, provider, "sign_in", args);
    }

    pub(super) fn start_sign_in_flow(
        &mut self,
        target: SignInTarget,
        label: String,
        tool: &'static str,
        args: Value,
    ) {
        self.sign_in_starts += 1;
        let start = self.sign_in_starts;
        let Some(flow) = self.sign_in_flow_mut(target) else {
            return;
        };
        flow.answer = TextEdit::default();
        flow.paste = false;
        flow.phase = SignInPhase::Starting { id: start };
        flow.state = SignIn {
            provider: Some(label),
            ..SignIn::default()
        };
        if flow.feed.is_none() {
            let feed = self.api.subscribe(
                "sign_in",
                json!({"target": target.as_str()}),
                move |s, _, _| s.refresh_sign_in_flow(target),
            );
            if let Some(flow) = self.sign_in_flow_mut(target) {
                flow.feed = Some(feed);
            }
        }
        self.api
            .call(tool, args, move |s, result: Result<SignIn, String>, tx| {
                s.started_sign_in_flow(target, start, result, tx);
            });
    }

    pub(crate) fn started_sign_in_flow(
        &mut self,
        target: SignInTarget,
        start: u64,
        result: Result<SignIn, String>,
        tx: &mut Tx,
    ) {
        let Some(flow) = self
            .sign_in_flow_mut(target)
            .filter(|f| matches!(f.phase, SignInPhase::Starting { id } if id == start))
        else {
            // Cancelling names the attempt, so it can't stop a newer sign-in.
            if let Ok(state) = result {
                self.cancel_sign_in_flow(target, state.attempt);
            }
            return;
        };
        match result {
            Ok(state) => {
                flow.phase = SignInPhase::Following {
                    attempt: state.attempt,
                    revision: None,
                };
                self.show_sign_in_flow(target, state, tx);
                // Updates sent before the attempt was known were dropped.
                self.refresh_sign_in_flow(target);
            }
            Err(e) => {
                *flow = SignInFlow::default();
                let title = match target {
                    SignInTarget::Accounts => "Couldn't start signing in",
                    SignInTarget::Mcp => "Couldn't start MCP sign-in",
                };
                self.fail(title, e);
            }
        }
    }

    fn refresh_sign_in_flow(&mut self, target: SignInTarget) {
        self.api.call(
            "sign_in_state",
            json!({"target": target.as_str()}),
            move |s, result: Result<SignIn, String>, tx| match result {
                Ok(state) => s.show_sign_in_flow(target, state, tx),
                Err(e) => eprintln!("sign_in_state: {e}"),
            },
        );
    }

    pub(crate) fn show_sign_in_flow(&mut self, target: SignInTarget, state: SignIn, tx: &mut Tx) {
        let Some(flow) = self.sign_in_flow_mut(target) else {
            return;
        };
        let SignInPhase::Following { attempt, revision } = &mut flow.phase else {
            return;
        };
        if *attempt != state.attempt || revision.is_some_and(|prev| state.revision <= prev) {
            return;
        }
        *revision = Some(state.revision);
        let finished = flow.state.result.is_none() && state.result.is_some();
        let signed_in = finished && state.result.as_ref().is_some_and(|r| r.signed_in);
        if flow.state.prompt.as_ref().map(|p| &p.id) != state.prompt.as_ref().map(|p| &p.id) {
            flow.answer = TextEdit::default();
        }
        // Each page opens once, when the engine first reports it.
        let browser = state
            .browser
            .as_ref()
            .filter(|url| flow.state.browser.as_ref() != Some(url));
        let device_page = state
            .device_code
            .as_ref()
            .filter(|code| code.open && flow.state.device_code.as_ref() != Some(code))
            .map(|code| &code.url);
        for url in browser.into_iter().chain(device_page) {
            if let Err(e) = tx.open_url(url) {
                eprintln!("opening a sign-in page: {e}");
            }
        }
        flow.state = state;
        if finished {
            flow.feed = None;
            match target {
                SignInTarget::Accounts => {
                    // The provider's card stays until the new list shows it signed in.
                    if signed_in {
                        self.load_accounts();
                        // The user approved it in the browser, so Piron comes back to show it worked.
                        self.api.app().focus();
                    }
                }
                SignInTarget::Mcp => {
                    // Refresh on every terminal outcome: pi may save tokens before a post-auth
                    // reconnect fails, or clear them during re-auth.
                    self.load_mcp_servers();
                    if signed_in {
                        self.api.app().focus();
                    }
                }
            }
        }
    }

    pub fn answer_sign_in(&mut self, choice: Option<String>) {
        self.answer_sign_in_flow(SignInTarget::Accounts, choice);
    }

    pub fn answer_mcp_sign_in(&mut self) {
        self.answer_sign_in_flow(SignInTarget::Mcp, None);
    }

    fn answer_sign_in_flow(&mut self, target: SignInTarget, choice: Option<String>) {
        let Some(flow) = self.sign_in_flow_mut(target) else {
            return;
        };
        let Some(prompt) = &flow.state.prompt else {
            return;
        };
        let attempt = flow.state.attempt;
        // A text question may take a blank answer, such as GitHub's "blank for github.com".
        let blank_ok = prompt.kind == PromptKind::Text;
        let value = match choice {
            Some(choice) => choice,
            None => {
                let text = std::mem::take(&mut flow.answer.text);
                flow.answer = TextEdit::default();
                text
            }
        };
        if value.trim().is_empty() && !blank_ok {
            return;
        }
        let title = match target {
            SignInTarget::Accounts => "Couldn't sign in",
            SignInTarget::Mcp => "Couldn't sign in to MCP server",
        };
        let args = json!({"target": target.as_str(), "prompt": prompt.id, "value": value});
        self.api.call(
            "answer_sign_in",
            args,
            move |s, result: Result<SignIn, String>, tx| match result {
                Ok(state) => s.show_sign_in_flow(target, state, tx),
                Err(e) => {
                    if s.sign_in_flow_mut(target)
                        .is_some_and(|f| f.state.attempt == attempt && f.is_running())
                    {
                        s.fail(title, e);
                    }
                }
            },
        );
    }

    pub fn paste_sign_in_code(&mut self) {
        if let Some(flow) = self.sign_in_flow_mut(SignInTarget::Accounts) {
            flow.paste = true;
        }
    }

    pub fn paste_mcp_redirect_url(&mut self) {
        if let Some(flow) = self.sign_in_flow_mut(SignInTarget::Mcp) {
            flow.paste = true;
        }
    }

    pub fn close_sign_in(&mut self) {
        self.close_sign_in_flow(SignInTarget::Accounts);
    }

    pub fn close_mcp_sign_in(&mut self) {
        if self.close_sign_in_flow(SignInTarget::Mcp) {
            self.load_mcp_servers();
        }
    }

    pub(super) fn close_sign_in_flow(&mut self, target: SignInTarget) -> bool {
        let Some(flow) = self.sign_in_flow_mut(target) else {
            return false;
        };
        let was_running = flow.is_running();
        let prev = std::mem::take(flow).phase;
        // A start still on its way is cancelled when its reply comes.
        if let SignInPhase::Following { attempt, .. } = prev
            && was_running
        {
            self.cancel_sign_in_flow(target, attempt);
        }
        was_running
    }

    fn cancel_sign_in_flow(&mut self, target: SignInTarget, attempt: u64) {
        self.api.call(
            "cancel_sign_in",
            json!({"target": target.as_str(), "attempt": attempt}),
            |_, _: Result<Value, String>, _| {},
        );
    }

    pub fn sign_out(&mut self, provider: &str) {
        self.close_sign_in();
        let Some(page) = self.settings_state_mut() else {
            return;
        };
        page.accounts.signing_out = Some(provider.to_owned());
        self.api.call(
            "sign_out",
            json!({"provider": provider}),
            |s, result: Result<Vec<Account>, String>, _| match result {
                Ok(list) => s.show_accounts(Ok(list)),
                Err(e) => {
                    s.fail("Couldn't sign out", e);
                    s.load_accounts();
                }
            },
        );
    }
}
