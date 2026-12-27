use rune::{Align, Color, El, Icon, ScrollSpec, TextStyle, Tx, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

use super::icons;
use super::settings;
use super::theme::Theme;
use super::widgets::busy;
use crate::app::{PiState, State, Tour, TourStep};
use crate::setup::Status;

const STAGE_WIDTH: f32 = 540.0;
const TOP_BAR_HEIGHT: f32 = 46.0;
const FOOTER_HEIGHT: f32 = 64.0;
const FOOTER_SIDE: f32 = 150.0;

pub fn view(s: &State, theme: &'static Theme, layer: &mut Vec<El>) -> El {
    let k = &theme.base;
    match (&s.setup.status, &s.setup.tour) {
        #[cfg(target_os = "macos")]
        (Some(status @ Status::NeedsApplications), _) => standalone(status, k),
        #[cfg(windows)]
        (
            Some(
                status @ (Status::ChooseEnvironment
                | Status::NeedsWsl(_)
                | Status::ChooseWsl(_)
                | Status::NeedsEngine(_)
                | Status::InstallingEngine),
            ),
            _,
        ) => standalone(status, k),
        (_, Some(tour)) => tour_view(s, tour, theme, layer),
        (Some(status), None) => standalone(status, k),
        (None, None) => unreachable!("setup view isn't shown without status or tour"),
    }
}

fn tour_view(s: &State, tour: &Tour, theme: &'static Theme, layer: &mut Vec<El>) -> El {
    let k = &theme.base;
    let pi_ready = s.pi_ready();
    let stage = match tour.step {
        TourStep::Pi => pi_stage(s, k),
        TourStep::Accounts => accounts_stage(s, tour, theme, layer),
        TourStep::AgentTools => agent_tools_stage(s, tour, theme),
        TourStep::Import => import_stage(s, tour, k),
    };

    let back = match tour.step {
        TourStep::Pi => el(),
        TourStep::Accounts | TourStep::AgentTools | TourStep::Import => Button::new("Back")
            .variant(ButtonVariant::Ghost)
            .on_press(State::tour_back)
            .build(k),
    };

    let next = match tour.step {
        TourStep::Pi if !pi_ready => None,
        TourStep::Pi | TourStep::Accounts | TourStep::AgentTools => Some(
            Button::new("Continue")
                .variant(ButtonVariant::Ghost)
                .on_press(State::tour_next)
                .build(k),
        ),
        TourStep::Import => Some(
            Button::new("Start chatting")
                .variant(ButtonVariant::Ghost)
                .on_press(State::finish_setup)
                .build(k),
        ),
    };

    let footer = col()
        .w_full()
        .child(el().w_full().h(1.0).fill(k.c.border_muted))
        .child(
            row()
                .w_full()
                .h(FOOTER_HEIGHT)
                .px(24.0)
                .center_y()
                .child(row().w(FOOTER_SIDE).center_y().child(back))
                .child(
                    row()
                        .grow(1.0)
                        .justify_center()
                        .center_y()
                        .child(step_dots(tour.step, pi_ready, k)),
                )
                .child(row().w(FOOTER_SIDE).justify_end().center_y().children(next)),
        );

    col()
        .w_full()
        .h_full()
        .fill(k.c.bg_base)
        .child(top_bar(None, k))
        .child(centered_stage(format!("tour-{:?}", tour.step), stage))
        .child(footer)
}

fn top_bar(standalone: Option<&Status>, k: &Kit) -> El {
    let action = match standalone {
        #[cfg(target_os = "macos")]
        Some(Status::NeedsApplications) => el(),
        #[cfg(windows)]
        Some(Status::ChooseEnvironment) => el(),
        None | Some(Status::NeedsPi(_) | Status::Failed { .. }) => Button::new("Skip")
            .variant(ButtonVariant::GhostMuted)
            .control_size(ControlSize::Small)
            .on_press(State::finish_setup)
            .build(k),
        Some(_) => Button::new("Settings")
            .variant(ButtonVariant::GhostMuted)
            .control_size(ControlSize::Small)
            .on_press(State::open_settings)
            .build(k),
    };
    row()
        .w_full()
        .h(TOP_BAR_HEIGHT)
        .px(16.0)
        .center_y()
        .window_drag()
        .child(el().grow(1.0))
        .child(action)
}

fn standalone(status: &Status, k: &Kit) -> El {
    col()
        .w_full()
        .h_full()
        .fill(k.c.bg_base)
        .child(top_bar(Some(status), k))
        .child(centered_stage(
            "setup-standalone".to_owned(),
            status_stage(status, false, k),
        ))
        .child(el().w_full().h(TOP_BAR_HEIGHT))
}

fn centered_stage(key: String, content: El) -> El {
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .justify_center()
        .items_center()
        .px(32.0)
        .py(16.0)
        .child(
            col()
                .key(key)
                .w_full()
                .max_w(STAGE_WIDTH)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(content),
        )
}

fn step_dots(current: TourStep, pi_ready: bool, k: &Kit) -> El {
    row()
        .gap(2.0)
        .center_y()
        .children(TourStep::ALL.into_iter().map(|step| {
            let active = step == current;
            let reachable = step == TourStep::Pi || pi_ready;
            let (width, color) = if active {
                (22.0, k.c.text_base)
            } else if reachable {
                (6.0, k.c.text_muted)
            } else {
                (6.0, k.c.border_muted)
            };
            let dot = el().w(width).h(6.0).radius(3.0).fill(color);
            let mut hit = row()
                .key(format!("step-dot-{step:?}"))
                .role("button")
                .label(step.label())
                .px(4.0)
                .py(8.0)
                .center_y()
                .child(dot);
            if reachable && !active {
                hit = hit
                    .cursor(rune::Cursor::Pointer)
                    .on_press(move |s: &mut State| s.tour_step(step));
            }
            hit
        }))
}

fn hero(glyph: &'static Icon, tint: Option<Color>, title: &str, subtitle: &str, k: &Kit) -> El {
    let title_font = TextStyle {
        size: 22.0,
        line_height: 28.0,
        ..k.ty.body_medium
    };
    let subtitle_font = TextStyle {
        size: 13.5,
        line_height: 20.0,
        ..k.ty.ui
    };
    let badge = row()
        .w(44.0)
        .h(44.0)
        .radius(12.0)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_muted)
        .justify_center()
        .center_y()
        .child(icon(glyph, 20.0).color(tint.unwrap_or(k.c.text_base)));

    col()
        .w_full()
        .items_center()
        .gap(10.0)
        .pb(8.0)
        .child(badge)
        .child(
            text(title.to_owned())
                .font(title_font)
                .color(k.c.text_base)
                .align(Align::Center)
                .wrap(),
        )
        .child(
            text(subtitle.to_owned())
                .w_full()
                .max_w(440.0)
                .font(subtitle_font)
                .color(k.c.text_muted)
                .align(Align::Center)
                .wrap(),
        )
}

