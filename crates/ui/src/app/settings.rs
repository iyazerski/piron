mod accounts;
mod agent_tools;
mod general;
mod import;
mod mcp;
mod phone;
mod resources;
mod updates;

use std::collections::HashMap;
use std::time::Instant;

use rune::{Image, TextEdit};
use rune_kit::{NumberFieldState, SelectState, ShortcutRecorderState};
use serde_json::{Value, json};

use super::{ModelSelectorState, Page, State, Window};
use crate::client::Subscription;
use crate::data::{
    Account, AgentTool, CustomProvider, Harness, HarnessImport, ImportReport, Instructions,
    LinkStatus, McpList, Pairing, PhoneLink, QuotaWindow, RelayLink, Resource, ResourceKind,
    Settings, SignIn, ToolStatus, ToolStatuses,
};

pub const QR_SIZE: f32 = 184.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    General,
    Appearance,
    Models,
    AgentTools,
    Instructions,
    Resources,
    Mcp,
    Import,
    Phone,
    About,
}

pub struct SettingsPage {
    pub section: Section,
    pub settings: Option<Settings>,
    pub dictation: Option<crate::data::DictationStatus>,
    #[cfg(windows)]
    pub startup: Option<
        windows::core::Result<(
            windows::ApplicationModel::StartupTask,
            windows::ApplicationModel::StartupTaskState,
        )>,
    >,
    dictation_timer: Option<crate::api::Timer>,
    pub error: Option<String>,
    pub shortcut: ShortcutRecorderState,
    pub context_window: NumberFieldState,
    pub model: ModelSelectorState,
    pub gui_model: ModelSelectorState,
    pub tools: Tools,
    /// Listing them starts a pi, so they load when their section first shows.
    pub resources: Option<Result<Vec<Resource>, String>>,
    pub selected_sources: HashMap<ResourceKind, String>,
    /// A switch, install, or removal is saving; the next one waits, since each rewrites pi's
    /// settings.
    pub resource_saving: bool,
    pub add_package: Option<AddPackage>,
    pub removing: Option<String>,
    pub instructions: InstructionsEditor,
    pub mcp: Mcp,
    pub accounts: Accounts,
    pub import: ImportState,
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
    fn id(&self) -> Option<u64> {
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

pub struct EndpointForm {
    pub api: String,
    pub api_picker: SelectState,
    pub base_url: TextEdit,
    pub models: TextEdit,
    pub fetching: bool,
    pub error: Option<String>,
}

impl Default for EndpointForm {
    fn default() -> Self {
        Self {
            api: "openai-completions".to_owned(),
            api_picker: SelectState::default(),
            base_url: TextEdit::default(),
            models: TextEdit::default(),
            fetching: false,
            error: None,
        }
    }
}

#[derive(Default)]
pub struct CustomProviderForm {
    pub editing: bool,
    pub name: TextEdit,
    pub id: TextEdit,
    pub id_edited: bool,
    pub api_key: TextEdit,
    pub has_models_json_key: bool,
    pub auth_header: bool,
    pub endpoints: Vec<EndpointForm>,
    pub error: Option<String>,
    pub saving: bool,
    pub confirm_remove: bool,
    pub removing: bool,
    pub model_names: HashMap<String, String>,
}

impl CustomProviderForm {
    pub fn is_busy(&self) -> bool {
        self.saving || self.removing
    }
}

#[derive(Default)]
pub struct ProviderPicker {
    pub open: bool,
    pub search: TextEdit,
    pub active: usize,
}

impl ProviderPicker {
    pub fn close(&mut self) {
        self.open = false;
        self.search.focused = false;
    }
}

/// pi's providers and their sign-in. Listing them starts a pi, so they load when their section
/// first shows.
#[derive(Default)]
pub struct Accounts {
    pub list: Option<Result<Vec<Account>, String>>,
    pub custom: Vec<CustomProvider>,
    pub custom_form: Option<CustomProviderForm>,
    pub picker: ProviderPicker,
    /// Provider shown in Models, independent of the pending sign-in.
    pub selected: Option<String>,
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

    pub fn custom_provider(&self, provider: &str) -> Option<&CustomProvider> {
        self.custom.iter().find(|p| p.id == provider)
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
pub struct ImportState {
    pub status: Option<Result<Vec<HarnessImport>, String>>,
    pub loading: bool,
    pub importing: Option<(Harness, bool)>,
    pub peer: Option<Value>,
    #[cfg(windows)]
    pub distribution: Option<String>,
    #[cfg(windows)]
    pub distributions: Vec<String>,
    pub last_report: Option<ImportReport>,
    pub error: Option<String>,
}

impl ImportState {
    pub fn unsynced_total(&self) -> usize {
        self.status
            .as_ref()
            .and_then(|res| res.as_ref().ok())
            .map_or(0, |list| list.iter().map(|h| h.unsynced).sum())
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
            dictation: None,
            #[cfg(windows)]
            startup: None,
            dictation_timer: None,
            error: None,
            shortcut,
            context_window: NumberFieldState::empty(),
            model: ModelSelectorState::default(),
            gui_model: ModelSelectorState::default(),
            tools: Tools::default(),
            resources: None,
            selected_sources: HashMap::new(),
            resource_saving: false,
            add_package: None,
            removing: None,
            instructions: InstructionsEditor::default(),
            mcp: Mcp::default(),
            accounts: Accounts::default(),
            import: ImportState::default(),
            phone: Phone::default(),
            update,
            previous,
        }
    }

    pub fn for_tour() -> Self {
        Self::new(
            Section::Models,
            ShortcutRecorderState::new(None),
            Update::Latest,
            None,
        )
    }

    /// Whether chats can use the tool. Web access is on when pi has its package.
    pub fn supports_computer_use(&self) -> bool {
        self.tools
            .status
            .as_ref()
            .is_some_and(|s| s.computer.is_some() || s.errors.computer.is_some())
    }

    pub fn tool_enabled(&self, tool: AgentTool) -> bool {
        match tool {
            AgentTool::Web => self
                .tools
                .status
                .as_ref()
                .is_some_and(|all| all.web == Some(ToolStatus::Ready)),
            AgentTool::Browser | AgentTool::Computer => {
                self.settings.as_ref().is_some_and(|v| v.gui_tool(tool))
            }
        }
    }

    pub fn close_open_picker(&mut self) -> bool {
        for picker in [&mut self.model, &mut self.gui_model] {
            if picker.is_open() {
                picker.close();
                return true;
            }
        }
        if self.accounts.picker.open {
            self.accounts.picker.close();
            return true;
        }
        if let Some(form) = &mut self.accounts.custom_form {
            for endpoint in &mut form.endpoints {
                if endpoint.api_picker.is_open() {
                    endpoint.api_picker.close();
                    return true;
                }
            }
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
            #[cfg(windows)]
            self.refresh_startup();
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
        match section {
            #[cfg(windows)]
            Section::General if page.startup.is_some() => self.refresh_startup(),
            Section::Models if page.accounts.list.is_none() => self.load_accounts(),
            Section::Instructions if page.instructions.loaded.is_none() => self.load_instructions(),
            Section::Resources if page.resources.is_none() => {
                self.resources_call("list_resources", json!({}));
            }
            Section::Mcp if page.mcp.list.is_none() => self.load_mcp_servers(),
            Section::Import if page.import.status.is_none() && !page.import.loading => {
                self.load_import_status();
            }
            Section::About => {
                self.check_pi_info();
                self.check_enabled_agent_tool_updates(false);
            }
            _ => {}
        }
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
}
