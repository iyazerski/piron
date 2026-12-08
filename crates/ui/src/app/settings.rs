use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use chrono::{TimeDelta, Utc};
use qrcode::QrCode;
use qrcode::render::svg;
use rune::{Image, Shortcut, ShortcutError, TextEdit, Tx};
use rune_kit::{ComboboxState, ShortcutRecorderState};
use serde_json::{Value, json};

use super::{ModelSelectorState, Page, PiState, State, Window};
use crate::client::Subscription;
use crate::data::{
    Account, AgentTool, Instructions, LinkStatus, McpList, McpState, Pairing, PhoneLink,
    PromptKind, QuotaWindow, RelayLink, Resource, ResourceKind, Settings, Setup, SignIn,
    ToolStatus, ToolStatuses, ToolUpdateCheck, ToolUpdateOutcome,
};
use crate::update;

pub const QR_SIZE: f32 = 184.0;
const RELEASE_CHECK_SECS: u64 = 60 * 60;
const RELEASE_CHECK_EVERY: TimeDelta = TimeDelta::seconds(RELEASE_CHECK_SECS as i64);
const RELEASE_CHECK_WAIT: Duration = Duration::from_secs(RELEASE_CHECK_SECS);
/// browse's pairing codes work for 10 minutes.
const PAIRING_CODE_LIFE: Duration = Duration::from_secs(10 * 60);
const PAIRING_CHECK_EVERY: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    General,
    Appearance,
    Providers,
    AgentTools,
    Instructions,
    Resources,
    Mcp,
    Phone,
    About,
}

impl Section {
    pub const ALL: [Self; 9] = [
        Self::General,
        Self::Appearance,
        Self::Providers,
        Self::AgentTools,
        Self::Instructions,
        Self::Resources,
        Self::Mcp,
        Self::Phone,
        Self::About,
    ];
}

pub struct SettingsPage {
    pub section: Section,
    pub settings: Option<Settings>,
    pub error: Option<String>,
    pub shortcut: ShortcutRecorderState,
    pub model: ModelSelectorState,
    pub gui_model: ModelSelectorState,
    /// One per reviewer row, and one for the row that adds a reviewer; grows as rows open.
    pub reviewers: Vec<ModelSelectorState>,
    pub tools: Tools,
    /// Listing them starts a pi, so they load when their section first shows.
    pub resources: Option<Result<Vec<Resource>, String>>,
    /// A switch, install, or removal is saving; the next one waits, since each rewrites pi's
    /// settings.
    pub resource_saving: bool,
    pub add_package: Option<AddPackage>,
    /// The package source being removed.
    pub removing: Option<String>,
    pub instructions: InstructionsEditor,
    pub mcp: Mcp,
    pub accounts: Accounts,
    pub phone: Phone,
    pub update: Update,
    previous: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignInTarget {
    Accounts,
    Mcp,
}

impl SignInTarget {
    fn as_str(self) -> &'static str {
        match self {
            Self::Accounts => "accounts",
            Self::Mcp => "mcp",
        }
    }
}

#[derive(Default)]
pub struct SignInFlow {
    pub state: SignIn,
    pub answer: TextEdit,
    /// The user pastes the browser's code or redirect URL when the loopback callback can't connect.
    pub paste: bool,
    phase: SignInPhase,
    feed: Option<Subscription>,
}

impl SignInFlow {
    pub fn is_running(&self) -> bool {
        self.state.provider.is_some() && self.state.result.is_none()
    }
}

#[derive(Default)]
enum SignInPhase {
    #[default]
    Idle,
    Starting {
        id: u64,
    },
    /// Snapshots with an older revision are dropped.
    Following {
        attempt: u64,
        revision: Option<u64>,
    },
}

#[derive(Debug, Default, PartialEq, Eq)]
pub enum McpOp {
    #[default]
    Idle,
    Loading(u64),
    Adding(u64),
    Toggling(u64),
    SigningOut {
        id: u64,
        server: String,
    },
}

impl McpOp {
    pub fn id(&self) -> Option<u64> {
        match self {
            Self::Idle => None,
            Self::Loading(id)
            | Self::Adding(id)
            | Self::Toggling(id)
            | Self::SigningOut { id, .. } => Some(*id),
        }
    }

    pub fn is_busy(&self) -> bool {
        !matches!(self, Self::Idle)
    }

    pub fn is_loading(&self) -> bool {
        matches!(self, Self::Loading(_))
    }

    pub fn is_adding(&self) -> bool {
        matches!(self, Self::Adding(_))
    }

    pub fn signing_out(&self, server: &str) -> bool {
        matches!(self, Self::SigningOut { server: s, .. } if s == server)
    }
}

/// A package opened from the Skills or the Extensions section; one package can bring both.
pub struct AddPackage {
    pub kind: ResourceKind,
    pub source: TextEdit,
    pub error: Option<String>,
    pub installing: bool,
}

/// pi's global instructions and the edit in progress. They load when their section first shows.
#[derive(Default)]
pub struct InstructionsEditor {
    pub loaded: Option<Result<Instructions, String>>,
    pub text: TextEdit,
    pub busy: bool,
    pub error: Option<String>,
}

impl InstructionsEditor {
    pub fn saved(&self) -> Option<&Instructions> {
        self.loaded.as_ref()?.as_ref().ok()
    }

