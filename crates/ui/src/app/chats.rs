use std::collections::{BTreeSet, HashMap};

use rune::{Drag, Phase, PointerPress, PopupItem, PopupMenu, TextEdit, Tx};
use serde_json::{Value, json};

use super::{ChangeTarget, Changes, ChatPage, State, Window};

/// Marks a project's whole area in the chat list as a place to drop a chat.
pub struct DropProject(pub String);

const MOVE_TO: &str = "move-to:";

pub enum ChatDialog {
    Rename {
        chat: String,
        title: Box<TextEdit>,
    },
    Delete {
        chat: String,
        title: String,
    },
    UndoChanges {
        chat: String,
        target: ChangeTarget,
        files: usize,
    },
}

impl State {
    pub fn chat_menu(&mut self, id: String, at: PointerPress, tx: &mut Tx) {
        let other = match self.window {
            Window::Main => "Open in Quick Window",
            Window::Quick => "Open in Main Window",
        };
        let targets = self.move_targets(&id);
        let movable = !targets.is_empty();
        let projects = PopupMenu::new().items(
            targets
                .into_iter()
                .map(|(project, title)| PopupItem::new(format!("{MOVE_TO}{project}"), title)),
        );
        let menu = PopupMenu::new()
            .item(PopupItem::new("peer", other))
            .submenu_enabled("Move to", projects, movable)
            .separator()
            .item(PopupItem::new("copy-id", "Copy Chat ID"))
            .item(PopupItem::new("rename", "Rename…"))
            .item(PopupItem::new("delete", "Delete…"));
        tx.popup_menu(menu, at, move |s: &mut State, picked, tx| match picked {
            Some("peer") => s.open_in_peer(id),
            Some("copy-id") => tx.copy(&id),
            Some("rename") => s.ask_rename(id),
            Some("delete") => s.ask_delete(id),
            Some(picked) => {
                if let Some(project) = picked.strip_prefix(MOVE_TO) {
                    s.move_chat(id, project.to_owned());
                }
            }
            None => {}
        });
    }

    /// The ids and menu titles of the listed projects this chat can move to, by name.
    fn move_targets(&self, id: &str) -> Vec<(String, String)> {
        let chats = || self.list.chats.iter().flatten();
        let Some(source) = chats().find(|chat| chat.id == id) else {
            return Vec::new();
        };
        let projects: BTreeSet<(&str, &str, &str)> = chats()
            .filter_map(|chat| chat.project.as_ref())
            .map(|p| (p.name.as_str(), p.path.as_str(), p.id.as_str()))
            .collect();
        let mut named: HashMap<&str, usize> = HashMap::new();
        for (name, ..) in &projects {
            *named.entry(name).or_default() += 1;
        }

        projects
            .into_iter()
            .filter(|(_, _, project)| source.cwd != *project)
            .map(|(name, path, project)| {
                // Projects that share a name are told apart by their path.
                let title = if named[name] > 1 {
                    format!("{name} ({path})")
                } else {
                    name.to_owned()
                };
                (project.to_owned(), title)
            })
            .collect()
    }

    pub fn drag_chat(&mut self, id: &str, drag: &Drag, tx: &mut Tx) {
        if drag.cancelled() {
            self.list.drag_chat = None;
            self.list.drop_project = None;
            return;
        }
        if drag.phase == Phase::Down
            || self.list.drag_chat.is_none() && drag.dx.hypot(drag.dy) < 4.0
        {
            return;
        }
        self.list.drag_chat = Some(id.to_owned());
        let id = id.to_owned();
        let dropped = drag.phase == Phase::Up;
        let [x, y] = drag.window_point();
        tx.element_at(x, y, move |s: &mut State, picked, _| {
            let target = picked.and_then(|p| p.data::<DropProject>().map(|p| p.0.clone()));
            let source = s.list.chats.iter().flatten().find(|chat| chat.id == id);
            let target = target.filter(|target| source.is_some_and(|chat| chat.cwd != *target));
            s.list.drop_project = target.clone();
            if dropped {
                s.list.drag_chat = None;
                s.list.drop_project = None;
                if let Some(project) = target {
                    s.move_chat(id, project);
                }
            }
        });
    }

    fn move_chat(&mut self, chat: String, project: String) {
        self.api.call(
            "move_chat",
            json!({ "chat": chat, "project": project }),
            |s, result: Result<Value, String>, _| {
                if let Err(e) = result {
                    s.fail("Couldn't move the chat", e);
                }
            },
        );
    }

