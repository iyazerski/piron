use rune::{Color, El, Link, LinkPaint, TextStyle, Tx, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, Kit};

use super::{ActionLink, COMPUTER_USE, copy_log_link, divided_rows, link_sep};
use crate::app::{PiState, Section, SettingsPage, State, Update};
use crate::data::{AgentTool, ToolStatus};
use crate::view::icons;
use crate::view::widgets::busy;

pub(super) fn about(s: &State, page: &SettingsPage, k: &Kit) -> El {
    let web = page
        .tools
        .status
        .as_ref()
        .is_some_and(|status| status.web == Some(ToolStatus::Ready))
        .then(|| agent_tool_about(page, AgentTool::Web, k));
    let browser = page
        .settings
        .as_ref()
        .is_some_and(|settings| settings.browser_use)
        .then(|| agent_tool_about(page, AgentTool::Browser, k));
    let computer = (COMPUTER_USE
        && page
            .settings
            .as_ref()
            .is_some_and(|settings| settings.computer_use))
    .then(|| agent_tool_about(page, AgentTool::Computer, k));
    let components = [Some(pi_about(s, k)), web, browser, computer]
        .into_iter()
        .flatten()
        .collect();
    col()
        .w_full()
        .gap(20.0)
        .child(about_hero(page, k))
        .children(piron_update(page, k))
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(
                    text("Components")
                        .font(k.ty.text_small_medium)
                        .color(k.c.text_muted),
                )
                .child(
                    col()
                        .w_full()
                        .radius(k.radius.lg)
                        .fill(k.c.layer_01)
                        .border(1.0, k.c.border_muted)
                        .child(divided_rows(k, components)),
                ),
        )
        .child(help(k))
}

fn about_hero(page: &SettingsPage, k: &Kit) -> El {
    let name_font = TextStyle {
        size: 20.0,
        line_height: 26.0,
        ..k.ty.body_medium
    };
    let status = match &page.update {
        Update::Latest => {
            let (message, label, help) = if crate::is_msix() {
                (
                    "Piron updates via Microsoft Store",
                    "Check components",
                    "Checks for new versions of pi and enabled tools.",
                )
            } else {
                (
                    "Piron is up to date",
                    "Check for updates",
                    "Checks for new versions of Piron, pi, and enabled tools.",
                )
            };
            Some(
                row()
                    .center_y()
                    .gap(6.0)
                    .children((!crate::is_msix()).then(|| up_to_date_icon(k)))
                    .child(text(message).font(k.ty.text_small).color(k.c.text_muted))
                    .child(link_sep(k))
                    .child(
                        ActionLink::new(label, |s, _| s.check_updates())
                            .help(help)
                            .build(k),
                    ),
            )
        }
        Update::Checking => Some(
            row().center_y().gap(8.0).child(busy(14.0, k)).child(
                text("Checking for updates…")
                    .font(k.ty.text_small)
                    .color(k.c.text_muted),
            ),
        ),
        Update::Available(_) | Update::Installing(_) | Update::Failed { .. } => None,
    };
    col()
        .w_full()
        .items_center()
        .gap(2.0)
        .pb(4.0)
        .child(icon(&icons::PIRON, 72.0).pb(6.0))
        .child(text("Piron").font(name_font).color(k.c.text_base))
        .child(
            text(format!("Version {}", crate::VERSION))
                .font(k.ty.ui)
                .color(k.c.text_muted)
                .selectable(true),
        )
        .children(status.map(|status| status.pt(10.0)))
}

/// A Piron update outranks the components, so it gets a card of its own.
fn piron_update(page: &SettingsPage, k: &Kit) -> Option<El> {
    let accent = (k.c.bg_accent.alpha(0.08), k.c.bg_accent.alpha(0.35));
    let (title, detail, actions, (fill, border)) = match &page.update {
        Update::Checking | Update::Latest => return None,
        Update::Available(version) => {
            let notes = version.clone();
            (
                format!("Piron {version} is available"),
                Some("Updating restarts Piron and stops running chats."),
                row()
                    .center_y()
                    .gap(12.0)
                    .child(
                        ActionLink::new("Release notes", move |s, tx| {
                            s.open_release_notes(&notes, tx);
                        })
                        .build(k),
                    )
                    .child(
                        Button::new("Update now")
                            .variant(ButtonVariant::Contrast)
                            .on_press(State::install_update)
                            .build(k),
                    ),
                accent,
            )
        }
        Update::Installing(version) => (
            format!("Updating to Piron {version}…"),
            Some("Piron restarts when it's done."),
            row().child(busy(16.0, k)),
            accent,
        ),
        Update::Failed { message, log } => (
            message.clone(),
            None,
            row()
                .center_y()
                .gap(12.0)
                .children(copy_log_link(k, false, log))
                .child(ActionLink::new("Try again", |s, _| s.check_updates()).build(k)),
            (k.c.danger.bg.alpha(0.4), k.c.danger.border),
        ),
    };
    let title_color = if matches!(page.update, Update::Failed { .. }) {
        k.c.danger.fg
    } else {
        k.c.text_base
    };
    Some(
        row()
            .w_full()
            .px(16.0)
            .py(14.0)
            .center_y()
            .gap(12.0)
            .radius(k.radius.lg)
            .fill(fill)
            .border(1.0, border)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text(title).font(k.ty.ui_medium).color(title_color).wrap())
                    .children(detail.map(|detail| {
                        text(detail)
                            .font(k.ty.text_small)
                            .color(k.c.text_muted)
                            .wrap()
                    })),
            )
            .child(actions),
    )
}

