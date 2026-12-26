use rune::{Shortcut, ShortcutError};
use serde_json::json;

use super::{Section, State, Window};
use crate::data::{DictationStatus, Settings};

impl State {
    pub(in crate::app) fn load_settings(&mut self) {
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
                s.refresh_dictation();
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
        let dictation_changed = settings.dictation != old.dictation;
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
                if dictation_changed {
                    s.refresh_dictation();
                }
            },
        );
    }

    fn refresh_dictation(&mut self) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        page.dictation_timer = None;
        if !page.settings.as_ref().is_some_and(|s| s.dictation) {
            page.dictation = None;
            return;
        }
        self.api.call(
            "dictation_status",
            json!({}),
            |s, result: Result<DictationStatus, String>, _| {
                let status = result.unwrap_or_else(DictationStatus::Failed);
                let timer = matches!(status, DictationStatus::Downloading(_)).then(|| {
                    s.api
                        .after(std::time::Duration::from_secs(1), State::refresh_dictation)
                });
                if let Some(page) = s.settings_page_mut() {
                    page.dictation = Some(status);
                    page.dictation_timer = timer;
                }
            },
        );
    }

    pub(in crate::app) fn load_expand_tools(&mut self) {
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

    fn register_shortcut(&mut self, shortcut: Shortcut) -> Result<(), ShortcutError> {
        let quick = self.quick();
        let id = quick.register_shortcut(shortcut, |s, _| s.toggle_window())?;
        if let Some(old) = self.hotkey.replace(Some(id)) {
            drop(quick.unregister_shortcut(old));
        }
        Ok(())
    }

    pub(super) fn registered_shortcut(&self) -> Option<Shortcut> {
        self.prefs.borrow().shortcut.as_deref()?.parse().ok()
    }

    fn quick(&self) -> rune::AppHandle<State> {
        match self.window {
            Window::Quick => self.api.app().clone(),
            Window::Main => self.api.peer().clone(),
        }
    }
}

#[cfg(windows)]
impl State {
    // The startup task belongs to the Store app, not to either engine.
    pub(crate) fn refresh_startup(&mut self) {
        use windows::ApplicationModel::StartupTask;
        if !crate::is_msix() || self.settings_page().is_none() {
            return;
        }
        let nav = self.nav;
        self.api.run(
            |_| async {
                let task =
                    StartupTask::GetAsync(&windows::core::HSTRING::from("PironStartup"))?.await?;
                let state = task.State()?;
                Ok((task, state))
            },
            move |s, result, _| {
                if s.nav == nav
                    && let Some(page) = s.settings_page_mut()
                {
                    page.startup = Some(result);
                }
            },
        );
    }

    pub fn toggle_startup(&mut self) {
        use windows::ApplicationModel::StartupTaskState as Startup;
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        let Some(Ok((task, state))) = &page.startup else {
            return;
        };
        // Start the request on the UI thread in response to a user gesture.
        let result = match *state {
            Startup::Enabled => task.Disable().map(|()| None),
            Startup::Disabled => task.RequestEnableAsync().map(Some),
            _ => return,
        };
        page.startup = None;
        self.api.run(
            move |_| async move {
                if let Some(request) = result? {
                    request.await?;
                }
                windows::core::Result::Ok(())
            },
            |s, result, _| {
                if let Err(error) = result {
                    s.fail("Couldn't change Open at login", error.to_string());
                }
                s.refresh_startup();
            },
        );
    }
}