    pub fn ask_rename(&mut self, id: String) {
        let mut title = TextEdit::new(self.title_of(&id));
        title.set_selection(0, title.text.len());
        title.focused = true;
        self.chat_dialog = Some(ChatDialog::Rename {
            chat: id,
            title: Box::new(title),
        });
    }

    pub fn ask_delete(&mut self, id: String) {
        let title = self.title_of(&id);
        self.chat_dialog = Some(ChatDialog::Delete { chat: id, title });
    }

    pub fn ask_undo_changes(&mut self) {
        let Some(chat) = self.chat().and_then(ChatPage::existing) else {
            return;
        };
        if chat.changes_loading || chat.chat.as_ref().is_some_and(|c| c.is_working()) {
            return;
        }
        let Some(Changes::Ready(diff_page)) = &chat.changes else {
            return;
        };
        let files = diff_page.diff.files().len();
        if files == 0 {
            return;
        }
        self.chat_dialog = Some(ChatDialog::UndoChanges {
            chat: chat.id.clone(),
            target: chat.changes_of.clone(),
            files,
        });
    }

    pub fn close_chat_dialog(&mut self) {
        self.chat_dialog = None;
    }

    pub fn rename_field(&mut self) -> &mut TextEdit {
        match &mut self.chat_dialog {
            Some(ChatDialog::Rename { title, .. }) => title,
            _ => &mut self.scratch_title,
        }
    }

    pub fn rename_chat(&mut self) {
        let Some(ChatDialog::Rename { chat, title }) = &self.chat_dialog else {
            return;
        };
        let title = title.text.trim();
        if title.is_empty() {
            return;
        }
        let args = json!({ "chat": chat, "title": title });
        self.chat_dialog = None;
        self.api.call(
            "rename_chat",
            args,
            |s, result: Result<Value, String>, _| {
                if let Err(e) = result {
                    s.fail("Couldn't rename", e);
                }
            },
        );
    }

    pub fn undo_changes(&mut self) {
        let Some(ChatDialog::UndoChanges { chat, target, .. }) = self.chat_dialog.take() else {
            return;
        };
        let Some(page) = self.chat_mut() else { return };
        let nav = page.nav;
        let mut args = json!({ "chat": chat });
        if let ChangeTarget::Turn(turn) = &target {
            args["turn"] = json!(turn);
        }
        if let Some(existing) = page.existing_mut().filter(|c| c.id == chat) {
            existing.changes_loading = true;
            existing.changes_req += 1;
        }
        self.api.call(
            "undo_changes",
            args,
            move |s, result: Result<Value, String>, _| match result {
                Ok(out) => {
                    let count = out.get("files").and_then(Value::as_u64).unwrap_or(0);
                    if let Some(existing) = s.existing_at(nav).filter(|c| c.id == chat) {
                        existing.changes_loading = false;
                        existing.invalidate_details();
                        if existing.changes.is_some() && existing.changes_of == target {
                            s.back();
                        }
                    }
                    let note = match count {
                        1 => "Undid changes in 1 file".to_owned(),
                        n => format!("Undid changes in {n} files"),
                    };
                    s.notify(&note);
                }
                Err(e) => {
                    if let Some(existing) = s.existing_at(nav).filter(|c| c.id == chat) {
                        existing.changes_loading = false;
                    }
                    s.fail("Couldn't undo the changes", e);
                }
            },
        );
    }

    pub fn delete_chat(&mut self) {
        let Some(ChatDialog::Delete { chat, .. }) = self.chat_dialog.take() else {
            return;
        };
        let args = json!({ "chat": chat });
        self.api.call(
            "delete_chat",
            args,
            move |s, result: Result<Value, String>, _| match result {
                Ok(_) => {
                    s.chat_gone(&chat);
                    s.api.peer().update(move |s, _| s.chat_gone(&chat));
                }
                Err(e) => s.fail("Couldn't delete", e),
            },
        );
    }

    fn chat_gone(&mut self, id: &str) {
        if self.shows_chat(id) {
            self.leave_chat();
        }
    }

    fn title_of(&self, id: &str) -> String {
        let listed = self.list.chats.iter().flatten().find(|c| c.id == id);
        let shown = self
            .chat()
            .and_then(|p| p.existing())
            .filter(|c| c.id == id);
        listed
            .or_else(|| shown?.chat.as_ref())
            .map(|c| c.title().to_owned())
            .unwrap_or_default()
    }
}
