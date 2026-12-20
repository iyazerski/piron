use std::collections::{HashMap, HashSet};

use rune::{TextEdit, Tx};
use serde_json::{Value, json};

use super::{CustomProviderForm, EndpointForm, SignInFlow, SignInPhase, SignInTarget, State};
use crate::data::{Account, CustomProvider, PromptKind, ProviderModelSpec, QuotaWindow, SignIn};

impl State {
    pub(in crate::app) fn load_accounts(&mut self) {
        self.api.call(
            "list_accounts",
            json!({}),
            |s, result: Result<Vec<Account>, String>, _| s.show_accounts(result),
        );
        self.api.call(
            "list_custom_providers",
            json!({}),
            |s, result: Result<Vec<CustomProvider>, String>, _| match result {
                Ok(custom) => {
                    if let Some(page) = s.settings_state_mut() {
                        page.accounts.custom = custom;
                    }
                }
                Err(e) => eprintln!("listing custom providers: {e}"),
            },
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
            if page
                .accounts
                .custom_form
                .as_ref()
                .is_none_or(|f| !f.is_busy())
            {
                page.accounts.custom_form = None;
            }
            page.accounts.chosen = Some(provider.to_owned());
        }
    }

    pub fn open_add_custom_provider(&mut self) {
        self.close_sign_in();
        let Some(page) = self.settings_state_mut() else {
            return;
        };
        page.accounts.chosen = None;
        let mut name = TextEdit::default();
        name.focused = true;
        page.accounts.custom_form = Some(CustomProviderForm {
            editing: false,
            name,
            id: TextEdit::default(),
            id_edited: false,
            api_key: TextEdit::default(),
            has_models_json_key: false,
            auth_header: false,
            endpoints: vec![EndpointForm::default()],
            error: None,
            saving: false,
            confirm_remove: false,
            removing: false,
            model_names: HashMap::new(),
        });
    }

    pub fn open_edit_custom_provider(&mut self, provider_id: &str) {
        self.close_sign_in();
        let Some(page) = self.settings_state_mut() else {
            return;
        };
        let Some(provider) = page.accounts.custom_provider(provider_id).cloned() else {
            return;
        };
        page.accounts.chosen = None;
        let mut model_names = HashMap::new();
        let endpoints = provider
            .endpoints
            .into_iter()
            .map(|ep| {
                let mut ids = Vec::with_capacity(ep.models.len());
                for model in ep.models {
                    if let Some(label) = model.name {
                        model_names.insert(model.id.clone(), label);
                    }
                    ids.push(model.id);
                }
                EndpointForm {
                    api: ep.api,
                    base_url: TextEdit::new(ep.base_url),
                    models: TextEdit::new(ids.join("\n")),
                    ..EndpointForm::default()
                }
            })
            .collect();
        let has_models_json_key = provider.api_key.is_some();
        page.accounts.custom_form = Some(CustomProviderForm {
            editing: true,
            name: TextEdit::new(provider.name.unwrap_or_default()),
            id: TextEdit::new(provider.id),
            id_edited: true,
            api_key: TextEdit::new(provider.api_key.unwrap_or_default()),
            has_models_json_key,
            auth_header: provider.auth_header,
            endpoints,
            error: None,
            saving: false,
            confirm_remove: false,
            removing: false,
            model_names,
        });
    }

    pub fn close_custom_provider(&mut self) {
        let Some(page) = self.settings_state_mut() else {
            return;
        };
        if page
            .accounts
            .custom_form
            .as_ref()
            .is_some_and(CustomProviderForm::is_busy)
        {
            return;
        }
        page.accounts.custom_form = None;
    }

    pub fn sync_custom_provider_id(&mut self) {
        if let Some(form) = self
            .settings_state_mut()
            .and_then(|p| p.accounts.custom_form.as_mut())
        {
            form.error = None;
            if !form.editing && !form.id_edited {
                form.id = TextEdit::new(slugify_provider_id(&form.name.text));
            }
        }
    }

    pub fn mark_custom_provider_id_edited(&mut self) {
        if let Some(form) = self
            .settings_state_mut()
            .and_then(|p| p.accounts.custom_form.as_mut())
        {
            form.id_edited = true;
            form.error = None;
        }
    }

    pub fn clear_custom_provider_error(&mut self) {
        if let Some(form) = self
            .settings_state_mut()
            .and_then(|p| p.accounts.custom_form.as_mut())
        {
            form.error = None;
        }
    }