    pub fn changed(&self) -> bool {
        let saved = self.saved().and_then(|i| i.content.as_deref());
        self.text.text != saved.unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AddMcpKind {
    #[default]
    Http,
    Command,
}

#[derive(Default)]
pub struct AddMcpForm {
    pub kind: AddMcpKind,
    pub name: TextEdit,
    pub url: TextEdit,
    pub headers: TextEdit,
    pub command: TextEdit,
    pub env: TextEdit,
    pub error: Option<String>,
}

/// pi's global MCP servers and their OAuth sign-in. Listing connects enabled servers, so they load
/// when the section first shows.
#[derive(Default)]
pub struct Mcp {
    pub list: Option<Result<McpList, String>>,
    pub op: McpOp,
    pub sign_in: SignInFlow,
    pub add: Option<AddMcpForm>,
}

/// pi's providers and their sign-in. Listing them starts a pi, so they load when their section
/// first shows.
#[derive(Default)]
pub struct Accounts {
    pub list: Option<Result<Vec<Account>, String>>,
    pub picker: ComboboxState,
    pub chosen: Option<String>,
    pub sign_in: SignInFlow,
    pub signing_out: Option<String>,
    /// Each signed-in account's limits by provider, read after the list since it's slower.
    pub quota: HashMap<String, Vec<QuotaWindow>>,
}

impl Accounts {
    pub fn chosen(&self) -> Option<&Account> {
        let list = self.list.as_ref()?.as_ref().ok()?;
        list.iter()
            .find(|a| Some(&a.provider) == self.chosen.as_ref())
    }

    pub fn name<'a>(&'a self, provider: &'a str) -> &'a str {
        let list = self.list.as_ref().and_then(|l| l.as_ref().ok());
        list.and_then(|l| l.iter().find(|a| a.provider == provider))
            .map_or(provider, |a| a.name.as_str())
    }
}

#[derive(Default)]
pub struct ToolUpdate {
    pub version: Option<String>,
    pub state: Option<Update>,
    pub missing: bool,
    pub needs_permissions: bool,
}

#[derive(Default)]
pub struct Tools {
    pub status: Option<ToolStatuses>,
    pub failed: Option<String>,
    pub confirm: Option<AgentTool>,
    pub running: Option<AgentTool>,
    pub pairing: Option<BrowserPairing>,
    pub outcome: Option<(AgentTool, Outcome)>,
    pub web_update: ToolUpdate,
    pub browser_update: ToolUpdate,
    pub computer_update: ToolUpdate,
}

impl Tools {
    pub fn update(&self, tool: AgentTool) -> &ToolUpdate {
        match tool {
            AgentTool::Web => &self.web_update,
            AgentTool::Browser => &self.browser_update,
            AgentTool::Computer => &self.computer_update,
        }
    }

    pub fn update_mut(&mut self, tool: AgentTool) -> &mut ToolUpdate {
        match tool {
            AgentTool::Web => &mut self.web_update,
            AgentTool::Browser => &mut self.browser_update,
            AgentTool::Computer => &mut self.computer_update,
        }
    }
}

pub struct BrowserPairing {
    pub code: String,
    until: Instant,
}

pub enum Outcome {
    Done,
    Failed { error: String, log: Option<String> },
}

pub enum Update {
    Checking,
    Latest,
    Available(String),
    Installing(String),
    Failed {
        message: String,
        log: Option<String>,
    },
}

impl Update {
    pub(super) fn failed(message: String) -> Self {
        Self::Failed { message, log: None }
    }

    pub(super) fn is_busy(&self) -> bool {
        matches!(self, Self::Checking | Self::Installing(_))
    }
}

#[derive(Default)]
pub struct Phone {
    pub state: Option<PhoneLink>,
    pub relay: TextEdit,
    pub qr: Option<(String, Image)>,
    pub confirm_unlink: Option<String>,
    pub error: Option<String>,
}

impl Phone {
    pub fn link(&self) -> Option<&RelayLink> {
        self.state.as_ref()?.link.as_ref()
    }

    pub fn pairing(&self) -> Option<&Pairing> {
        self.state.as_ref()?.pairing.as_ref()
    }
}

impl SettingsPage {
    fn new(
        section: Section,
        shortcut: ShortcutRecorderState,
        update: Update,
        previous: Option<String>,
    ) -> Self {
        Self {
            section,
            settings: None,
            error: None,
            shortcut,
            model: ModelSelectorState::default(),
            gui_model: ModelSelectorState::default(),
            reviewers: Vec::new(),
            tools: Tools::default(),
            resources: None,
            resource_saving: false,
            add_package: None,
            removing: None,
            instructions: InstructionsEditor::default(),
            mcp: Mcp::default(),
            accounts: Accounts::default(),
            phone: Phone::default(),
            update,
            previous,
        }
    }

    pub fn for_tour() -> Self {
        Self::new(
            Section::Providers,
            ShortcutRecorderState::new(None),
            Update::Latest,
            None,
        )
    }

    pub fn close_open_picker(&mut self) -> bool {
        for picker in [&mut self.model, &mut self.gui_model]
            .into_iter()
            .chain(&mut self.reviewers)
        {
            if picker.is_open() {
                picker.close();
                return true;
            }
        }
        if self.accounts.picker.is_open() {
            self.accounts.picker.close();
            return true;
        }
        false
    }

    pub fn connecting(&self) -> bool {
        let connecting = self
            .phone
            .link()
            .is_some_and(|l| l.status == LinkStatus::Connecting);
        let pairing = matches!(
            self.phone.pairing(),
            Some(Pairing::Starting | Pairing::Waiting { .. })
        );
        connecting || pairing
    }
}

impl State {
    pub fn settings_page(&self) -> Option<&SettingsPage> {
        match &self.page {
            Page::Settings(page) => Some(page),
            _ => None,
        }
    }

    pub fn settings_page_mut(&mut self) -> Option<&mut SettingsPage> {
        match &mut self.page {
            Page::Settings(page) => Some(page),
            _ => None,
        }
    }

    pub fn settings_state(&self) -> Option<&SettingsPage> {
        self.settings_page()
            .or_else(|| self.setup.tour.as_ref().map(|t| t.settings.as_ref()))
    }

    pub fn settings_state_mut(&mut self) -> Option<&mut SettingsPage> {
        if let Page::Settings(page) = &mut self.page {
            return Some(page);
        }
        self.setup.tour.as_mut().map(|t| t.settings.as_mut())
    }

    pub fn open_settings(&mut self) {
        if self.window == Window::Quick {
            self.api.peer().update(|s, _| s.open_settings());
            return self.hide();
        }
        if self.settings_page().is_none() {
            let previous = self.chat().and_then(|p| p.existing()).map(|c| c.id.clone());
            let mut shortcut = ShortcutRecorderState::new(self.registered_shortcut());
            if self.prefs.borrow().shortcut.is_some() && self.hotkey.get().is_none() {
                shortcut.mark_unregistered();
            }
            self.leave_page();
            self.nav += 1;
            self.page = Page::Settings(Box::new(SettingsPage::new(
                Section::default(),
                shortcut,
                Update::Checking,
                previous,
            )));
            self.check_update();
            self.check_pi_info();
            self.load_settings();
            self.load_tools();
            self.load_phone();
            self.load_catalog();
        }
        self.open();
    }

    pub fn open_settings_section(&mut self, section: Section) {
        if self.window == Window::Quick {
            self.api
                .peer()
                .update(move |s, _| s.open_settings_section(section));
            return self.hide();
        }
        self.open_settings();
        self.show_settings_section(section);
    }

    pub fn show_settings_section(&mut self, section: Section) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        page.close_open_picker();
        page.section = section;
        let (resources, mcp, accounts) = (
            page.resources.is_none(),
            page.mcp.list.is_none() && !page.mcp.op.is_busy(),
            page.accounts.list.is_none(),
        );
        let instructions = page.instructions.loaded.is_none();
        if section == Section::Resources && resources {
            self.resources_call("list_resources", json!({}));
        }
        if section == Section::Instructions && instructions {
            self.load_instructions();
        }
        if section == Section::Mcp && mcp {
            self.load_mcp_servers();
        }
        if section == Section::About {
            self.check_pi_info();
            self.check_enabled_agent_tool_updates(false);
        }
        if section == Section::Providers && accounts {
            self.load_accounts();
        }
    }

    pub(super) fn load_accounts(&mut self) {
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
                accounts.chosen = None;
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
        self.start_sign_in_flow(
            SignInTarget::Accounts,
            provider.clone(),
            "sign_in",
            json!({"provider": provider, "apiKey": api_key}),
        );
    }

    fn start_sign_in_flow(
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
        let wanted = self
            .sign_in_flow_mut(target)
            .is_some_and(|f| matches!(f.phase, SignInPhase::Starting { id } if id == start));
        match result {
            // Cancelling names the attempt, so it does nothing once a newer start replaced it.
            Ok(state) if !wanted => self.cancel_sign_in_flow(target, state.attempt),
            Ok(state) => {
                if let Some(flow) = self.sign_in_flow_mut(target) {
                    flow.phase = SignInPhase::Following {
                        attempt: state.attempt,
                        revision: None,
                    };
                }
                self.show_sign_in_flow(target, state, tx);
                // Updates sent before the attempt was known were dropped.
                self.refresh_sign_in_flow(target);
            }
            Err(e) => {
                if wanted && let Some(flow) = self.sign_in_flow_mut(target) {
                    flow.phase = SignInPhase::Idle;
                    flow.state = SignIn::default();
                    flow.feed = None;
                }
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
        let id = prompt.id.clone();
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
        self.api.call(
            "answer_sign_in",
            json!({"target": target.as_str(), "prompt": id, "value": value}),
            move |s, result: Result<SignIn, String>, tx| match result {
                Ok(state) => s.show_sign_in_flow(target, state, tx),
                Err(e) => s.fail(title, e),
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

    fn close_sign_in_flow(&mut self, target: SignInTarget) -> bool {
        let Some(flow) = self.sign_in_flow_mut(target) else {
            return false;
        };
        let was_running = flow.is_running();
        let prev = std::mem::take(&mut flow.phase);
        flow.paste = false;
        flow.state = SignIn::default();
        flow.feed = None;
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

    pub fn toggle_resource(&mut self, kind: ResourceKind, path: &str) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        let Some(Ok(list)) = page.resources.as_mut() else {
            return;
        };
        let Some(item) = list.iter_mut().find(|r| r.kind == kind && r.path == path) else {
            return;
        };
        if page.resource_saving {
            return;
        }
        item.enabled = !item.enabled;
        let args = json!({"kind": kind, "path": path, "enabled": item.enabled});
        page.resource_saving = true;
        self.resources_call("set_resource", args);
    }

    fn resources_call(&mut self, tool: &'static str, args: Value) {
        self.api.call(
            tool,
            args,
            move |s, result: Result<Vec<Resource>, String>, _| {
                if tool == "set_resource"
                    && let Err(e) = result
                {
                    s.fail("Couldn't change pi's settings", e);
                    return s.resources_call("list_resources", json!({}));
                }
                let changed = tool == "set_resource" && result.is_ok();
                if let Some(page) = s.settings_page_mut() {
                    page.resources = Some(result);
                    page.resource_saving = false;
                }
                if changed {
                    s.load_tools();
                }
            },
        );
    }

    pub fn open_add_package(&mut self, kind: ResourceKind) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        if page.resource_saving {
            return;
        }
        let mut source = TextEdit::default();
        source.focused = true;
        page.add_package = Some(AddPackage {
            kind,
            source,
            error: None,
            installing: false,
        });
    }

    pub fn close_add_package(&mut self) {
        if let Some(page) = self.settings_page_mut()
            && !page
                .add_package
                .as_ref()
                .is_some_and(|form| form.installing)
        {
            page.add_package = None;
        }
    }

    pub fn install_package(&mut self) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        let Some(form) = page.add_package.as_mut() else {
            return;
        };
        let source = form.source.text.trim().to_owned();
        if page.resource_saving || source.is_empty() {
            return;
        }
        form.error = None;
        form.installing = true;
        page.resource_saving = true;
        self.api.call(
            "install_package",
            json!({ "source": source }),
            |s, result: Result<Vec<Resource>, String>, _| {
                let Some(page) = s.settings_page_mut() else {
                    return;
                };
                page.resource_saving = false;
                match (result, page.add_package.as_mut()) {
                    (Ok(list), _) => {
                        page.resources = Some(Ok(list));
                        page.add_package = None;
                        s.load_tools();
                    }
                    (Err(why), Some(form)) => {
                        form.installing = false;
                        form.error = Some(why);
                    }
                    (Err(why), None) => s.fail("Couldn't install the package", why),
                }
            },
        );
    }

    pub fn remove_package(&mut self, source: &str) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        if page.resource_saving {
            return;
        }
        page.resource_saving = true;
        page.removing = Some(source.to_owned());
        self.api.call(
            "remove_package",
            json!({ "source": source }),
            |s, result: Result<Vec<Resource>, String>, _| {
                let Some(page) = s.settings_page_mut() else {
                    return;
                };
                page.resource_saving = false;
                page.removing = None;
                match result {
                    Ok(list) => {
                        page.resources = Some(Ok(list));
                        s.load_tools();
                    }
                    Err(why) => s.fail("Couldn't remove the package", why),
                }
            },
        );
    }

    pub fn load_instructions(&mut self) {
        self.instructions_call("get_instructions", json!({}));
    }

    pub fn save_instructions(&mut self) {
        let Some(editor) = self.settings_page().map(|p| &p.instructions) else {
            return;
        };
        let Some(saved) = editor.saved().filter(|_| editor.changed()) else {
            return;
        };
        let args = json!({"content": editor.text.text, "expected": saved.content});
        self.instructions_call("save_instructions", args);
    }

    pub fn use_instructions(&mut self, agent: &str) {
        self.instructions_call("link_instructions", json!({ "agent": agent }));
    }

    fn instructions_call(&mut self, tool: &'static str, args: Value) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        if page.instructions.busy {
            return;
        }
        page.instructions.busy = true;
        self.api.call(
            tool,
            args,
            move |s, result: Result<Instructions, String>, _| {
                let Some(page) = s.settings_page_mut() else {
                    return;
                };
                let editor = &mut page.instructions;
                editor.busy = false;
                editor.error = None;
                match result {
                    // The text stays as it is, so the caret doesn't move while the user types.
                    Ok(saved) if tool == "save_instructions" => editor.loaded = Some(Ok(saved)),
                    Ok(loaded) => {
                        editor.text = TextEdit::new(loaded.content.clone().unwrap_or_default());
                        editor.loaded = Some(Ok(loaded));
                    }
                    Err(why) if tool == "get_instructions" => editor.loaded = Some(Err(why)),
                    Err(why) => editor.error = Some(why),
                }
            },
        );
    }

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
        let mut err = None;
        if let Some(page) = self.settings_page_mut()
            && page.mcp.op.id() == Some(id)
        {
            page.mcp.op = McpOp::Idle;
            match result {
                Ok(list) => page.mcp.list = Some(Ok(list)),
                Err(e) => err = Some(e),
            }
        }
        if let Some(e) = err {
            self.fail(fail_title, e);
            self.load_mcp_servers();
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
        let existing: Vec<String> = page
            .mcp
            .list
            .as_ref()
            .and_then(|res| res.as_ref().ok())
            .map(|list| list.servers.iter().map(|s| s.name.clone()).collect())
            .unwrap_or_default();
        let Some(form) = page.mcp.add.as_mut() else {
            return;
        };
        let payload = match build_add_mcp_payload(form, &existing) {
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
        if enabled {
            item.state = McpState::Connecting;
            item.error = None;
        } else {
            item.state = McpState::Disabled;
            item.tools.clear();
            item.error = None;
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

    pub fn close_settings(&mut self) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        let pairing = page.phone.pairing().is_some();
        let signing_in = page.accounts.sign_in.state.provider.is_some();
        let mcp_signing_in = page.mcp.sign_in.state.provider.is_some();
        let previous = page.previous.take();
        if signing_in {
            self.close_sign_in_flow(SignInTarget::Accounts);
        }
        if mcp_signing_in {
            self.close_sign_in_flow(SignInTarget::Mcp);
        }
        if pairing {
            self.api.call(
                "stop_linking_phone",
                json!({}),
                |_, _: Result<Value, String>, _| {},
            );
        }
        match previous {
            Some(id) => self.open_chat(id),
            None => self.new_chat(),
        }
        self.refresh_tour_data();
    }

    pub fn check_updates(&mut self) {
        self.check_update();
        self.check_pi_update();
        self.check_enabled_agent_tool_updates(true);
    }

    pub fn check_enabled_agent_tool_updates(&mut self, force: bool) {
        let Some(page) = self.settings_page() else {
            return;
        };
        let to_check: Vec<AgentTool> = [AgentTool::Web, AgentTool::Browser, AgentTool::Computer]
            .into_iter()
            .filter(|&tool| {
                let enabled = match tool {
                    AgentTool::Web => page
                        .tools
                        .status
                        .is_some_and(|s| s.web == ToolStatus::Ready),
                    AgentTool::Browser => page.settings.as_ref().is_some_and(|s| s.browser_use),
                    AgentTool::Computer => {
                        cfg!(target_os = "macos")
                            && page.settings.as_ref().is_some_and(|s| s.computer_use)
                    }
                };
                let entry = page.tools.update(tool);
                enabled && (force || (entry.state.is_none() && !entry.missing))
            })
            .collect();
        for tool in to_check {
            self.check_agent_tool_update(tool, force);
        }
    }

    pub fn check_agent_tool_update(&mut self, tool: AgentTool, force: bool) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        let entry = page.tools.update_mut(tool);
        if entry.state.as_ref().is_some_and(Update::is_busy) {
            return;
        }
        entry.state = Some(Update::Checking);
        entry.missing = false;
        entry.needs_permissions = false;
        self.api.call(
            "check_agent_tool_update",
            json!({ "tool": tool, "force": force }),
            move |s, result: Result<ToolUpdateCheck, String>, _| {
                let Some(page) = s.settings_page_mut() else {
                    return;
                };
                let entry = page.tools.update_mut(tool);
                if matches!(entry.state, Some(Update::Installing(_))) {
                    return;
                }
                match result {
                    Ok(check) => {
                        if check.installed.is_none() && check.error.is_none() {
                            entry.version = None;
                            entry.state = None;
                            entry.missing = true;
                        } else {
                            entry.missing = false;
                            if check.installed.is_some() {
                                entry.version = check.installed;
                            }
                            entry.state = Some(if let Some(err) = check.error {
                                Update::failed(err)
                            } else if let Some(version) = check.available {
                                Update::Available(version)
                            } else {
                                Update::Latest
                            });
                        }
                    }
                    Err(e) => {
                        entry.state =
                            Some(Update::failed(format!("Couldn't check for updates: {e}")));
                    }
                }
            },
        );
    }

    pub fn update_agent_tool(&mut self, tool: AgentTool) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        let entry = page.tools.update_mut(tool);
        let Some(Update::Available(version)) = &entry.state else {
            return;
        };
        entry.state = Some(Update::Installing(version.clone()));
        entry.needs_permissions = false;
        self.api.call(
            "update_agent_tool",
            json!({ "tool": tool }),
            move |s, result: Result<ToolUpdateOutcome, String>, _| {
                let Some(page) = s.settings_page_mut() else {
                    return;
                };
                match result {
                    Ok(ToolUpdateOutcome::Done { version, status }) => {
                        let entry = page.tools.update_mut(tool);
                        if version.is_some() {
                            entry.version = version;
                        }
                        entry.missing = status == ToolStatus::Missing;
                        entry.needs_permissions = status == ToolStatus::NeedsPermissions;
                        entry.state = (!entry.missing).then_some(Update::Latest);
                        if let Some(statuses) = page.tools.status.as_mut() {
                            statuses.set(tool, status);
                        }
                    }
                    Ok(ToolUpdateOutcome::Failed { error, log }) => {
                        page.tools.update_mut(tool).state = Some(Update::Failed {
                            message: error,
                            log,
                        });
                    }
                    Err(e) => {
                        page.tools.update_mut(tool).state = Some(Update::failed(e));
                    }
                }
            },
        );
    }

    pub fn check_update(&mut self) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        if matches!(page.update, Update::Installing(_)) {
            return;
        }
        page.update = Update::Checking;
        self.api.run(
            |_| async { tokio::task::spawn_blocking(update::available).await },
            |s, result, _| {
                // The update notice may have started an install meanwhile.
                let Some(page) = s
                    .settings_page_mut()
                    .filter(|p| !matches!(p.update, Update::Installing(_)))
                else {
                    return;
                };
                page.update = match result.map_err(anyhow::Error::from).and_then(|r| r) {
                    Ok(Some(version)) => Update::Available(version),
                    Ok(None) => Update::Latest,
                    Err(e) => Update::failed(format!("Couldn't check for updates: {e:#}")),
                };
            },
        );
    }

    /// Runs at most once an hour across both windows and restarts while a window is shown.
    pub fn check_release(&mut self) {
        let now = Utc::now();
        let last = self.prefs.borrow().release_checked;
        if let Some(at) = last
            && now >= at
            && let Ok(left) = (RELEASE_CHECK_EVERY - (now - at)).to_std()
            && !left.is_zero()
        {
            self.schedule_release_check(left.max(Duration::from_secs(1)));
            return;
        }
        self.prefs.borrow_mut().release_checked = Some(now);
        self.save_prefs();
        self.schedule_release_check(RELEASE_CHECK_WAIT);
        self.api.run(
            |_| async { tokio::task::spawn_blocking(update::available).await },
            move |s, result, _| match result.map_err(anyhow::Error::from).and_then(|r| r) {
                Ok(Some(version)) => {
                    if s.prefs.borrow().dismissed_release.as_ref() != Some(&version) {
                        s.release_notice = Some(version.clone());
                        s.api.peer().update(|s, _| s.release_notice = Some(version));
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    eprintln!("checking for updates: {e:#}");
                    s.prefs.borrow_mut().release_checked = last;
                    s.save_prefs();
                }
            },
        );
    }

    fn schedule_release_check(&mut self, after: Duration) {
        if self.release_check_scheduled {
            return;
        }
        self.release_check_scheduled = true;
        self.api.run(
            move |_| async move { tokio::time::sleep(after).await },
            |s, (), _| {
                s.release_check_scheduled = false;
                if s.shown {
                    s.check_release();
                }
            },
        );
    }

    pub fn dismiss_release(&mut self) {
        let Some(version) = self.release_notice.take() else {
            return;
        };
        self.prefs.borrow_mut().dismissed_release = Some(version);
        self.save_prefs();
        self.api.peer().update(|s, _| s.release_notice = None);
    }

    pub fn open_updated_release_notes(&mut self, tx: &mut Tx) {
        let Some(version) = self.updated_notice.clone() else {
            return;
        };
        if self.open_release_notes(&version, tx) {
            self.dismiss_updated();
        }
    }

    pub fn open_release_notes(&mut self, version: &str, tx: &mut Tx) -> bool {
        let opened = tx.open_url(&update::release_page(version));
        if let Err(e) = &opened {
            self.fail("Couldn't open the release notes", e.to_string());
        }
        opened.is_ok()
    }

    pub fn report_bug(&mut self, tx: &mut Tx) {
        let pi = match &self.setup.pi {
            PiState::Installed(info) => Some(info.version.as_str()),
            _ => None,
        };
        if let Err(e) = tx.open_url(&update::bug_report_page(pi)) {
            self.fail("Couldn't open the bug report", e.to_string());
        }
    }

    pub fn dismiss_updated(&mut self) {
        if self.updated_notice.take().is_some() {
            self.api.peer().update(|s, _| s.updated_notice = None);
        }
    }

    pub fn install_release(&mut self, tx: &mut Tx) {
        let Some(version) = self.release_notice.take() else {
            return;
        };
        if self.window == Window::Quick {
            self.api.peer().update(|s, tx| {
                s.release_notice = Some(version);
                s.install_release(tx);
            });
            return self.hide();
        }
        self.api.peer().update(|s, _| s.release_notice = None);
        self.open_settings();
        self.show_settings_section(Section::About);
        if let Some(page) = self.settings_page_mut()
            && !matches!(page.update, Update::Installing(_))
        {
            page.update = Update::Available(version);
            self.install_update(tx);
        }
    }

    #[cfg(target_os = "linux")]
    pub fn install_update(&mut self, tx: &mut Tx) {
        if let Some(page) = self.settings_page_mut()
            && let Update::Available(version) = &page.update
            && let Err(e) = tx.open_url(&update::release_page(version))
        {
            page.update = Update::failed(format!("Couldn't open the release page: {e}"));
        }
    }

    #[cfg(any(target_os = "macos", windows))]
    pub fn install_update(&mut self, _tx: &mut Tx) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        let Update::Available(version) = &page.update else {
            return;
        };
        let version = version.clone();
        page.update = Update::Installing(version.clone());
        self.api.run(
            move |_| async move { tokio::task::spawn_blocking(move || update::install(&version)).await },
            |s, result, tx| {
                let done = result
                    .map_err(anyhow::Error::from)
                    .and_then(|r| r)
                    .and_then(|app| update::relaunch(&app));
                match done {
                    Ok(()) => tx.quit(),
                    Err(e) => {
                        let message = format!("{e:#}");
                        if let Some(page) = s.settings_page_mut() {
                            page.update = Update::failed(format!("Couldn't update: {message}"));
                        } else {
                            s.fail("Couldn't update", message);
                        }
                    }
                }
            },
        );
    }

    pub(super) fn load_settings(&mut self) {
        self.api.call(
            "get_settings",
            json!({}),
            |s, result: Result<Settings, String>, _| {
                if let Ok(settings) = &result {
                    s.show_expand_tools(settings.expand_tools);
                }
                let check_about = s
                    .settings_page()
                    .is_some_and(|p| p.section == Section::About);
                if let Some(page) = s.settings_state_mut() {
                    match result {
                        Ok(settings) => {
                            page.settings = Some(settings);
                            page.error = None;
                        }
                        Err(e) => page.error = Some(e),
                    }
                }
                if check_about {
                    s.check_enabled_agent_tool_updates(false);
                }
            },
        );
    }

    pub fn toggle_chat_model(&mut self, id: &str) {
        let all: Vec<String> = self
            .catalog
            .ready()
            .unwrap_or_default()
            .iter()
            .map(|m| m.id.clone())
            .collect();
        self.change_settings(|v| {
            if v.chat_models.is_empty() {
                v.chat_models.clone_from(&all);
            }
            match v.chat_models.iter().position(|m| m == id) {
                Some(at) => {
                    v.chat_models.remove(at);
                }
                None => v.chat_models.push(id.to_owned()),
            }
            // Picking every model is the same as picking none, so new models show up too.
            if all.iter().all(|m| v.chat_models.contains(m)) {
                v.chat_models.clear();
            }
        });
    }

    pub fn change_settings(&mut self, change: impl FnOnce(&mut Settings)) {
        let Some(page) = self.settings_state_mut() else {
            return;
        };
        let Some(settings) = page.settings.as_mut() else {
            return;
        };
        let old = settings.clone();
        change(settings);
        if *settings == old {
            return;
        }
        let expand_tools = settings.expand_tools;
        let args = json!(settings);
        self.show_expand_tools(expand_tools);
        self.api.call(
            "set_settings",
            args,
            move |s, result: Result<Settings, String>, _| {
                let saved = match result {
                    Ok(saved) => saved,
                    Err(e) => {
                        s.fail("Couldn't change the setting", e);
                        old
                    }
                };
                s.show_expand_tools(saved.expand_tools);
                if let Some(page) = s.settings_state_mut() {
                    page.settings = Some(saved);
                }
            },
        );
    }

    pub(super) fn load_tools(&mut self) {
        self.api.call(
            "agent_tool_status",
            json!({}),
            |s, result: Result<ToolStatuses, String>, _| {
                let check_about = s
                    .settings_page()
                    .is_some_and(|p| p.section == Section::About);
                if let Some(page) = s.settings_state_mut() {
                    match result {
                        Ok(status) => {
                            page.tools.status = Some(status);
                            page.tools.failed = None;
                        }
                        Err(e) => page.tools.failed = Some(e),
                    }
                }
                if check_about {
                    s.check_enabled_agent_tool_updates(false);
                }
            },
        );
    }

    pub fn toggle_agent_tool(&mut self, tool: AgentTool) {
        let Some(page) = self.settings_state_mut() else {
            return;
        };
        if tool == AgentTool::Web {
            page.tools.outcome = None;
            return match page.tools.status.map(|status| status.web) {
                Some(ToolStatus::Ready) => self.set_web_access(false),
                Some(ToolStatus::Disabled) => self.set_web_access(true),
                Some(ToolStatus::Missing) => page.tools.confirm = Some(AgentTool::Web),
                _ => {}
            };
        }
        if page.settings.as_ref().is_some_and(|v| v.gui_tool(tool)) {
            return self.change_settings(|v| v.set_gui_tool(tool, false));
        }
        page.tools.outcome = None;
        match page.tools.status.and_then(|status| status.get(tool)) {
            Some(ToolStatus::Ready) => self.change_settings(|v| v.set_gui_tool(tool, true)),
            Some(ToolStatus::Missing) => page.tools.confirm = Some(tool),
            Some(ToolStatus::NeedsPermissions | ToolStatus::Unpaired) => {
                self.set_up_agent_tool(tool);
            }
            Some(ToolStatus::Disabled) | None => {}
        }
    }

    fn set_web_access(&mut self, enabled: bool) {
        let Some(page) = self.settings_state_mut() else {
            return;
        };
        if page.tools.running.is_some() {
            return;
        }
        page.tools.confirm = None;
        page.tools.running = Some(AgentTool::Web);
        self.api.call(
            "set_web_access",
            json!({ "enabled": enabled }),
            move |s, result: Result<ToolStatus, String>, _| {
                if let Some(page) = s.settings_state_mut() {
                    page.tools.running = None;
                    if let Ok(status) = result {
                        if let Some(all) = page.tools.status.as_mut() {
                            all.web = status;
                        }
                        page.resources = None;
                    }
                }
                if let Err(error) = result {
                    s.fail("Couldn't change Web access", error);
                    s.load_tools();
                }
            },
        );
    }

    pub fn cancel_agent_tool_setup(&mut self) {
        if let Some(page) = self.settings_state_mut() {
            page.tools.confirm = None;
            page.tools.pairing = None;
        }
    }

    pub fn set_up_agent_tool(&mut self, tool: AgentTool) {
        let Some(page) = self.settings_state_mut() else {
            return;
        };
        if page.tools.running.is_some() {
            return;
        }
        page.tools.confirm = None;
        page.tools.running = Some(tool);
        self.api.call(
            "set_up_agent_tool",
            json!({"tool": tool}),
            move |s, result: Result<Setup, String>, tx| {
                let Some(page) = s.settings_state_mut() else {
                    return;
                };
                page.tools.running = None;
                let outcome = match result {
                    Ok(Setup::Pair { code, url }) => {
                        page.tools.pairing = Some(BrowserPairing {
                            code: code.clone(),
                            until: Instant::now() + PAIRING_CODE_LIFE,
                        });
                        // The app opens it, since the browser is where the app is, which isn't
                        // the engine's computer in WSL.
                        if let Err(e) = tx.open_url(&url) {
                            eprintln!("opening the Chrome Web Store: {e}");
                        }
                        s.wait_for_pairing(code);
                        return;
                    }
                    Ok(Setup::Done(status)) => {
                        if let Some(all) = page.tools.status.as_mut() {
                            all.set(tool, status);
                        }
                        let error = match status {
                            ToolStatus::Ready => None,
                            ToolStatus::Disabled => Some("It is still disabled in pi's settings."),
                            ToolStatus::NeedsPermissions => {
                                Some("Accessibility and Screen Recording are still off.")
                            }
                            ToolStatus::Unpaired => Some("No browser has the browse extension."),
                            ToolStatus::Missing => Some("It still isn't installed."),
                        };
                        match error {
                            None => Outcome::Done,
                            Some(error) => Outcome::Failed {
                                error: error.to_owned(),
                                log: None,
                            },
                        }
                    }
                    Ok(Setup::Failed { error, log }) => Outcome::Failed { error, log },
                    Err(error) => Outcome::Failed { error, log: None },
                };
                let done = matches!(outcome, Outcome::Done);
                page.tools.outcome = Some((tool, outcome));
                if !done {
                    // A failed setup may still have installed the tool.
                    s.load_tools();
                } else if tool == AgentTool::Web {
                    page.resources = None;
                } else {
                    s.change_settings(|v| v.set_gui_tool(tool, true));
                }
            },
        );
    }

    fn wait_for_pairing(&mut self, code: String) {
        self.api.run(
            |_| tokio::time::sleep(PAIRING_CHECK_EVERY),
            move |s, (), _| s.check_pairing(code),
        );
    }

    /// Stops once a browser redeems the code, it expires, or the user cancels.
    fn check_pairing(&mut self, code: String) {
        let Some(page) = self.settings_state_mut() else {
            return;
        };
        let tools = &mut page.tools;
        let Some(pairing) = tools.pairing.as_ref().filter(|p| p.code == code) else {
            return;
        };
        if Instant::now() >= pairing.until {
            tools.pairing = None;
            tools.outcome = Some((
                AgentTool::Browser,
                Outcome::Failed {
                    error: "the code expired. Turn it on again for a new one.".to_owned(),
                    log: None,
                },
            ));
            return;
        }
        self.api.call(
            "agent_tool_status",
            json!({}),
            move |s, result: Result<ToolStatuses, String>, _| {
                let Some(page) = s.settings_state_mut() else {
                    return;
                };
                if page.tools.pairing.as_ref().is_none_or(|p| p.code != code) {
                    return;
                }
                match result {
                    Ok(status) if status.browser == ToolStatus::Ready => {
                        page.tools.status = Some(status);
                        page.tools.pairing = None;
                        page.tools.outcome = Some((AgentTool::Browser, Outcome::Done));
                        s.change_settings(|v| v.set_gui_tool(AgentTool::Browser, true));
                    }
                    Ok(_) => s.wait_for_pairing(code),
                    Err(e) => {
                        eprintln!("checking browse's pairing: {e}");
                        s.wait_for_pairing(code);
                    }
                }
            },
        );
    }

    pub fn load_phone(&mut self) {
        self.phone_call(
            "get_phone_link",
            json!({}),
            "Couldn't load the phone's link",
        );
    }

    pub fn link_phone(&mut self) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        let relay = page
            .phone
            .link()
            .is_none()
            .then(|| page.phone.relay.text.trim().to_owned());
        self.phone_call(
            "link_phone",
            json!({ "relay": relay }),
            "Couldn't link a phone",
        );
    }

