use rune::{El, Tx, row, text};
use rune_kit::{Button, ButtonVariant, Dialog, Kit, TextInput};

use crate::app::{ChangeTarget, ChatDialog, State};

pub fn chat_dialog(s: &State, k: &Kit, layer: &mut Vec<El>) {
    let Some(dialog) = &s.chat_dialog else {
        return;
    };
    let dialog = match dialog {
        ChatDialog::Rename { title, .. } => {
            let blank = title.text.trim().is_empty();
            let field = TextInput::new(title)
                .width(None)
                .placeholder("Title")
                .on_edit(State::rename_field)
                .on_submit(|s: &mut State, _: &mut Tx| s.rename_chat())
                .build(k);
            Dialog::new("rename-chat", "Rename chat")
                .child(rune::col().w_full().px(16.0).child(field))
                .child(buttons(
                    k,
                    Button::new("Rename")
                        .variant(ButtonVariant::Neutral)
                        .disabled(blank)
                        .on_press(State::rename_chat)
                        .build(k),
                ))
        }
        ChatDialog::Delete { title, .. } => {
            let what = if title.is_empty() {
                "This chat".to_owned()
            } else {
                format!("“{}”", short(title))
            };
            // `Dialog::description` wraps only at spaces; unbroken titles need `wrap_anywhere`.
            let said = text(format!(
                "{what} and its pi session are deleted for good. If its agent is working, it stops."
            ))
            .font(k.ty.ui.lh(20.0))
            .color(k.c.text_muted)
            .wrap_anywhere();
            Dialog::new("delete-chat", "Delete this chat?")
                .child(rune::col().w_full().px(16.0).mt(-8.0).child(said))
                .child(buttons(
                    k,
                    Button::new("Delete")
                        .variant(ButtonVariant::Danger)
                        .on_press(State::delete_chat)
                        .build(k),
                ))
        }
        ChatDialog::UndoChanges { target, files, .. } => {
            let file_label = match files {
                1 => "1 file".to_owned(),
                n => format!("{n} files"),
            };
            let title = match target {
                ChangeTarget::Turn(_) => "Undo this turn's changes?",
                ChangeTarget::Chat => "Undo this chat's changes?",
            };
            let scope = match target {
                ChangeTarget::Turn(_) => "before this turn ran",
                ChangeTarget::Chat => "before this chat changed them",
            };
            let said = text(format!(
                "This restores {file_label} to how they were {scope}. Files created here will be removed, and later edits to these files will be overwritten."
            ))
            .font(k.ty.ui.lh(20.0))
            .color(k.c.text_muted)
            .wrap();
            Dialog::new("undo-changes", title)
                .child(rune::col().w_full().px(16.0).mt(-8.0).child(said))
                .child(buttons(
                    k,
                    Button::new("Undo")
                        .variant(ButtonVariant::Danger)
                        .on_press(State::undo_changes)
                        .build(k)
                        .key("confirm-undo-changes"),
                ))
        }
    };
    dialog
        .open(true)
        .fit()
        .width(400.0)
        .on_close(State::close_chat_dialog)
        .build(k, layer);
}

fn short(title: &str) -> String {
    const MAX: usize = 80;
    let line = title.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(MAX) {
        Some((at, _)) => format!("{}…", line[..at].trim_end()),
        None => line,
    }
}

fn buttons(k: &Kit, action: El) -> El {
    row()
        .w_full()
        .padding(16.0)
        .gap(8.0)
        .justify_end()
        .child(
            Button::new("Cancel")
                .variant(ButtonVariant::Outline)
                .on_press(State::close_chat_dialog)
                .build(k),
        )
        .child(action)
}
