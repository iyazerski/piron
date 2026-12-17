use rune::{El, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit, TextInput};

use super::super::{ActionLink, CONTROL, inline_row, inset, line, link_sep, wide_row};
use super::provider_head_row;
use crate::app::{SettingsPage, State};
use crate::data::{Account, PromptKind, SignInPrompt};
use crate::view::widgets::busy;

pub(super) fn sign_in_button(
    label: &'static str,
    variant: ButtonVariant,
    choose: Option<String>,
    api_key: bool,
    k: &Kit,
) -> El {
    Button::new(label)
        .variant(variant)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            if let Some(id) = &choose {
                s.choose_provider(id);
            }
            start_sign_in(s, tx, api_key);
        })
        .build(k)
}

fn sign_in_buttons(account: &Account, k: &Kit) -> El {
    let key_variant = if account.oauth {
        ButtonVariant::Outline
    } else {
        ButtonVariant::Neutral
    };
    let oauth = account
        .oauth
        .then(|| sign_in_button("Sign in", ButtonVariant::Neutral, None, false, k));
    let key = account
        .api_key
        .then(|| sign_in_button("Use API key", key_variant, None, true, k));
    row().center_y().gap(8.0).children(key).children(oauth)
}

fn start_sign_in(s: &mut State, tx: &mut Tx, api_key: bool) {
    s.start_sign_in(api_key);
    tx.scroll_into_view("provider-pending");
}

pub(super) fn pending_provider(page: &SettingsPage, chosen: &Account, k: &Kit) -> El {
    let flow = &page.accounts.sign_in;
    let state = &flow.state;
    let dismiss = ActionLink::new("Cancel", |s, _| s.dismiss_provider())
        .a11y_label(format!("Cancel adding {}", chosen.name))
        .subtle()
        .help("Cancel")
        .build(k);
    let mut rows = Vec::new();
    if flow.is_running() {
        rows.extend(sign_in(page, k));
    } else if state.result.as_ref().is_some_and(|r| r.signed_in) {
        rows.push(inline_row(
            line(k, "Signed in.".to_owned(), k.c.success.fg),
            busy(16.0, k),
        ));
    } else {
        let says = match state.result.as_ref() {
            Some(failed) => {
                let why = failed.error.as_deref().unwrap_or("pi didn't say why");
                line(k, format!("Couldn't sign in: {why}"), k.c.danger.fg)
            }
            None => {
                let how = match (chosen.oauth, chosen.api_key) {
                    (true, true) => "Sign in with your account or an API key.",
                    (true, false) => "Sign in with your account.",
                    _ => "Sign in with an API key.",
                };
                line(k, how.to_owned(), k.c.text_muted)
            }
        };
        rows.push(inline_row(says, sign_in_buttons(chosen, k)));
    }
    col()
        .w_full()
        .key("provider-pending")
        .child(provider_head_row(
            page,
            &chosen.provider,
            Some("Adding provider".to_owned()),
            Some(dismiss),
            k,
        ))
        .child(inset(k, rows))
}

fn sign_in(page: &SettingsPage, k: &Kit) -> Vec<El> {
    let flow = &page.accounts.sign_in;
    let state = &flow.state;
    let cancel = || {
        ActionLink::new("Cancel", |s, _| s.close_sign_in())
            .subtle()
            .build(k)
    };
    let mut rows = Vec::new();
    if let Some(note) = &state.note {
        let links = (!state.note_links.is_empty()).then(|| {
            state.note_links.iter().enumerate().fold(
                row().center_y().gap(6.0),
                |links, (i, link)| {
                    let label = link.label.clone().unwrap_or_else(|| link.url.clone());
                    let url = link.url.clone();
                    let help = link.url.clone();
                    links.children((i > 0).then(|| link_sep(k))).child(
                        ActionLink::new(label, move |_, tx| drop(tx.open_url(&url)))
                            .help(help)
                            .build(k),
                    )
                },
            )
        });
        rows.push(
            col()
                .w_full()
                .gap(4.0)
                .child(row().w_full().child(line(k, note.clone(), k.c.text_muted)))
                .children(links),
        );
    }
    // pi's browser callback usually wins over a pasted code.
    let pasted = |p: &&SignInPrompt| p.kind != PromptKind::ManualCode || flow.paste;
    if let Some(prompt) = state.prompt.as_ref().filter(pasted) {
        let label = prompt.message.trim_end().trim_end_matches(':');
        if prompt.kind == PromptKind::Select {
            let choices = prompt.options.iter().map(|option| {
                let choice = option.clone();
                Button::new(option.clone())
                    .variant(ButtonVariant::Outline)
                    .on_press(move |s: &mut State| s.answer_sign_in(Some(choice.clone())))
                    .build(k)
            });
            rows.push(wide_row(
                k,
                label,
                None,
                col().gap(8.0).items_end().children(choices),
            ));
            rows.push(inline_row(el().grow(1.0), cancel()));
            return rows;
        }
        let mut field = TextInput::new(&flow.answer)
            .label(label)
            .placeholder(prompt.placeholder.as_deref().unwrap_or(""))
            .width(Some(CONTROL))
            .on_edit(|s: &mut State| {
                &mut s
                    .settings_state_mut()
                    .expect("the field is on the settings or setup page")
                    .accounts
                    .sign_in
                    .answer
            })
            .on_submit(|s: &mut State, _| s.answer_sign_in(None));
        if prompt.kind != PromptKind::Text {
            field = field.secure();
        }
        rows.push(wide_row(k, label, None, field.build(k)));
        let next = Button::new("Continue")
            .variant(ButtonVariant::Neutral)
            .on_press(|s: &mut State| s.answer_sign_in(None))
            .build(k);
        rows.push(inline_row(
            el().grow(1.0),
            row().center_y().gap(12.0).child(cancel()).child(next),
        ));
        return rows;
    }
    if let Some(device) = &state.device_code {
        let info = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(4.0)
            .child(
                text("Enter this code in your browser")
                    .font(k.ty.ui)
                    .color(k.c.text_base),
            )
            .child(
                text(device.code.clone())
                    .font(k.ty.mono)
                    .color(k.c.text_accent)
                    .selectable(true),
            );
        let (code, url) = (device.code.clone(), device.url.clone());
        let buttons = row()
            .center_y()
            .gap(12.0)
            .child(cancel())
            .child(ActionLink::new("Open page", move |_, tx| drop(tx.open_url(&url))).build(k))
            .child(
                Button::new("Copy code")
                    .variant(ButtonVariant::Neutral)
                    .on_press(move |_: &mut State, tx: &mut Tx| tx.copy(&code))
                    .build(k),
            );
        rows.push(inline_row(info, buttons));
        return rows;
    }
    let (says, paste) = match &state.browser {
        Some(_) => (
            "Finish signing in in your browser.",
            state
                .prompt
                .is_some()
                .then(|| ActionLink::new("Paste code", |s, _| s.paste_sign_in_code()).build(k)),
        ),
        None => ("Signing in…", None),
    };
    rows.push(inline_row(
        line(k, says.to_owned(), k.c.text_base),
        row().center_y().gap(12.0).children(paste).child(cancel()),
    ));
    rows
}
