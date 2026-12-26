use super::{Page, SettingsPage, State, Update, Window};
use crate::setup::{self, PiInfo, Status};
use crate::update;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum PiState {
    #[default]
    Unknown,
    Checking,
    Installed(PiInfo),
    Missing,
    Installing(String),
    Failed {
        message: String,
        log: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TourStep {
    Pi,
    Accounts,
    AgentTools,
    Import,
}

impl TourStep {
    pub const ALL: [Self; 4] = [Self::Pi, Self::Accounts, Self::AgentTools, Self::Import];

    pub fn label(self) -> &'static str {
        match self {
            Self::Pi => "1. Install pi",
            Self::Accounts => "2. Accounts",
            Self::AgentTools => "3. Agent tools",
            Self::Import => "4. Import chats",
        }
    }
}

pub struct Tour {
    pub step: TourStep,
    pub settings: Box<SettingsPage>,
}

impl Tour {
    pub fn new(step: TourStep) -> Self {
        Self {
            step,
            settings: Box::new(SettingsPage::for_tour()),
        }
    }
}

#[derive(Default)]
pub struct SetupState {
    pub status: Option<Status>,
    pub pi: PiState,
    pub(super) cancel_install: Option<tokio::sync::oneshot::Sender<()>>,
    /// None until pi's version is known. Kept here, not on the settings page, so an update
    /// outlives the page and a reopened page can't start a second one.
    pub pi_update: Option<Update>,
    pub tour: Option<Tour>,
    pub dismissed: bool,
}

impl SetupState {
    pub(super) fn pi_update_finished(&mut self, result: Result<PiInfo, setup::InstallError>) {
        let Some(Update::Installing(version)) = &self.pi_update else {
            return;
        };
        self.pi_update = Some(match result {
            Ok(info) => {
                // A custom command can succeed without updating the pi Piron finds.
                let outcome = match update::newer(version, &info.version) {
                    Ok(false) => Update::Latest,
                    Ok(true) => Update::failed(format!(
                        "pi update finished, but {} is still version {}.",
                        info.location, info.version
                    )),
                    Err(e) => Update::failed(format!("Couldn't verify the pi update: {e:#}")),
                };
                self.pi = PiState::Installed(info);
                outcome
            }
            Err(e) => Update::Failed {
                message: e.message,
                log: e.log,
            },
        });
    }
}

impl State {
    pub fn shows_setup(&self) -> bool {
        if self.window != Window::Main || matches!(self.page, Page::Settings(_)) {
            return false;
        }
        if self.setup.tour.is_some() {
            return true;
        }
        if self.setup.dismissed {
            return false;
        }
        matches!(
            &self.setup.status,
            Some(status) if !matches!(status, Status::Ready)
        )
    }

    pub fn check_setup_on_open(&mut self) {
        if self.window != Window::Main || self.setup.status.is_some() {
            return;
        }
        // Windows first checks the saved environment or offers both choices.
        self.check_setup_inner(!cfg!(windows));
    }

    pub fn check_setup(&mut self) {
        self.check_setup_inner(false);
    }

    fn check_setup_inner(&mut self, silent: bool) {
        if self.window != Window::Main || self.is_setup_installing() {
            return;
        }
        #[cfg(windows)]
        if crate::ENVIRONMENT.get().is_none() {
            self.setup.status = Some(Status::ChooseEnvironment);
            return;
        }
        if !silent {
            self.setup.status = Some(Status::Checking);
        }
        #[cfg(windows)]
        let preferred = self.prefs.borrow().wsl_distribution.clone();
        self.api.run(
            move |_| async move {
                #[cfg(windows)]
                if !crate::native_windows() {
                    return crate::wsl::inspect(preferred.as_deref()).await;
                }
                setup::inspect().await
            },
            |s, result, _| s.setup_result(result),
        );
    }

    #[cfg(windows)]
    pub fn select_environment(&mut self, environment: crate::prefs::Environment) {
        self.prefs.borrow_mut().environment = Some(environment);
        self.save_prefs();
        // Never retarget a live engine or its subscriptions. Later changes apply on restart.
        if crate::ENVIRONMENT.set(environment).is_ok() {
            self.check_setup();
        }
    }

    #[cfg(windows)]
    pub fn choose_wsl(&mut self, name: String) {
        self.setup.status = Some(Status::Checking);
        self.api.run(
            move |_| async move { crate::wsl::probe(&name).await },
            |s, result, _| {
                if let Some(name) = crate::wsl::distribution() {
                    s.prefs.borrow_mut().wsl_distribution = Some(name.to_owned());
                    s.save_prefs();
                }
                s.setup_result(result);
            },
        );
    }

    fn is_setup_installing(&self) -> bool {
        #[cfg(windows)]
        if matches!(self.setup.status, Some(Status::InstallingEngine)) {
            return true;
        }
        matches!(self.setup.status, Some(Status::InstallingPi(_)))
            || matches!(self.setup.pi, PiState::Installing(_))
            || self.pi_updating()
    }

    fn pi_updating(&self) -> bool {
        matches!(self.setup.pi_update, Some(Update::Installing(_)))
    }

    fn setup_result(&mut self, result: anyhow::Result<Status>) {
        let status = result.unwrap_or_else(|e| Status::Failed {
            message: format!("{e:#}"),
            log: None,
        });
        match &status {
            Status::Ready => {
                self.setup.dismissed = false;
                if matches!(self.setup.pi, PiState::Missing | PiState::Failed { .. }) {
                    self.setup.pi = PiState::Unknown;
                }
            }
            Status::NeedsPi(_) => {
                self.setup.pi = PiState::Missing;
            }
            _ => {}
        }
        self.setup.status = Some(status);

        #[cfg(windows)]
        if let Some(Status::NeedsEngine(distribution)) = &self.setup.status
            && self.prefs.borrow().managed_wsl.as_ref() == Some(distribution)
        {
            self.setup_engine();
            return;
        }

        match &self.setup.status {
            Some(Status::NeedsPi(_)) if self.prefs.borrow().needs_onboarding() => {
                if self.setup.tour.is_none() {
                    self.setup.tour = Some(Tour::new(TourStep::Pi));
                }
            }
            Some(Status::Ready) => {
                if !self.engine_up {
                    self.api.kickstart_engine();
                }
                self.advance_tour_to_accounts(true);
            }
            _ => {}
        }
    }

    pub fn install_pi(&mut self) {
        if self.is_setup_installing() {
            return;
        }
        let on_setup_screen = self.setup.tour.is_some()
            || matches!(
                self.setup.status,
                Some(Status::NeedsPi(_) | Status::Failed { .. })
            );
        let (cancel, cancelled) = tokio::sync::oneshot::channel();
        self.setup.cancel_install = Some(cancel);
        let stage = "Looking for pi…".to_owned();
        self.setup.pi = PiState::Installing(stage.clone());
        if on_setup_screen {
            self.setup.status = Some(Status::InstallingPi(stage));
        }
        let app = self.api.app().clone();
        self.api.run(
            move |_| async move {
                setup::install_pi(cancelled, move |stage| {
                    app.update(move |s, _| {
                        if let PiState::Installing(label) = &mut s.setup.pi {
                            label.clone_from(&stage);
                        }
                        if let Some(Status::InstallingPi(label)) = &mut s.setup.status {
                            *label = stage;
                        }
                    })
                })
                .await
            },
            move |s, result, _| s.pi_install_finished(result, on_setup_screen),
        );
    }

    pub fn cancel_pi_install(&mut self) {
        if let Some(cancel) = self.setup.cancel_install.take() {
            let _ = cancel.send(());
        }
    }

    fn pi_install_finished(
        &mut self,
        result: Result<PiInfo, setup::InstallError>,
        on_setup_screen: bool,
    ) {
        self.setup.cancel_install = None;
        match result {
            Ok(info) => {
                self.setup.pi = PiState::Installed(info);
                self.check_pi_update();
                self.setup.status = Some(Status::Ready);
                self.setup.dismissed = false;
                self.api.kickstart_engine();
                self.advance_tour_to_accounts(on_setup_screen);
            }
            Err(error) => {
                if on_setup_screen {
                    self.setup.status = Some(Status::Failed {
                        message: error.message.clone(),
                        log: error.log.clone(),
                    });
                }
                self.setup.pi = PiState::Failed {
                    message: error.message,
                    log: error.log,
                };
            }
        }
    }

    pub fn check_pi_info(&mut self) {
        if matches!(self.setup.pi, PiState::Checking | PiState::Installing(_)) || self.pi_updating()
        {
            return;
        }
        self.setup.pi = PiState::Checking;
        self.api.run(
            |_| async { setup::inspect_pi().await },
            |s, result, _| match result {
                Ok(Some(info)) => {
                    s.setup.pi = PiState::Installed(info);
                    if matches!(
                        s.setup.status,
                        Some(Status::NeedsPi(_) | Status::Failed { .. })
                    ) {
                        s.setup.status = Some(Status::Ready);
                    }
                    if !s.engine_up {
                        s.api.kickstart_engine();
                    }
                    s.check_pi_update();
                }
                Ok(None) => {
                    s.setup.pi = PiState::Missing;
                }
                Err(e) => {
                    s.setup.pi = PiState::Failed {
                        message: format!("{e:#}"),
                        log: None,
                    };
                }
            },
        );
    }

    /// Asks pi.dev only while Settings is open, where the result shows.
    pub fn check_pi_update(&mut self) {
        let PiState::Installed(info) = &self.setup.pi else {
            return;
        };
        if self.settings_page().is_none()
            || self.setup.pi_update.as_ref().is_some_and(Update::is_busy)
        {
            return;
        }
        let current = info.version.clone();
        self.setup.pi_update = Some(Update::Checking);
        self.api.run(
            move |_| async move {
                tokio::task::spawn_blocking(move || update::pi_available(&current)).await
            },
            |s, result, _| {
                s.setup.pi_update =
                    Some(match result.map_err(anyhow::Error::from).and_then(|r| r) {
                        Ok(Some(version)) => Update::Available(version),
                        Ok(None) => Update::Latest,
                        Err(e) => Update::failed(format!("Couldn't check for pi updates: {e:#}")),
                    });
            },
        );
    }

    pub fn update_pi(&mut self) {
        let Some(Update::Available(version)) = &mut self.setup.pi_update else {
            return;
        };
        self.setup.pi_update = Some(Update::Installing(std::mem::take(version)));
        self.api.run(
            |_| async { setup::update_pi().await },
            |s, result, _| s.setup.pi_update_finished(result),
        );
    }

    pub fn open_setup_tour(&mut self) {
        if self.window == Window::Quick {
            self.api.peer().update(|s, _| s.open_setup_tour());
            return self.hide();
        }
        if self.settings_page().is_some() {
            self.close_settings();
        }
        self.setup.dismissed = false;
        let start = if self.pi_ready() {
            TourStep::Accounts
        } else {
            TourStep::Pi
        };
        self.setup.tour = Some(Tour::new(start));
        if start == TourStep::Pi {
            self.check_setup();
        } else {
            self.load_tour_data();
        }
        self.open();
    }

    pub fn tour_step(&mut self, step: TourStep) {
        if step != TourStep::Pi && !self.pi_ready() {
            return;
        }
        let Some(tour) = &mut self.setup.tour else {
            return;
        };
        if tour.step == step {
            return;
        }
        let leaving_accounts = tour.step == TourStep::Accounts;
        tour.settings.close_open_picker();
        tour.step = step;
        if leaving_accounts {
            self.close_sign_in();
        }
        if step == TourStep::Pi {
            if matches!(self.setup.pi, PiState::Unknown) {
                self.check_pi_info();
            }
        } else {
            self.load_tour_data();
        }
    }

    pub fn tour_next(&mut self) {
        let Some(step) = self.setup.tour.as_ref().map(|t| t.step) else {
            return;
        };
        match step {
            TourStep::Pi => self.tour_step(TourStep::Accounts),
            TourStep::Accounts => self.tour_step(TourStep::AgentTools),
            TourStep::AgentTools => self.tour_step(TourStep::Import),
            TourStep::Import => self.finish_setup(),
        }
    }

    pub fn tour_back(&mut self) {
        let Some(step) = self.setup.tour.as_ref().map(|t| t.step) else {
            return;
        };
        match step {
            TourStep::Pi => {}
            TourStep::Accounts => self.tour_step(TourStep::Pi),
            TourStep::AgentTools => self.tour_step(TourStep::Accounts),
            TourStep::Import => self.tour_step(TourStep::AgentTools),
        }
    }

    pub fn finish_setup(&mut self) {
        self.close_sign_in();
        self.setup.tour = None;
        self.setup.dismissed = true;
        if self.prefs.borrow().needs_onboarding() {
            self.prefs.borrow_mut().onboarding_done = Some(true);
            self.save_prefs();
        }
        if self.engine_up {
            self.refresh_catalog();
            self.load_chats();
        }
    }

    pub fn pi_ready(&self) -> bool {
        self.engine_up
            || matches!(self.setup.status, Some(Status::Ready))
            || matches!(self.setup.pi, PiState::Installed(_))
    }

    pub(super) fn on_engine_up_for_setup(&mut self) {
        // The engine can see a newly created pi executable before npm finishes.
        if matches!(self.setup.pi, PiState::Installing(_)) {
            return;
        }
        self.setup.status = Some(Status::Ready);
        if matches!(self.setup.pi, PiState::Missing) {
            self.setup.pi = PiState::Unknown;
            if self.settings_page().is_some() {
                self.check_pi_info();
            }
        }
        if let Some(tour) = &mut self.setup.tour
            && tour.step == TourStep::Pi
        {
            tour.step = TourStep::Accounts;
        }
        self.load_missing_settings_data();
    }

    fn advance_tour_to_accounts(&mut self, start_if_onboarding: bool) {
        if let Some(tour) = &mut self.setup.tour {
            if tour.step == TourStep::Pi {
                tour.step = TourStep::Accounts;
                self.load_tour_data();
            }
        } else if start_if_onboarding && self.prefs.borrow().needs_onboarding() {
            self.setup.tour = Some(Tour::new(TourStep::Accounts));
            self.load_tour_data();
        }
    }

    pub(super) fn refresh_tour_data(&mut self) {
        if !self.engine_up || self.setup.tour.is_none() {
            return;
        }
        self.load_settings();
        self.load_tools();
        self.load_accounts();
    }

    fn load_tour_data(&mut self) {
        if self.engine_up && self.setup.tour.is_some() {
            self.load_missing_settings_data();
        }
    }

    fn load_missing_settings_data(&mut self) {
        let Some(page) = self.settings_state() else {
            return;
        };
        let settings = page.settings.is_none();
        let tools = page.tools.status.is_none();
        let accounts = page.accounts.list.as_ref().is_none_or(Result::is_err);
        let import = page.import.status.is_none();
        if settings {
            self.load_settings();
        }
        if tools {
            self.load_tools();
        }
        if accounts {
            self.load_accounts();
        }
        // Only check external harnesses when the user is actively on the Import page/step.
        let on_import = self
            .settings_page()
            .is_some_and(|p| p.section == super::Section::Import)
            || self
                .setup
                .tour
                .as_ref()
                .is_some_and(|t| t.step == TourStep::Import);
        if on_import && import {
            self.load_import_status();
        }
    }

    #[cfg(windows)]
    pub fn setup_engine(&mut self) {
        let Some(Status::NeedsEngine(distribution)) = &self.setup.status else {
            return;
        };
        let distribution = distribution.clone();
        {
            let mut prefs = self.prefs.borrow_mut();
            prefs.managed_wsl = Some(distribution.clone());
            prefs.wsl_distribution = Some(distribution.clone());
        }
        self.save_prefs();
        self.setup.status = Some(Status::InstallingEngine);
        self.api.run(
            move |_| async move { crate::wsl::install(&distribution).await },
            |s, result, _| s.setup_result(result),
        );
    }

    #[cfg(target_os = "macos")]
    pub fn open_applications(&mut self) {
        if let Err(error) = setup::open_applications() {
            self.setup.status = Some(Status::Failed {
                message: format!("{error:#}"),
                log: None,
            });
        }
    }

    #[cfg(windows)]
    pub fn open_wsl_terminal(&mut self) {
        if let Err(error) = crate::wsl::open_terminal() {
            self.setup.status = Some(Status::Failed {
                message: format!("{error:#}"),
                log: None,
            });
        }
    }
}
