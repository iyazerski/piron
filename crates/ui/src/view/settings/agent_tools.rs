use rune::{El, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Kit, Placement, SegmentedControl, Switch};

use super::{
    ActionLink, CONTROL, DEFAULT_MODEL, copy_log_link, default_model_option, error_line,
    inline_row, inset, missing_model, section, setting_row, switch_setting, wide_row,
};
use crate::app::{Outcome, SettingsPage, State};
use crate::data::{AgentTool, GuiMode, ToolStatus, levels_of};
use crate::view::model_selector::{ModelSelector, model_options};
use crate::view::widgets::busy;

fn gui_mode(mode: GuiMode, k: &Kit) -> El {
    // One hint for both modes, so switching doesn't resize the row and move the control.
    let hint = "Direct uses the chat's model. Subagent uses a separate model and keeps screenshots out of the chat.";
    let picker = SegmentedControl::new(
        &["Direct", "Subagent"],
        Some(usize::from(mode == GuiMode::Subagent)),
    )
    .width(Some(CONTROL))
    .on_pick(|s: &mut State, i, _| {
        s.change_settings(|v| {
            v.gui_mode = if i == 0 {
                GuiMode::Direct
            } else {
                GuiMode::Subagent
            };
        });
    })
    .build(k);
    wide_row(k, "Mode", Some(hint), picker)
}

fn gui_model(s: &State, page: &SettingsPage, k: &Kit, layer: &mut Vec<El>) -> El {
    let settings = page.settings.as_ref();
    let current = settings.and_then(|v| v.gui_model.as_deref());
    let default_id = s.catalog.default_model();
    let models = s.catalog.ready().unwrap_or_default();
    let default_has_reasoning = default_id.is_some_and(|id| levels_of(models, id).len() > 1);
    let mut options = vec![default_model_option(s).has_reasoning(default_has_reasoning)];
    options.extend(model_options(models, true));

    let effective = current.or(default_id);
    let levels = effective.map_or(&[][..], |model| levels_of(models, model));
    // The extension's default, when the setting is unset.
    let saved_thinking = settings
        .and_then(|v| v.gui_thinking.as_deref())
        .unwrap_or("medium");
    let chosen_thinking = levels
        .iter()
        .find(|l| l.as_str() == saved_thinking)
        .or_else(|| levels.iter().find(|l| l.as_str() == "medium"))
        .or_else(|| levels.first())
        .map(String::as_str);

    let tools = if page.supports_computer_use() {
        "Browser and computer use"
    } else {
        "Browser use"
    };
    let picker = ModelSelector::new("gui-model", &page.gui_model, &options, |s: &mut State| {
        s.settings_page_mut().map(|p| &mut p.gui_model)
    })
    .label(format!("{tools} model"))
    .current_model(Some(current.unwrap_or(DEFAULT_MODEL)))
    .mark_model(effective)
    .placeholder(missing_model(s, current))
    .reasoning(levels, chosen_thinking)
    .placement(Placement::BottomEnd)
    .on_choose_model(|s: &mut State, id, _| {
        let model = (id != DEFAULT_MODEL).then(|| id.to_owned());
        let effective = model.as_deref().or_else(|| s.catalog.default_model());
        let clear_thinking = s
            .settings_page()
            .and_then(|p| p.settings.as_ref()?.gui_thinking.as_deref())
            .is_some_and(|thinking| {
                !effective
                    .zip(s.catalog.ready())
                    .is_some_and(|(m, all)| levels_of(all, m).iter().any(|l| l == thinking))
            });
        s.change_settings(|v| {
            v.gui_model = model;
            if clear_thinking {
                v.gui_thinking = None;
            }
        });
    })
    .on_choose_reasoning(|s: &mut State, level| {
        let level = level.to_owned();
        s.change_settings(|v| v.gui_thinking = Some(level));
    })
    .build(k, layer);
    setting_row(
        k,
        "Model",
        Some(if page.supports_computer_use() {
            "Runs browser and computer tasks for the agent."
        } else {
            "Runs browser tasks for the agent."
        }),
        picker,
    )
}