    pub fn set_custom_auth_header(&mut self, on: bool) {
        if let Some(form) = self
            .settings_state_mut()
            .and_then(|p| p.accounts.custom_form.as_mut())
        {
            form.auth_header = on;
        }
    }

    pub fn set_custom_endpoint_api(&mut self, index: usize, api: &str) {
        if let Some(endpoint) = self
            .settings_state_mut()
            .and_then(|p| p.accounts.custom_form.as_mut())
            .and_then(|f| f.endpoints.get_mut(index))
        {
            endpoint.api = api.to_owned();
            endpoint.error = None;
        }
    }

    pub fn add_custom_endpoint(&mut self) {
        if let Some(form) = self
            .settings_state_mut()
            .and_then(|p| p.accounts.custom_form.as_mut())
            .filter(|f| !f.is_busy())
        {
            form.endpoints.push(EndpointForm::default());
            form.error = None;
        }
    }

    pub fn remove_custom_endpoint(&mut self, index: usize) {
        if let Some(form) = self
            .settings_state_mut()
            .and_then(|p| p.accounts.custom_form.as_mut())
            .filter(|f| !f.is_busy() && f.endpoints.len() > 1)
            && index < form.endpoints.len()
        {
            form.endpoints.remove(index);
            form.error = None;
        }
    }

    pub fn fetch_custom_endpoint_models(&mut self, index: usize) {
        let args = {
            let Some(form) = self
                .settings_state_mut()
                .and_then(|p| p.accounts.custom_form.as_mut())
            else {
                return;
            };
            if form.is_busy() {
                return;
            }
            let editing = form.editing;
            let auth_header = form.auth_header;
            let api_key = form.api_key.text.trim().to_owned();
            let provider = form.id.text.trim().to_owned();
            let Some(endpoint) = form.endpoints.get_mut(index) else {
                return;
            };
            if endpoint.fetching {
                return;
            }
            let base_url = endpoint.base_url.text.trim().to_owned();
            if base_url.is_empty() {
                endpoint.error = Some("Enter a base URL first.".to_owned());
                return;
            }
            endpoint.fetching = true;
            endpoint.error = None;
            json!({
                "api": endpoint.api,
                "baseUrl": base_url,
                "apiKey": (!api_key.is_empty()).then_some(api_key),
                "authHeader": auth_header,
                "provider": (editing && !provider.is_empty()).then_some(provider),
            })
        };
        self.api.call(
            "fetch_provider_models",
            args,
            move |s, result: Result<Vec<ProviderModelSpec>, String>, _| {
                let Some(form) = s
                    .settings_state_mut()
                    .and_then(|p| p.accounts.custom_form.as_mut())
                else {
                    return;
                };
                let Some(endpoint) = form.endpoints.get_mut(index) else {
                    return;
                };
                endpoint.fetching = false;
                match result {
                    Ok(models) if models.is_empty() => {
                        endpoint.error = Some("The endpoint returned no models.".to_owned());
                    }
                    Ok(models) => {
                        let mut ids = parse_model_ids(&endpoint.models.text);
                        let mut seen: HashSet<String> = ids.iter().cloned().collect();
                        for model in models {
                            if let Some(name) = model.name {
                                form.model_names.insert(model.id.clone(), name);
                            }
                            if seen.insert(model.id.clone()) {
                                ids.push(model.id);
                            }
                        }
                        endpoint.models = TextEdit::new(ids.join("\n"));
                    }
                    Err(why) => endpoint.error = Some(why),
                }
            },
        );
    }

    pub fn save_custom_provider(&mut self) {
        let (id, payload) = {
            let Some(form) = self
                .settings_state_mut()
                .and_then(|p| p.accounts.custom_form.as_mut())
            else {
                return;
            };
            if form.is_busy() {
                return;
            }
            let (id, payload) = match build_custom_provider_payload(form) {
                Ok(built) => {
                    form.error = None;
                    built
                }
                Err(why) => {
                    form.error = Some(why);
                    return;
                }
            };
            form.saving = true;
            (id, payload)
        };
        self.api.call(
            "save_custom_provider",
            payload,
            move |s, result: Result<Vec<CustomProvider>, String>, _| match result {
                Ok(custom) => {
                    if let Some(page) = s.settings_state_mut() {
                        page.accounts.custom = custom;
                        page.accounts.custom_form = None;
                        page.accounts.selected = Some(id);
                    }
                    s.load_accounts();
                    s.refresh_catalog();
                }
                Err(why) => {
                    if let Some(form) = s
                        .settings_state_mut()
                        .and_then(|p| p.accounts.custom_form.as_mut())
                    {
                        form.saving = false;
                        form.error = Some(why);
                    } else {
                        s.fail("Couldn't save provider", why);
                    }
                }
            },
        );
    }

