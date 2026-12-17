use std::time::Duration;

use chrono::{TimeDelta, Utc};
use rune::Tx;

use super::{Page, Section, State, Update, Window};
use crate::app::PiState;
use crate::update;

const RELEASE_CHECK_SECS: u64 = 60 * 60;
const RELEASE_CHECK_EVERY: TimeDelta = TimeDelta::seconds(RELEASE_CHECK_SECS as i64);
const RELEASE_CHECK_WAIT: Duration = Duration::from_secs(RELEASE_CHECK_SECS);

#[derive(Clone, Copy)]
enum ReleaseCheck {
    Background,
    Settings,
}

impl State {
    pub fn check_updates(&mut self) {
        self.check_update();
        self.check_pi_update();
        self.check_enabled_agent_tool_updates(true);
    }

    pub fn check_update(&mut self) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        if crate::is_msix() {
            page.update = Update::Latest;
            return;
        }
        if matches!(page.update, Update::Installing(_)) {
            return;
        }
        page.update = Update::Checking;
        self.api.run(
            |_| async { tokio::task::spawn_blocking(update::available).await },
            |s, result, _| match result.map_err(anyhow::Error::from).and_then(|r| r) {
                Ok(version) => s.release_checked(version, ReleaseCheck::Settings),
                Err(e) => {
                    if let Some(page) = s.settings_page_mut()
                        && matches!(page.update, Update::Checking)
                    {
                        page.update = Update::failed(format!("Couldn't check for updates: {e:#}"));
                    }
                }
            },
        );
    }

    /// Runs at most once an hour across both windows and restarts while a window is shown.
    pub fn check_release(&mut self) {
        if crate::is_msix() {
            return;
        }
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
                Ok(version) => s.release_checked(version, ReleaseCheck::Background),
                Err(e) => {
                    eprintln!("checking for updates: {e:#}");
                    s.prefs.borrow_mut().release_checked = last;
                    s.save_prefs();
                }
            },
        );
    }

    fn release_checked(&mut self, version: Option<String>, source: ReleaseCheck) {
        // Keep the result across restarts, even when the hourly check isn't due yet.
        let changed = self.prefs.borrow().available_release != version;
        if changed {
            self.prefs.borrow_mut().available_release = version;
            self.save_prefs();
        }
        self.show_release(source);
        if changed || matches!(source, ReleaseCheck::Background) {
            self.api.peer().update(move |s, _| s.show_release(source));
        }
    }

    fn show_release(&mut self, source: ReleaseCheck) {
        let prefs = self.prefs.borrow();
        let version = &prefs.available_release;
        // Opening Settings shouldn't trigger a new toast.
        if matches!(source, ReleaseCheck::Background) || self.release_notice.is_some() {
            self.release_notice = version
                .as_ref()
                .filter(|&v| prefs.dismissed_release.as_ref() != Some(v))
                .cloned();
        }

        let Page::Settings(page) = &mut self.page else {
            return;
        };
        // Refresh an open About page without interrupting an install or hiding an error.
        match page.update {
            Update::Installing(_) | Update::Failed { .. } => return,
            Update::Checking if matches!(source, ReleaseCheck::Background) => return,
            _ => {}
        }
        page.update = version.clone().map_or(Update::Latest, Update::Available);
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
}