    pub fn stop_linking_phone(&mut self) {
        self.phone_call("stop_linking_phone", json!({}), "Couldn't stop linking");
    }

    pub fn confirm_unlink(&mut self, phone: Option<String>) {
        if let Some(page) = self.settings_page_mut() {
            page.phone.confirm_unlink = phone;
        }
    }

    pub fn unlink_phone(&mut self, phone: &str) {
        self.confirm_unlink(None);
        self.phone_call(
            "unlink_phone",
            json!({"phone": phone}),
            "Couldn't unlink the phone",
        );
    }

    fn phone_call(&mut self, tool: &'static str, args: Value, failed: &'static str) {
        self.api.call(
            tool,
            args,
            move |s, result: Result<PhoneLink, String>, _| {
                match result {
                    Ok(state) => s.show_phone(state),
                    Err(e) if tool == "get_phone_link" => {
                        if let Some(page) = s.settings_page_mut() {
                            page.phone.error = Some(e);
                        }
                    }
                    Err(e) => s.fail(failed, e),
                }
                s.sync_tick();
            },
        );
    }

    fn show_phone(&mut self, state: PhoneLink) {
        let Some(page) = self.settings_page() else {
            return;
        };
        let shown = page.phone.qr.as_ref().map(|(url, _)| url.as_str());
        let fresh = match &state.pairing {
            Some(Pairing::Waiting { url }) if shown != Some(url) => self
                .images
                .as_ref()
                .and_then(|images| qr_code(images, url))
                .map(|qr| (url.clone(), qr)),
            _ => None,
        };
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        if page.phone.state.is_none() {
            page.phone.relay = TextEdit::new(state.relay.clone());
        }
        let was_waiting = matches!(page.phone.pairing(), Some(Pairing::Waiting { .. }));
        let linked = state.pairing == Some(Pairing::Linked);
        if fresh.is_some() || !matches!(state.pairing, Some(Pairing::Waiting { .. })) {
            page.phone.qr = fresh;
        }
        page.phone.state = Some(state);
        page.phone.error = None;
        if linked {
            if was_waiting {
                self.notify("Phone linked");
            }
            self.stop_linking_phone();
        }
    }