/// The setup tour passes no `pickers`: it leaves out the browser and computer mode and model.
pub(super) fn agent_tools(
    page: &SettingsPage,
    k: &Kit,
    mut pickers: Option<(&State, &mut Vec<El>)>,
) -> El {
    let on = |get: fn(&crate::data::Settings) -> bool| page.settings.as_ref().is_some_and(get);
    let codemode_only = switch_setting(
        k,
        "Codemode only",
        "Routes all tool calls through Codemode, letting the agent combine operations, reuse functions, and recover from errors.",
        on(|v| v.codemode_only),
        |v| v.codemode_only = !v.codemode_only,
    );
    let background_jobs = switch_setting(
        k,
        "Background jobs",
        "Lets the agent run long commands in the background, notify you, or resume the chat when they finish.",
        on(|v| v.background_jobs),
        |v| v.background_jobs = !v.background_jobs,
    );
    let second_opinion = switch_setting(
        k,
        "Second opinion",
        "Lets the agent ask a model from another family to review its plans and changes.",
        on(|v| v.second_opinion),
        |v| v.second_opinion = !v.second_opinion,
    );
    let workflow = col()
        .w_full()
        .pt(4.0)
        .child(codemode_only)
        .child(background_jobs)
        .child(second_opinion)
        .children(agent_tool(page, k, AgentTool::Web));

    let mut gui_body = col()
        .w_full()
        .pt(4.0)
        .children(agent_tool(page, k, AgentTool::Browser));
    if page.supports_computer_use() {
        gui_body = gui_body.children(agent_tool(page, k, AgentTool::Computer));
    }
    if let Some(settings) = &page.settings
        && (settings.browser_use || (page.supports_computer_use() && settings.computer_use))
        && let Some((s, layer)) = &mut pickers
    {
        gui_body = gui_body.child(gui_mode(settings.gui_mode, k));
        if settings.gui_mode == GuiMode::Subagent {
            gui_body = gui_body.child(gui_model(s, page, k, layer));
        }
    }
    if let Some(why) = &page.tools.failed {
        gui_body = gui_body.child(error_line(k, &format!("Couldn't check the tools: {why}")));
    }

    let gui_heading = if page.supports_computer_use() {
        "Browser and computer"
    } else {
        "Browser"
    };

    col()
        .w_full()
        .gap(28.0)
        .child(section(k, "Workflow", None, workflow))
        .child(section(k, gui_heading, None, gui_body))
}

