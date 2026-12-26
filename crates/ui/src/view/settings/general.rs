use rune::{Color, Cursor, El, col, el, row};
use rune_kit::{Kit, SegmentedControl, ShortcutRecorder, Switch, shortcut_error_message};

use super::{CONTROL, section, setting_row, wide_row};
use crate::app::{SettingsPage, State};
use crate::data::SendBehavior;
use crate::prefs::{Accent, TextSize};
use crate::view::theme;

pub(super) fn appearance(s: &State, k: &Kit) -> El {
    section(
        k,
        "Theme",
        None,
        col()
            .w_full()
            .pt(4.0)
            .child(accents(s, k))
            .child(text_size(s, k)),
    )
}

fn accents(s: &State, k: &Kit) -> El {
    let current = s.prefs.borrow().accent;
    let choices = row()
        .role("radiogroup")
        .label("Accent color")
        .gap(8.0)
        .children(Accent::ALL.map(|accent| {
            let color = theme::get(accent).base.c.bg_accent;
            el().key(accent.name())
                .role("radio")
                .label(accent.name())
                .checked(current == accent)
                .focusable(true)
                .focus_ring(2.0, 2.0, k.c.border_focus)
                .size(28.0, 28.0)
                .radius(14.0)
                .border(
                    2.0,
                    if current == accent {
                        color
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .child(el().size(18.0, 18.0).radius(9.0).fill(color).a11y_hidden())
                .items_center()
                .justify_center()
                .cursor(Cursor::Pointer)
                .help(accent.name())
                .on_press(move |s: &mut State| {
                    s.prefs.borrow_mut().accent = accent;
                    s.save_prefs();
                })
        }));
    setting_row(
        k,
        "Accent color",
        Some("Used for links, active indicators, and focus rings."),
        choices,
    )
}

fn text_size(s: &State, k: &Kit) -> El {
    let current = s.prefs.borrow().text_size;
    let picker = SegmentedControl::new(
        &TextSize::ALL.map(TextSize::name),
        TextSize::ALL.iter().position(|&size| size == current),
    )
    .width(Some(CONTROL))
    .on_pick(|s: &mut State, i, _| s.set_text_size(TextSize::ALL[i]))
    .build(k);
    wide_row(
        k,
        "Text size",
        Some("Scales chat messages and interface labels."),
        picker,
    )
}

pub(super) fn general(s: &State, page: &SettingsPage, k: &'static Kit) -> El {
    let expanded = s.expand_tools.get();
    let conflict = shortcut_conflict(s, page);
    let shortcut = wide_row(
        k,
        "Quick window",
        Some(if conflict {
            "Another app uses this shortcut. Record another to use the quick window."
        } else {
            "Global shortcut to open the floating chat window from any app."
        }),
        ShortcutRecorder::new("shortcut", &page.shortcut, |s: &mut State| {
            &mut s
                .settings_page_mut()
                .expect("the recorder is on the settings page")
                .shortcut
        })
        .label("Show the quick window")
        .on_change(|s: &mut State, shortcut, _| s.change_shortcut(shortcut))
        .error_message(shortcut_error_message)
        .width(CONTROL)
        .build(k),
    );
    #[cfg(not(windows))]
    let login = cfg!(target_os = "macos").then(|| {
        super::switch_setting(
            k,
            "Open at login",
            "Starts Piron in the background so your phone can connect without opening the app.",
            page.settings.as_ref().is_some_and(|v| v.open_at_login),
            |v| v.open_at_login = !v.open_at_login,
        )
    });
    #[cfg(windows)]
    let login = crate::is_msix().then(|| startup_row(s, page, k));
    let tools = wide_row(
        k,
        "Tool calls",
        None,
        SegmentedControl::new(&["Collapsed", "Expanded"], Some(usize::from(expanded)))
            .width(Some(CONTROL))
            .on_pick(|s: &mut State, i, _| s.change_settings(|v| v.expand_tools = i == 1))
            .build(k),
    );
    let send = wide_row(
        k,
        "Send while working",
        None,
        SegmentedControl::new(
            &["Queue", "Steer"],
            Some(usize::from(page.settings.as_ref().is_some_and(
                |settings| settings.send_behavior == SendBehavior::Steer,
            ))),
        )
        .width(Some(CONTROL))
        .on_pick(|s: &mut State, index, _| {
            s.change_settings(|settings| {
                settings.send_behavior = if index == 0 {
                    SendBehavior::Queue
                } else {
                    SendBehavior::Steer
                };
            })
        })
        .build(k),
    );

    let window = col().w_full().pt(4.0).child(shortcut).children(login);
    #[cfg(windows)]
    let window = {
        use crate::prefs::Environment;
        let selected = s.prefs.borrow().environment.unwrap_or_default();
        let description = if crate::ENVIRONMENT
            .get()
            .is_some_and(|active| *active != selected)
        {
            "Press Ctrl+Q and reopen Piron to switch. Your chats stay where they are."
        } else {
            "Windows and WSL have separate projects, chats and accounts."
        };
        window.child(wide_row(
            k,
            "Run pi in",
            Some(description),
            SegmentedControl::new(
                &["Windows", "WSL"],
                Some(usize::from(selected == Environment::Wsl)),
            )
            .width(Some(CONTROL))
            .on_pick(|s: &mut State, i, _| {
                s.select_environment([Environment::Windows, Environment::Wsl][i])
            })
            .build(k),
        ))
    };
    col()
        .w_full()
        .gap(28.0)
        .child(section(k, "Window", None, window))
        .child(section(
            k,
            "Chat",
            None,
            col()
                .w_full()
                .pt(4.0)
                .child(tools)
                .child(send)
                .child(dictation_row(page, k)),
        ))
}

fn shortcut_conflict(s: &State, page: &SettingsPage) -> bool {
    s.prefs.borrow().shortcut.is_some() && s.hotkey.get().is_none() && !page.shortcut.is_recording()
}

fn dictation_row(page: &SettingsPage, k: &Kit) -> El {
    use crate::data::DictationStatus;
    #[cfg(windows)]
    let (size, requirement) = if crate::native_windows() {
        ("508 MB", "Runs locally on Windows.")
    } else {
        ("508 MB", "Requires x64 WSL with glibc 2.38 or newer.")
    };
    #[cfg(not(windows))]
    let (size, requirement) = if cfg!(target_os = "macos") {
        ("556 MB", "Requires macOS 14 or newer.")
    } else {
        ("508 MB", "Requires x64 Linux with glibc 2.38 or newer.")
    };
    let enabled = page.settings.as_ref().is_some_and(|s| s.dictation);
    let status = enabled.then_some(page.dictation.as_ref()).flatten();
    let description = match status {
        Some(DictationStatus::Ready) => {
            "Transcribes speech from your microphone or phone locally. Turning this off keeps the shared model."
                .to_owned()
        }
        Some(DictationStatus::Failed(why)) => format!("{why}. {requirement} Turn off and on to retry."),
        Some(DictationStatus::Downloading(100)) => "Verifying and installing Ribbon…".to_owned(),
        Some(DictationStatus::Downloading(percent)) => {
            format!("Downloading Ribbon… {percent}% of {size}")
        }
        _ if enabled => "Preparing dictation…".to_owned(),
        _ => format!(
            "Transcribe speech from your microphone or phone locally. Downloads Ribbon 1 Clean (~{size}) if needed. {requirement}"
        ),
    };
    let toggle = Switch::new(enabled)
        .hide_label()
        .label("Dictation")
        .on_toggle(move |s: &mut State| {
            #[cfg(target_os = "macos")]
            if !enabled && !objc2::available!(macos = 14.0) {
                return s.fail(
                    "Can't enable dictation",
                    "Dictation requires macOS 14 or newer.",
                );
            }
            s.change_settings(|v| v.dictation = !enabled);
        })
        .build(k);
    setting_row(k, "Dictation", Some(&description), toggle)
}

#[cfg(windows)]
fn startup_row(s: &State, page: &SettingsPage, k: &Kit) -> El {
    use windows::ApplicationModel::StartupTaskState as Startup;

    let (description, control) = match &page.startup {
        None => ("Checking Windows startup settings…", el()),
        Some(Err(_)) => ("Couldn't read Windows startup settings.", el()),
        Some(Ok((_, Startup::DisabledByUser))) => (
            "Disabled in Windows. Enable Piron in Settings → Apps → Startup.",
            el(),
        ),
        Some(Ok((_, Startup::EnabledByPolicy))) => ("Enabled by your organization.", el()),
        Some(Ok((_, Startup::DisabledByPolicy))) => ("Disabled by your organization.", el()),
        Some(Ok((_, state))) => {
            let hint = if s.prefs.borrow().environment == Some(crate::prefs::Environment::Wsl) {
                "Starts Piron and WSL in the background when you sign in."
            } else {
                "Starts Piron in the background when you sign in."
            };
            let toggle = Switch::new(*state == Startup::Enabled)
                .hide_label()
                .label("Open at login")
                .on_toggle(State::toggle_startup)
                .build(k);
            (hint, toggle)
        }
    };
    setting_row(k, "Open at login", Some(description), control)
}