    pub fn register_saved_shortcut(&mut self) {
        let saved = self.prefs.borrow().shortcut.clone();
        let Some(saved) = saved else { return };
        let registered = saved
            .parse()
            .and_then(|shortcut| self.register_shortcut(shortcut));
        if let Err(e) = registered {
            eprintln!("the shortcut {saved}: {e}");
        }
    }

    pub fn change_shortcut(&mut self, shortcut: Option<&Shortcut>) -> Result<(), ShortcutError> {
        match shortcut {
            Some(shortcut) => self.register_shortcut(shortcut.clone())?,
            None => {
                if let Some(old) = self.hotkey.take() {
                    drop(self.quick().unregister_shortcut(old));
                }
            }
        }
        self.prefs.borrow_mut().shortcut = shortcut.map(Shortcut::to_string);
        self.save_prefs();
        #[cfg(target_os = "macos")]
        {
            let main = match self.window {
                Window::Main => self.api.app(),
                Window::Quick => self.api.peer(),
            };
            if let Err(e) = main.set_menu(crate::menu::items(Window::Main, shortcut.cloned())) {
                eprintln!("updating the menu bar: {e}");
            }
        }
        Ok(())
    }

    pub(super) fn load_expand_tools(&mut self) {
        self.api.call(
            "get_settings",
            json!({}),
            |s, result: Result<Settings, String>, _| match result {
                Ok(settings) => s.show_expand_tools(settings.expand_tools),
                Err(e) => eprintln!("get_settings: {e}"),
            },
        );
    }

