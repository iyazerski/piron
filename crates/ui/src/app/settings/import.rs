use serde_json::json;

use super::State;
use crate::data::{Harness, ImportResponse, ImportStatus};

impl State {
    pub fn load_import_status(&mut self) {
        if !self.engine_up {
            return;
        }
        let Some(page) = self.settings_state_mut() else {
            return;
        };
        if page.import.loading || page.import.importing.is_some() {
            return;
        }
        page.import.loading = true;
        page.import.error = None;
        #[cfg(windows)]
        if let Some(name) = crate::wsl::distribution()
            .map(str::to_owned)
            .or_else(|| page.import.distribution.clone())
        {
            self.api.run(
                move |_| async move { crate::wsl::import_peer(&name).await },
                |s, result, _| {
                    let Some(page) = s.settings_state_mut() else {
                        return;
                    };
                    page.import.peer = match result {
                        Ok(peer) => Some(peer),
                        Err(error) => {
                            page.import.error =
                                Some(format!("Couldn't check the other environment: {error}"));
                            None
                        }
                    };
                    s.scan_imports();
                },
            );
            return;
        }
        self.scan_imports();
    }

    #[cfg(windows)]
    pub fn choose_import_distribution(&mut self, name: String) {
        if let Some(page) = self.settings_state_mut() {
            page.import.distribution = Some(name);
            page.import.status = None;
            page.import.last_report = None;
            self.load_import_status();
        }
    }

    #[cfg(windows)]
    pub fn list_import_distributions(&mut self) {
        let Some(page) = self.settings_state_mut() else {
            return;
        };
        page.import.loading = true;
        self.api.run(
            |_| crate::wsl::distributions(),
            |s, result, _| {
                let Some(page) = s.settings_state_mut() else {
                    return;
                };
                page.import.loading = false;
                match result {
                    Ok(names) if names.is_empty() => {
                        page.import.error = Some("No WSL distributions found.".into())
                    }
                    Ok(names) => {
                        page.import.error = None;
                        page.import.distributions = names;
                    }
                    Err(error) => page.import.error = Some(error.to_string()),
                }
            },
        );
    }

    fn scan_imports(&self) {
        let Some(page) = self.settings_state() else {
            return;
        };
        let args = json!({"peer": page.import.peer});
        self.api
            .call::<ImportStatus>("import_status", args, |s, res, _| {
                let Some(page) = s.settings_state_mut() else {
                    return;
                };
                // A missing drive or an invalid cross-environment path must not hide local chats.
                if let Err(error) = &res
                    && page.import.peer.take().is_some()
                {
                    page.import.error =
                        Some(format!("Couldn't check the other environment: {error}"));
                    s.scan_imports();
                    return;
                }
                page.import.loading = false;
                page.import.status = Some(res.map(|v| v.harnesses));
            });
    }

    pub fn import_chats(&mut self, harness: Harness, other: bool) {
        if !self.engine_up {
            return;
        }
        let Some(page) = self.settings_state_mut() else {
            return;
        };
        if page.import.loading || page.import.importing.is_some() {
            return;
        }
        page.import.importing = Some((harness, other));
        page.import.error = None;
        page.import.last_report = None;
        let args = json!({ "harness": harness, "other": other, "peer": page.import.peer });
        self.api
            .call::<ImportResponse>("import_chats", args, move |s, res, _| {
                if res.as_ref().is_ok_and(|res| res.report.imported > 0) {
                    s.load_chats();
                }
                let Some(page) = s.settings_state_mut() else {
                    return;
                };
                page.import.importing = None;
                match res {
                    Ok(res) => {
                        page.import.status = Some(Ok(res.harnesses));
                        page.import.last_report = Some(res.report);
                    }
                    Err(e) => page.import.error = Some(e),
                }
            });
    }
}
