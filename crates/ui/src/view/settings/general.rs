use rune::{Color, Cursor, El, col, el, row};
use rune_kit::{
    Kit, Placement, SegmentedControl, ShortcutRecorder, Switch, shortcut_error_message,
};

use super::{CONTROL, DEFAULT_MODEL, missing_model, section, setting_row, wide_row};
use crate::app::{SettingsPage, State};
use crate::data::SendBehavior;
use crate::prefs::{Accent, TextSize};
use crate::view::model_selector::{ModelOption, ModelSelector, model_options};
use crate::view::theme;

/// Only Piron.app has a login item.
const LOGIN_ITEM: bool = cfg!(target_os = "macos");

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

pub(super) fn general(s: &State, page: &SettingsPage, k: &'static Kit, layer: &mut Vec<El>) -> El {
    let at_login = page.settings.as_ref().is_some_and(|s| s.open_at_login);
    let expanded = page.settings.as_ref().is_some_and(|s| s.expand_tools);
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
    let login = LOGIN_ITEM.then(|| {
        setting_row(
            k,
            "Open at login",
            Some(
                "Starts Piron in the background so your phone can connect without opening the app.",
            ),
            Switch::new(at_login)
                .hide_label()
                .label("Open at login")
                .on_toggle(|s: &mut State| {
                    s.change_settings(|v| v.open_at_login = !v.open_at_login)
                })
                .build(k),
        )
    });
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

    col()
        .w_full()
        .gap(28.0)
        .child(section(
            k,
            "Window",
            None,
            col().w_full().pt(4.0).child(shortcut).children(login),
        ))
        .child(section(
            k,
            "Chat",
            None,
            col()
                .w_full()
                .pt(4.0)
                .child(tools)
                .child(send)
                .child(background_model(s, page, k, layer)),
        ))
}

fn shortcut_conflict(s: &State, page: &SettingsPage) -> bool {
    s.prefs.borrow().shortcut.is_some() && s.hotkey.get().is_none() && !page.shortcut.is_recording()
}

fn background_model(s: &State, page: &SettingsPage, k: &Kit, layer: &mut Vec<El>) -> El {
    let current = page
        .settings
        .as_ref()
        .and_then(|v| v.sidecar_model.as_deref());
    let default_id = s.catalog.default_model();
    let default_label = default_id
        .map(|id| format!("{} (default)", s.catalog.label(id)))
        .unwrap_or_else(|| "Default model".to_owned());
    let mut options =
        vec![ModelOption::new(DEFAULT_MODEL, default_label).mark(default_id.map(str::to_owned))];
    if let Some(models) = s.catalog.ready() {
        options.extend(model_options(models, false));
    }
    let picker = ModelSelector::new("sidecar", &page.model, &options, |s: &mut State| {
        s.settings_page_mut().map(|p| &mut p.model)
    })
    .label("Background model")
    .current_model(Some(current.unwrap_or(DEFAULT_MODEL)))
    .mark_model(current.or(default_id))
    .placeholder(missing_model(s, current))
    .placement(Placement::BottomEnd)
    .on_choose_model(|s: &mut State, id, _| {
        let model = (id != DEFAULT_MODEL).then(|| id.to_owned());
        s.change_settings(|v| v.sidecar_model = model);
    })
    .build(k, layer);
    setting_row(
        k,
        "Background model",
        Some("Names chats and cleans up dictation."),
        picker,
    )
}
