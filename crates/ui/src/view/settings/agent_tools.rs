use rune::{El, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Kit, Placement, Switch};

use super::{
    ActionLink, COMPUTER_USE, DEFAULT_MODEL, copy_log_link, error_line, inline_row, inset,
    missing_model, section, setting_row,
};
use crate::app::{Outcome, SettingsPage, State};
use crate::data::{AgentTool, ToolStatus, levels_of};
use crate::view::model_selector::{ModelOption, ModelSelector, model_options};
use crate::view::widgets::busy;

fn gui_model(s: &State, page: &SettingsPage, k: &Kit, layer: &mut Vec<El>) -> El {
    let settings = page.settings.as_ref();
    let current = settings.and_then(|v| v.gui_model.as_deref());
    let default_id = s.catalog.default_model();
    let models = s.catalog.ready().unwrap_or_default();
    let default_has_reasoning = default_id.is_some_and(|id| levels_of(models, id).len() > 1);
    let default_label = default_id
        .map(|id| format!("{} (default)", s.catalog.label(id)))
        .unwrap_or_else(|| "Default model".to_owned());
    let mut options = vec![
        ModelOption::new(DEFAULT_MODEL, default_label)
            .mark(default_id.map(str::to_owned))
            .has_reasoning(default_has_reasoning),
    ];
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

    let tools = if COMPUTER_USE {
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
        Some(if COMPUTER_USE {
            "Runs browser and computer tasks for the agent."
        } else {
            "Runs browser tasks for the agent."
        }),
        picker,
    )
}

/// Each tool's section shows its model pickers while it's on. The setup tour leaves `pickers` out,
/// since it has no model list yet.
pub(super) fn agent_tools(
    page: &SettingsPage,
    k: &Kit,
    mut pickers: Option<(&State, &mut Vec<El>)>,
) -> El {
    let on = |get: fn(&crate::data::Settings) -> bool| page.settings.as_ref().is_some_and(get);
    let routing = setting_row(
        k,
        "Tool routing",
        Some(
            "Improves tool selection by guiding the agent to batch calls, keep output bounded, and avoid wasted turns.",
        ),
        Switch::new(on(|v| v.tool_routing))
            .hide_label()
            .label("Tool routing")
            .on_toggle(|s: &mut State| s.change_settings(|v| v.tool_routing = !v.tool_routing))
            .build(k),
    );
    let background_jobs = setting_row(
        k,
        "Background jobs",
        Some(
            "Lets the agent run long commands in the background, notify you, or resume the chat when they finish.",
        ),
        Switch::new(on(|v| v.background_jobs))
            .hide_label()
            .label("Background jobs")
            .on_toggle(|s: &mut State| {
                s.change_settings(|v| v.background_jobs = !v.background_jobs)
            })
            .build(k),
    );

    let mut out = col().w_full().gap(28.0).child(section(
        k,
        "Workflow",
        None,
        col().w_full().pt(4.0).child(routing).child(background_jobs),
    ));
    let second_opinion = setting_row(
        k,
        "Peer review",
        Some("Lets the agent ask a model from another family to review its plans and changes."),
        Switch::new(on(|v| v.second_opinion))
            .hide_label()
            .label("Second opinion")
            .on_toggle(|s: &mut State| s.change_settings(|v| v.second_opinion = !v.second_opinion))
            .build(k),
    );
    out = out.child(section(
        k,
        "Second opinion",
        None,
        col().w_full().pt(4.0).child(second_opinion),
    ));

    let web_body = col()
        .w_full()
        .pt(4.0)
        .children(agent_tool(page, k, AgentTool::Web));
    out = out.child(section(k, "Web", None, web_body));

    let mut gui_body = col()
        .w_full()
        .pt(4.0)
        .children(agent_tool(page, k, AgentTool::Browser));
    if COMPUTER_USE {
        gui_body = gui_body.children(agent_tool(page, k, AgentTool::Computer));
    }
    if on(|v| v.browser_use || v.computer_use)
        && let Some((s, layer)) = &mut pickers
    {
        gui_body = gui_body.child(gui_model(s, page, k, layer));
    }
    if let Some(why) = &page.tools.failed {
        gui_body = gui_body.child(error_line(k, &format!("Couldn't check the tools: {why}")));
    }

    let gui_heading = if COMPUTER_USE {
        "Browser and computer"
    } else {
        "Browser"
    };

    out.child(section(k, gui_heading, None, gui_body))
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
            if COMPUTER_USE {
                "Install browse from opencode.ai? It then opens your browser to add its extension."
            } else {
                "Install browse from opencode.ai? You then add its browser extension and enter a code."
            },
            "browse is connected to your browser.",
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
    let on = match tool {
        AgentTool::Web => status == Some(ToolStatus::Ready),
        AgentTool::Browser | AgentTool::Computer => {
            page.settings.as_ref().is_some_and(|v| v.gui_tool(tool))
        }
    };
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