fn card(k: &Kit, child: El) -> El {
    col()
        .w_full()
        .radius(k.radius.lg)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_muted)
        .child(child)
}

fn action_card(k: &Kit, title: impl rune::IntoTextStr, detail: &str, action: El) -> El {
    card(
        k,
        row()
            .w_full()
            .px(16.0)
            .py(14.0)
            .center_y()
            .gap(12.0)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text(title).font(k.ty.ui_medium).color(k.c.text_base))
                    .child(
                        text(detail)
                            .font(k.ty.text_small)
                            .color(k.c.text_muted)
                            .wrap(),
                    ),
            )
            .child(action),
    )
}

fn busy_card(k: &Kit, label: &str) -> El {
    card(
        k,
        row()
            .w_full()
            .px(16.0)
            .py(18.0)
            .justify_center()
            .center_y()
            .gap(10.0)
            .child(busy(16.0, k))
            .child(text(label).font(k.ty.ui).color(k.c.text_muted)),
    )
}

fn pi_stage(s: &State, k: &Kit) -> El {
    if s.pi_ready() && !matches!(s.setup.status, Some(Status::InstallingPi(_))) {
        let (title, detail) = match &s.setup.pi {
            PiState::Installed(info) => (format!("pi {}", info.version), info.location.clone()),
            _ => ("pi".to_owned(), "Ready on this machine.".to_owned()),
        };
        let check = row()
            .w(28.0)
            .h(28.0)
            .radius(14.0)
            .fill(k.c.success.fg.alpha(0.14))
            .justify_center()
            .center_y()
            .child(icon(&icons::CHECK, 14.0).color(k.c.success.fg));
        let status_card = card(
            k,
            row()
                .w_full()
                .px(16.0)
                .py(14.0)
                .center_y()
                .gap(12.0)
                .child(check)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text(title).font(k.ty.ui_medium).color(k.c.text_base))
                        .child(
                            text(detail)
                                .font(k.ty.text_small)
                                .color(k.c.text_muted)
                                .truncate(),
                        ),
                )
                .child(
                    text("Installed")
                        .font(k.ty.text_small_medium)
                        .color(k.c.success.fg),
                ),
        );
        return col()
            .w_full()
            .gap(16.0)
            .child(hero(
                &icons::TERMINAL,
                Some(k.c.success.fg),
                "pi is ready",
                "Piron uses pi to run coding agents and keep your sessions in sync.",
                k,
            ))
            .child(status_card);
    }

    match &s.setup.status {
        Some(
            status @ (Status::Checking
            | Status::InstallingPi(_)
            | Status::NeedsPi(_)
            | Status::Failed { .. }),
        ) => status_stage(status, true, k),
        _ => status_stage(&Status::NeedsPi(None), true, k),
    }
}

