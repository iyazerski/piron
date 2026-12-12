use std::time::{Duration, Instant};

use serde_json::json;

use super::{BrowserPairing, Outcome, Section, State, Update};
use crate::data::{AgentTool, Setup, ToolStatus, ToolStatuses, ToolUpdateCheck, ToolUpdateOutcome};

/// browse's pairing codes work for 10 minutes.
const PAIRING_CODE_LIFE: Duration = Duration::from_secs(10 * 60);
const PAIRING_CHECK_EVERY: Duration = Duration::from_secs(3);

impl State {
    pub(in crate::app) fn load_tools(&mut self) {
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
            return match page.tools.status.as_ref().and_then(|status| status.web) {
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
        match page
            .tools
            .status
            .as_ref()
            .and_then(|status| status.get(tool))
        {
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
                            all.set(AgentTool::Web, status);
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
                    Ok(status) if status.browser == Some(ToolStatus::Ready) => {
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
                        .as_ref()
                        .is_some_and(|s| s.web == Some(ToolStatus::Ready)),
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
}