struct Status {
    meta: Option<El>,
    note: Option<Hint>,
    actions: Option<El>,
}

enum Hint {
    Plain(String),
    Error(String),
}

impl Status {
    fn busy(k: &Kit, meta: Option<El>, note: Option<Hint>) -> Self {
        Self {
            meta,
            note,
            actions: Some(busy(16.0, k)),
        }
    }
}

fn component_row(k: &Kit, name: &str, kind: &str, status: Status) -> El {
    let note = status.note.map(|hint| {
        let (line, color) = match hint {
            Hint::Plain(line) => (line, k.c.text_muted),
            Hint::Error(line) => (line, k.c.danger.fg),
        };
        text(line).font(k.ty.text_small).color(color).wrap()
    });
    row()
        .w_full()
        .px(14.0)
        .py(9.0)
        .min_h(40.0)
        .center_y()
        .gap(12.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    row()
                        .center_y()
                        .gap(8.0)
                        .child(
                            text(name.to_owned())
                                .font(k.ty.ui_medium)
                                .color(k.c.text_base),
                        )
                        .child(
                            text(kind.to_owned())
                                .font(k.ty.text_small)
                                .color(k.c.text_faint),
                        ),
                )
                .children(note),
        )
        .children(status.meta)
        .children(status.actions.map(|actions| actions.center_y()))
}

fn version_text(k: &Kit, version: impl Into<String>, color: Color) -> El {
    text(version.into())
        .font(k.ty.mono)
        .color(color)
        .selectable(true)
}

fn up_to_date_icon(k: &Kit) -> El {
    icon(&icons::CHECK, 13.0)
        .color(k.c.success.icon)
        .role("img")
        .label("Up to date")
}

fn update_status(
    k: &Kit,
    version: &str,
    state: Option<&Update>,
    update_label: String,
    on_update: impl Fn(&mut State) + 'static,
    on_retry: impl Fn(&mut State) + 'static,
) -> Status {
    let current = || Some(version_text(k, version, k.c.text_faint));
    match state {
        None => Status {
            meta: current(),
            note: None,
            actions: None,
        },
        Some(Update::Checking) => Status::busy(k, current(), None),
        Some(Update::Latest) => Status {
            meta: Some(
                row()
                    .center_y()
                    .gap(8.0)
                    .child(version_text(k, version, k.c.text_faint))
                    .child(up_to_date_icon(k)),
            ),
            note: None,
            actions: None,
        },
        Some(Update::Available(next)) => Status {
            meta: Some(
                row()
                    .center_y()
                    .gap(4.0)
                    .label(format!("Version {next} is available"))
                    .child(version_text(k, version, k.c.text_faint))
                    .child(text("→").font(k.ty.mono).color(k.c.text_faint))
                    .child(version_text(k, next.clone(), k.c.text_accent)),
            ),
            note: None,
            actions: Some(
                Button::new("Update")
                    .variant(ButtonVariant::Neutral)
                    .on_press(on_update)
                    .build(k)
                    .label(update_label),
            ),
        },
        Some(Update::Installing(next)) => Status::busy(
            k,
            Some(
                text(format!("Updating to {next}…"))
                    .font(k.ty.text_small)
                    .color(k.c.text_muted),
            ),
            None,
        ),
        Some(Update::Failed { message, log }) => Status {
            meta: current(),
            note: Some(Hint::Error(message.clone())),
            actions: Some(
                row()
                    .center_y()
                    .gap(12.0)
                    .children(copy_log_link(k, true, log))
                    .child(ActionLink::new("Try again", move |s, _| on_retry(s)).build(k)),
            ),
        },
    }
}