    fn show_expand_tools(&mut self, on: bool) {
        if self.expand_tools.replace(on) != on {
            self.api.peer().update(|_, _| {});
        }
    }

    fn register_shortcut(&mut self, shortcut: Shortcut) -> Result<(), ShortcutError> {
        let quick = self.quick();
        let id = quick.register_shortcut(shortcut, |s, _| s.toggle_window())?;
        if let Some(old) = self.hotkey.replace(Some(id)) {
            drop(quick.unregister_shortcut(old));
        }
        Ok(())
    }

    fn registered_shortcut(&self) -> Option<Shortcut> {
        self.prefs.borrow().shortcut.as_deref()?.parse().ok()
    }

    fn quick(&self) -> rune::AppHandle<State> {
        match self.window {
            Window::Quick => self.api.app().clone(),
            Window::Main => self.api.peer().clone(),
        }
    }
}

fn build_add_mcp_payload(form: &AddMcpForm, existing: &[String]) -> Result<Value, String> {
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
    if existing.iter().any(|s| s == name) {
        return Err(format!("MCP server \"{name}\" already exists."));
    }
    let normalized = name.replace('-', "_");
    if let Some(other) = existing.iter().find(|s| s.replace('-', "_") == normalized) {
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

fn qr_code(images: &rune::ImageCache, url: &str) -> Option<Image> {
    let code = QrCode::new(url.as_bytes())
        .inspect_err(|e| eprintln!("making the QR code: {e}"))
        .ok()?;
    let svg = code
        .render::<svg::Color>()
        .dark_color(svg::Color("#000000"))
        .light_color(svg::Color("#ffffff"))
        .build();
    Some(images.svg(svg.into_bytes(), QR_SIZE, 2.0))
}