fn engine_status(s: &State, k: &Kit) -> El {
    super::widgets::engine_note(s, k).unwrap_or_else(|| busy_card(k, "Starting Piron's engine…"))
}

fn accounts_stage(s: &State, tour: &Tour, theme: &'static Theme, layer: &mut Vec<El>) -> El {
    let k = &theme.base;
    let body = if !s.engine_up {
        engine_status(s, k)
    } else {
        settings::accounts_section(&tour.settings, &theme.controls, layer)
    };
    col()
        .w_full()
        .gap(16.0)
        .child(hero(
            &icons::ACCOUNT,
            None,
            "Sign in to a provider",
            "Connect an account or API key so pi can answer your chats. You can change providers anytime in Settings.",
            k,
        ))
        .child(body)
}

fn agent_tools_stage(s: &State, tour: &Tour, theme: &'static Theme) -> El {
    let k = &theme.base;
    let body = if !s.engine_up {
        engine_status(s, k)
    } else {
        settings::agent_tools_section(&tour.settings, &theme.controls)
    };
    col()
        .w_full()
        .gap(16.0)
        .child(hero(
            &icons::EXTENSIONS,
            None,
            "Enable agent tools",
            "Choose which extra tools Piron loads into your chats. You can change these anytime in Settings.",
            k,
        ))
        .child(body)
}

fn import_stage(s: &State, tour: &Tour, k: &Kit) -> El {
    let subtitle = match &tour.settings.import.status {
        None => "Checking for unsynced chats from Claude Code and Codex.",
        Some(Ok(_)) if tour.settings.import.unsynced_total() > 0 => {
            "Unsynced chats were found from other harnesses. Import them into Piron so you can continue where you left off."
        }
        Some(Ok(_)) => {
            "No unsynced chats found from Claude Code or Codex. You can import chats anytime in Settings."
        }
        Some(Err(_)) => "You can try checking again or import chats later from Settings.",
    };
    let body = if !s.engine_up {
        engine_status(s, k)
    } else {
        card(
            k,
            col()
                .w_full()
                .px(18.0)
                .py(10.0)
                .child(settings::import_section(&tour.settings, k)),
        )
    };
    col()
        .w_full()
        .gap(16.0)
        .child(hero(&icons::IMPORT, None, "Import your chats", subtitle, k))
        .child(body)
}