fn pi_about(s: &State, k: &Kit) -> El {
    let check_again = || {
        ActionLink::new("Check again", |s, _| s.check_pi_info())
            .subtle()
            .build(k)
    };
    let install = || {
        Button::new("Install pi")
            .variant(ButtonVariant::Neutral)
            .on_press(State::install_pi)
            .build(k)
    };
    let status = match &s.setup.pi {
        PiState::Unknown | PiState::Checking => Status::busy(k, None, None),
        PiState::Installed(info) => update_status(
            k,
            &info.version,
            s.setup.pi_update.as_ref(),
            "Update pi".to_owned(),
            State::update_pi,
            State::check_pi_update,
        ),
        PiState::Missing => Status {
            meta: None,
            note: Some(Hint::Error(
                "pi isn't installed. Piron needs it to run agents.".to_owned(),
            )),
            actions: Some(
                row()
                    .center_y()
                    .gap(12.0)
                    .child(check_again())
                    .child(install()),
            ),
        },
        PiState::Installing => Status::busy(
            k,
            Some(
                text("Installing…")
                    .font(k.ty.text_small)
                    .color(k.c.text_muted),
            ),
            Some(Hint::Plain(
                "Piron also installs Node.js if needed. This may take a minute.".to_owned(),
            )),
        ),
        PiState::Failed { message, log } => Status {
            meta: None,
            note: Some(Hint::Error(message.clone())),
            actions: Some(
                row()
                    .center_y()
                    .gap(12.0)
                    .children(copy_log_link(k, true, log))
                    .child(check_again())
                    .child(install()),
            ),
        },
    };
    component_row(k, "pi", "Coding agent", status)
}

fn agent_tool_about(page: &SettingsPage, tool: AgentTool, k: &Kit) -> El {
    let (name, kind) = match tool {
        AgentTool::Web => ("pi-web-access", "Web access"),
        AgentTool::Browser => ("browse", "Browser use"),
        AgentTool::Computer => ("cua-driver", "Computer use"),
    };
    let open_agent_tools = || {
        Some(
            ActionLink::new("Agent tools", |s, _| {
                s.show_settings_section(Section::AgentTools)
            })
            .a11y_label("Open Agent tools")
            .build(k),
        )
    };
    let entry = page.tools.update(tool);
    let status = if entry.missing {
        Status {
            meta: None,
            note: Some(Hint::Plain(
                "Not installed. Set it up in Agent tools.".to_owned(),
            )),
            actions: open_agent_tools(),
        }
    } else if let Some(version) = &entry.version {
        if matches!(entry.state, Some(Update::Latest)) && entry.needs_permissions {
            Status {
                meta: Some(version_text(k, version, k.c.text_faint)),
                note: Some(Hint::Plain(
                    "Up to date. Re-grant permissions in Agent tools.".to_owned(),
                )),
                actions: open_agent_tools(),
            }
        } else {
            update_status(
                k,
                version,
                entry.state.as_ref(),
                format!("Update {name}"),
                move |s| s.update_agent_tool(tool),
                move |s| s.check_agent_tool_update(tool, true),
            )
        }
    } else if let Some(Update::Failed { message, log }) = &entry.state {
        Status {
            meta: None,
            note: Some(Hint::Error(message.clone())),
            actions: Some(
                row()
                    .center_y()
                    .gap(12.0)
                    .children(copy_log_link(k, true, log))
                    .child(
                        ActionLink::new("Try again", move |s, _| {
                            s.check_agent_tool_update(tool, true)
                        })
                        .build(k),
                    ),
            ),
        }
    } else {
        Status::busy(k, None, None)
    };
    component_row(k, name, kind, status)
}

fn help(k: &Kit) -> El {
    row()
        .w_full()
        .justify_center()
        .center_y()
        .gap(8.0)
        .pt(4.0)
        .child(help_link(
            k,
            "Setup guide",
            "Install pi, sign in to a provider, and enable agent tools.",
            |s, _| s.open_setup_tour(),
        ))
        .child(link_sep(k))
        .child(help_link(
            k,
            "Release notes",
            format!("See what's new in Piron {}.", crate::VERSION),
            |s, tx| {
                s.open_release_notes(crate::VERSION, tx);
            },
        ))
        .child(link_sep(k))
        .child(help_link(
            k,
            "Report a bug",
            "Opens a bug report with your Piron and pi versions filled in.",
            State::report_bug,
        ))
        .child(link_sep(k))
        .child(help_link(
            k,
            "Report AI content",
            "Email the maintainer about inappropriate output. No chat data is attached.",
            |s, tx| {
                s.open_link(
                    "mailto:ihar.yazerski@gmail.com?subject=Piron%20content%20report",
                    tx,
                )
            },
        ))
}

fn help_link(
    k: &Kit,
    label: &'static str,
    help: impl Into<String>,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let hover = LinkPaint::new()
        .color(k.c.text_base)
        .underline(k.c.text_base);
    text(label)
        .font(k.ty.ui)
        .color(k.c.text_muted)
        .link(Link::new(0..label.len(), label).hover(hover).help(help))
        .on_link(move |s: &mut State, _, tx| on_press(s, tx))
}