fn agent_tool(page: &SettingsPage, k: &Kit, tool: AgentTool) -> Vec<El> {
    let (label, about, install, done) = match tool {
        AgentTool::Web => (
            "Web access",
            "Lets the agent search the web and read pages, PDFs, repos, and videos.",
            "Install pi-web-access from npm? Searches use your Codex account or Exa by default, until you configure another provider.",
            "pi-web-access is ready.",
        ),
        AgentTool::Browser => (
            "Browser use",
            "Lets the agent use Chrome, Brave, Opera, and other Chromium browsers.",
            if page
                .tools
                .status
                .as_ref()
                .is_some_and(|s| s.browser_pairing_code)
            {
                "Install browse from opencode.ai? You then add its browser extension and enter a code."
            } else {
                "Install browse from opencode.ai? It then opens your browser to add its extension."
            },
            "browse is connected to your browser.",
        ),
        AgentTool::Computer if cfg!(windows) => (
            "Computer use",
            "Lets the agent use Windows apps.",
            "Install Cua Driver from cua.ai? It can read your screen and control apps on your desktop.",
            "Cua Driver is ready.",
        ),
        AgentTool::Computer => (
            "Computer use",
            "Lets the agent use Mac apps.",
            "Install Cua Driver from cua.ai? It then asks for Accessibility and Screen Recording.",
            "Cua Driver is ready.",
        ),
    };
    let tools = &page.tools;
    let status = tools.status.as_ref().and_then(|all| all.get(tool));
    let check_error = tools.status.as_ref().and_then(|all| all.error(tool));
    let on = page.tool_enabled(tool);
    let hint = match status {
        Some(ToolStatus::NeedsPermissions) => "Needs Accessibility and Screen Recording.",
        Some(ToolStatus::Unpaired) => "Needs its browser extension.",
        _ => about,
    };
    let control = if tools.running == Some(tool) {
        busy(16.0, k)
    } else {
        Switch::new(on)
            .hide_label()
            .label(label)
            // Turning it on may install it, so wait until the status says whether it must.
            .disabled(
                (!on && status.is_none()) || tools.running.is_some() || tools.pairing.is_some(),
            )
            .on_toggle(move |s: &mut State| s.toggle_agent_tool(tool))
            .build(k)
    };
    let mut rows = vec![setting_row(k, label, Some(hint), control)];
    let mut extra = Vec::new();
    if tools.confirm == Some(tool) {
        let buttons = row()
            .center_y()
            .gap(12.0)
            .child(
                ActionLink::new("Cancel", |s, _| s.cancel_agent_tool_setup())
                    .subtle()
                    .build(k),
            )
            .child(
                Button::new("Install")
                    .variant(ButtonVariant::Neutral)
                    .on_press(move |s: &mut State| s.set_up_agent_tool(tool))
                    .build(k),
            );
        let question = text(install)
            .font(k.ty.ui)
            .color(k.c.text_base)
            .wrap()
            .grow(1.0)
            .min_w(0.0);
        extra.push(inline_row(question, buttons));
    }
    if let Some(pairing) = tools
        .pairing
        .as_ref()
        .filter(|_| tool == AgentTool::Browser)
    {
        let code_copy = pairing.code.clone();
        let buttons = row()
            .center_y()
            .gap(12.0)
            .child(
                ActionLink::new("Cancel", |s, _| s.cancel_agent_tool_setup())
                    .subtle()
                    .build(k),
            )
            .child(
                Button::new("Copy code")
                    .variant(ButtonVariant::Neutral)
                    .on_press(move |_: &mut State, tx: &mut Tx| tx.copy(&code_copy))
                    .build(k),
            );
        let info = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(3.0)
            .child(
                row()
                    .center_y()
                    .gap(6.0)
                    .child(text("Code:").font(k.ty.ui).color(k.c.text_base))
                    .child(
                        text(pairing.code.clone())
                            .font(k.ty.mono)
                            .color(k.c.text_accent)
                            .selectable(true),
                    ),
            )
            .child(
                text("Add browse from the Chrome Web Store, then enter the code on its page. If it's already added, open its options and choose Pair with a code.")
                    .font(k.ty.text_small)
                    .color(k.c.text_muted)
                    .wrap(),
            );
        extra.push(inline_row(info, buttons));
    }
    match &tools.outcome {
        Some((ended, Outcome::Done)) if *ended == tool => extra.push(
            text(done)
                .font(k.ty.text_small)
                .color(k.c.success.fg)
                .wrap(),
        ),
        Some((ended, Outcome::Failed { error, log })) if *ended == tool => {
            let why = text(format!("Couldn't set up {}: {error}", label.to_lowercase()))
                .font(k.ty.text_small)
                .color(k.c.danger.fg)
                .wrap()
                .grow(1.0)
                .min_w(0.0);
            let copy = copy_log_link(k, false, log);
            extra.push(inline_row(why, row().children(copy)));
        }
        _ => {
            if let Some(why) = check_error {
                extra.push(
                    text(format!("Couldn't check {}: {why}", label.to_lowercase()))
                        .font(k.ty.text_small)
                        .color(k.c.danger.fg)
                        .wrap(),
                );
            }
        }
    }
    if !extra.is_empty() {
        rows.push(inset(k, extra));
    }
    rows
}