fn status_stage(status: &Status, in_tour: bool, k: &Kit) -> El {
    let quiet = |label: &str, action: fn(&mut State)| {
        Button::new(label)
            .variant(ButtonVariant::GhostMuted)
            .control_size(ControlSize::Small)
            .on_press(action)
            .build(k)
    };
    let pi_instructions = || {
        Button::new("pi install instructions")
            .variant(ButtonVariant::GhostMuted)
            .control_size(ControlSize::Small)
            .on_press(|s: &mut State, tx: &mut Tx| s.open_link("https://pi.dev", tx))
            .build(k)
    };

    match status {
        Status::Checking => col()
            .w_full()
            .gap(16.0)
            .child(hero(
                &icons::TERMINAL,
                None,
                "Checking for pi",
                "Looking for Piron's engine and pi.",
                k,
            ))
            .child(busy_card(k, "Checking…")),
        #[cfg(target_os = "macos")]
        Status::NeedsApplications => col()
            .w_full()
            .gap(16.0)
            .child(hero(
                &icons::FOLDER,
                None,
                "Move Piron to Applications",
                "Piron is running from a disk image or temporary folder. Quit Piron, drag Piron.app into your Applications folder, and open it from there.",
                k,
            ))
            .child(action_card(
                k,
                "Applications folder",
                "Keeps background agents and updates working after ejecting the installer.",
                Button::new("Open Applications")
                    .variant(ButtonVariant::Contrast)
                    .on_press(State::open_applications)
                    .build(k),
            ))
            .child(
                row().w_full().justify_center().child(
                    Button::new("Quit Piron")
                        .variant(ButtonVariant::GhostMuted)
                        .control_size(ControlSize::Small)
                        .on_press(|_: &mut State, tx: &mut Tx| tx.quit())
                        .build(k),
                ),
            ),
        #[cfg(windows)]
        Status::ChooseEnvironment => col()
            .w_full()
            .gap(16.0)
            .child(hero(
                &icons::TERMINAL,
                None,
                "Where do you want to run pi?",
                "Choose where your projects and tools live. Each environment keeps its own chats and accounts. You can switch in Settings.",
                k,
            ))
            .child(action_card(
                k,
                "Windows (recommended)",
                "Use Windows tools directly. No WSL required.",
                Button::new("Use Windows")
                    .variant(ButtonVariant::Contrast)
                    .on_press(|s: &mut State| s.select_environment(crate::prefs::Environment::Windows))
                    .build(k),
            ))
            .child(action_card(
                k,
                "Windows Subsystem for Linux",
                "Use pi, projects and tools in a Linux distribution.",
                Button::new("Use WSL")
                    .on_press(|s: &mut State| s.select_environment(crate::prefs::Environment::Wsl))
                    .build(k),
            )),
        #[cfg(windows)]
        Status::NeedsWsl(detail) => {
            let subtitle = if detail.is_empty() {
                "Piron runs pi and its tools in WSL. Install WSL, restart Windows if asked, and create your Linux user."
                    .to_owned()
            } else {
                format!(
                    "Piron runs pi and its tools in WSL. Install WSL, restart Windows if asked, and create your Linux user.

{detail}"
                )
            };
            let (detail, action) = (
                "Follow Microsoft's instructions, then come back and check again.",
                Button::new("WSL setup guide").on_press(|s: &mut State, tx: &mut Tx| {
                    s.open_link("https://learn.microsoft.com/windows/wsl/install", tx);
                }),
            );
            col()
                .w_full()
                .gap(16.0)
                .child(hero(
                    &icons::TERMINAL,
                    None,
                    "Set up Linux for pi",
                    &subtitle,
                    k,
                ))
                .child(action_card(
                    k,
                    "Windows Subsystem for Linux",
                    detail,
                    action.variant(ButtonVariant::Contrast).build(k),
                ))
                .child(
                    row()
                        .w_full()
                        .justify_center()
                        .child(quiet("Check again", State::check_setup)),
                )
        }
        #[cfg(windows)]
        Status::ChooseWsl(names) => col()
            .w_full()
            .gap(12.0)
            .child(hero(
                &icons::TERMINAL,
                None,
                "Choose a WSL distribution",
                "Pick the distribution where you use pi. Piron will remember it without changing your Windows default.",
                k,
            ))
            .children(names.iter().map(|name| {
                let name = name.clone();
                Button::new(name.clone())
                    .on_press(move |s: &mut State| s.choose_wsl(name.clone()))
                    .build(k)
            })),
        #[cfg(windows)]
        Status::NeedsEngine(distribution) => col()
            .w_full()
            .gap(16.0)
            .child(hero(
                &icons::TERMINAL,
                None,
                "Set up Piron's engine",
                &format!(
                    "Install the bundled engine in {distribution}? Piron will also keep it in sync when you update the Windows app. This stops any running Piron chats in that distribution. Your projects, pi settings and chat history stay where they are."
                ),
                k,
            ))
            .child(action_card(
                k,
                format!("Piron engine ({distribution})"),
                "Installs to ~/.local/bin inside this WSL distribution.",
                Button::new("Install engine")
                    .variant(ButtonVariant::Contrast)
                    .on_press(State::setup_engine)
                    .build(k),
            )),
        #[cfg(windows)]
        Status::InstallingEngine => col()
            .w_full()
            .gap(16.0)
            .child(hero(
                &icons::TERMINAL,
                None,
                "Setting up the engine",
                "Installing the engine bundled with this version of Piron.",
                k,
            ))
            .child(busy_card(k, "Waiting for any old engine to stop first…")),
        Status::NeedsPi(distribution) => {
            let (title, subtitle) = match distribution {
                Some(distro) => (
                    "Install pi in WSL",
                    format!(
                        "Piron's engine is ready in {distro}. Install pi there so Piron can run coding agents."
                    ),
                ),
                None => (
                    "Install pi",
                    "Piron runs pi coding agents. Install pi now, or install it yourself from pi.dev."
                        .to_owned(),
                ),
            };
            let links = row()
                .w_full()
                .justify_center()
                .center_y()
                .gap(4.0)
                .child(quiet("Check again", State::check_setup))
                .child(pi_instructions());
            #[cfg(windows)]
            let links = links.children(distribution.as_ref().map(|_| {
                quiet("Open WSL terminal", State::open_wsl_terminal)
            }));
            let detail = match distribution {
                #[cfg(windows)]
                None => "Opens pi's installer in PowerShell. Accept Node.js and Git Bash if prompted.",
                _ => "Downloads Node.js 22 if needed and runs pi's official installer.",
            };
            col()
                .w_full()
                .gap(16.0)
                .child(hero(&icons::TERMINAL, None, title, &subtitle, k))
                .child(action_card(
                    k,
                    "pi coding agent",
                    detail,
                    Button::new("Install pi")
                        .variant(ButtonVariant::Contrast)
                        .on_press(State::install_pi)
                        .build(k),
                ))
                .child(links)
        }
        Status::InstallingPi(stage) => col()
            .w_full()
            .gap(16.0)
            .child(hero(
                &icons::TERMINAL,
                None,
                "Installing pi",
                "Piron uses pi's official installer from pi.dev.",
                k,
            ))
            .child(busy_card(k, stage))
            .child(row().w_full().justify_center().child(quiet("Cancel", State::cancel_pi_install))),
        Status::Failed { message, log } => {
            let primary = if in_tour || log.is_some() {
                Button::new("Install pi")
                    .variant(ButtonVariant::Contrast)
                    .on_press(State::install_pi)
                    .build(k)
            } else {
                Button::new("Try again")
                    .variant(ButtonVariant::Contrast)
                    .on_press(State::check_setup)
                    .build(k)
            };
            let mut links = row().w_full().justify_center().center_y().gap(4.0);
            if in_tour || log.is_some() {
                links = links.child(quiet("Try again", State::check_setup));
            }
            if let Some(log) = log.clone() {
                links = links.child(
                    Button::new("Copy log")
                        .variant(ButtonVariant::GhostMuted)
                        .control_size(ControlSize::Small)
                        .on_press(move |_: &mut State, tx: &mut Tx| tx.copy(log.clone()))
                        .build(k),
                );
            }
            links = links.child(pi_instructions());
            col()
                .w_full()
                .gap(16.0)
                .child(hero(
                    &icons::ALERT,
                    Some(k.c.danger.fg),
                    "Setup couldn't finish",
                    "You can retry below or install pi manually from pi.dev.",
                    k,
                ))
                .child(card(
                    k,
                    row()
                        .w_full()
                        .px(16.0)
                        .py(14.0)
                        .center_y()
                        .gap(12.0)
                        .child(
                            text(message.clone())
                                .font(k.ty.ui)
                                .color(k.c.danger.fg)
                                .wrap()
                                .grow(1.0)
                                .min_w(0.0),
                        )
                        .child(primary),
                ))
                .child(links)
        }
        Status::Ready => unreachable!("ready status isn't rendered as a setup blocker"),
    }
}
