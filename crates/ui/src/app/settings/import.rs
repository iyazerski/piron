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
        self.api
            .call::<ImportStatus>("import_status", json!({}), |s, res, _| {
                let Some(page) = s.settings_state_mut() else {
                    return;
                };
                page.import.loading = false;
                page.import.status = Some(res.map(|v| v.harnesses));
            });
    }

    pub fn import_chats(&mut self, harness: Harness) {
        if !self.engine_up {
            return;
        }
        let Some(page) = self.settings_state_mut() else {
            return;
        };
        if page.import.loading || page.import.importing.is_some() {
            return;
        }
        page.import.importing = Some(harness);
        page.import.error = None;
        page.import.last_report = None;
        self.api.call::<ImportResponse>(
            "import_chats",
            json!({ "harness": harness }),
            move |s, res, _| {
                let imported = match res {
                    Ok(response) => {
                        let count = response.report.imported;
                        if let Some(page) = s.settings_state_mut() {
                            page.import.importing = None;
                            page.import.status = Some(Ok(response.harnesses));
                            page.import.last_report = Some(response.report);
                        }
                        count
                    }
                    Err(e) => {
                        if let Some(page) = s.settings_state_mut() {
                            page.import.importing = None;
                            page.import.error = Some(e);
                        }
                        0
                    }
                };
                if imported > 0 {
                    s.load_chats();
                }
            },
        );
    }
}