    pub fn ask_remove_custom_provider(&mut self) {
        if let Some(form) = self
            .settings_state_mut()
            .and_then(|p| p.accounts.custom_form.as_mut())
            .filter(|f| f.editing && !f.is_busy())
        {
            form.confirm_remove = true;
            form.error = None;
        }
    }

    pub fn cancel_remove_custom_provider(&mut self) {
        if let Some(form) = self
            .settings_state_mut()
            .and_then(|p| p.accounts.custom_form.as_mut())
            .filter(|f| !f.removing)
        {
            form.confirm_remove = false;
        }
    }

    pub fn remove_custom_provider(&mut self) {
        let id = {
            let Some(form) = self
                .settings_state_mut()
                .and_then(|p| p.accounts.custom_form.as_mut())
            else {
                return;
            };
            if !form.editing || form.is_busy() {
                return;
            }
            form.removing = true;
            form.error = None;
            form.id.text.trim().to_owned()
        };
        self.api.call(
            "remove_custom_provider",
            json!({"provider": id}),
            move |s, result: Result<Vec<CustomProvider>, String>, _| match result {
                Ok(custom) => {
                    if let Some(page) = s.settings_state_mut() {
                        page.accounts.custom = custom;
                        page.accounts.custom_form = None;
                        if page.accounts.selected.as_deref() == Some(id.as_str()) {
                            page.accounts.selected = None;
                        }
                    }
                    s.load_accounts();
                    s.refresh_catalog();
                }
                Err(why) => {
                    if let Some(form) = s
                        .settings_state_mut()
                        .and_then(|p| p.accounts.custom_form.as_mut())
                    {
                        form.removing = false;
                        form.confirm_remove = false;
                        form.error = Some(why);
                    } else {
                        s.fail("Couldn't remove provider", why);
                    }
                }
            },
        );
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

fn slugify_provider_id(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            out.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !out.is_empty() {
            dash = true;
        }
    }
    out
}

fn parse_model_ids(raw: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for part in raw.split([',', '\n', '\r']) {
        let id = part.trim();
        if !id.is_empty() && seen.insert(id.to_owned()) {
            out.push(id.to_owned());
        }
    }
    out
}

fn build_custom_provider_payload(form: &CustomProviderForm) -> Result<(String, Value), String> {
    let id = form.id.text.trim();
    if id.is_empty() {
        return Err("Enter a provider ID.".to_owned());
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("Provider ID can only use letters, numbers, `_`, and `-`.".to_owned());
    }
    let api_key = form.api_key.text.trim();
    if !form.editing && api_key.is_empty() {
        return Err("Enter an API key (use any placeholder for local servers).".to_owned());
    }
    let mut seen_models = HashSet::new();
    let mut endpoints = Vec::with_capacity(form.endpoints.len());
    for endpoint in &form.endpoints {
        let base_url = endpoint.base_url.text.trim();
        let has_scheme = base_url
            .strip_prefix("https://")
            .or_else(|| base_url.strip_prefix("http://"))
            .is_some_and(|rest| !rest.is_empty() && !rest.chars().any(char::is_whitespace));
        if !has_scheme {
            return Err("Enter an http:// or https:// base URL.".to_owned());
        }
        let ids = parse_model_ids(&endpoint.models.text);
        if ids.is_empty() {
            return Err(format!("Add at least one model ID for {base_url}."));
        }
        let mut models = Vec::with_capacity(ids.len());
        for model_id in ids {
            if model_id.chars().any(char::is_whitespace) {
                return Err("Model IDs can't contain spaces.".to_owned());
            }
            if !seen_models.insert(model_id.clone()) {
                return Err(format!("Duplicate model ID \"{model_id}\"."));
            }
            models.push(json!({
                "id": model_id,
                "name": form.model_names.get(&model_id),
            }));
        }
        endpoints.push(json!({
            "api": endpoint.api,
            "baseUrl": base_url,
            "models": models,
        }));
    }
    let name = form.name.text.trim();
    let payload = json!({
        "editing": form.editing,
        "id": id,
        "name": (!name.is_empty()).then_some(name),
        "authHeader": form.auth_header,
        "apiKey": (!api_key.is_empty()).then_some(api_key),
        "endpoints": endpoints,
    });
    Ok((id.to_owned(), payload))
}
