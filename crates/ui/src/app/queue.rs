use rune::Tx;
use serde_json::{Value, json};

use super::page::QueueEdit;
use super::{State, Target, Voice};

impl State {
    pub fn edit_queued(&mut self, id: &str, tx: &mut Tx) {
        let Some(page) = self.chat_mut() else { return };
        if let Some(edit) = &page.queue_edit {
            if edit.saving {
                return;
            }
            if edit.id == id {
                tx.focus("composer", false);
                return;
            }
        }
        let Some(message) = page
            .existing()
            .and_then(|chat| chat.queued.iter().find(|m| m.id == id))
        else {
            return;
        };
        let (text, images) = (message.text.clone(), message.images);
        page.cancel_queue_edit();
        page.voice = Voice::Idle;
        let mut field = crate::mentions::composer(text);
        field.focused = true;
        let draft = std::mem::replace(&mut page.composer, field);
        page.queue_edit = Some(QueueEdit {
            id: id.to_owned(),
            draft,
            attached: std::mem::take(&mut page.attached),
            images,
            saving: false,
        });
        tx.focus("composer", false);
    }

    pub fn save_queued(&mut self, _: &mut Tx) {
        let Some(page) = self.chat_mut() else { return };
        let nav = page.nav;
        let Target::Existing(chat) = &page.target else {
            return;
        };
        let Some(edit) = page.queue_edit.as_mut().filter(|edit| !edit.saving) else {
            return;
        };
        let id = edit.id.clone();
        let submitted = crate::mentions::prompt(&page.composer).into_owned();
        edit.saving = true;
        let args = json!({"chat": chat.id, "id": id, "text": submitted.trim()});
        self.api.call(
            "edit_queued_message",
            args,
            move |s, result: Result<Value, String>, _| {
                if let Some(page) = s.page_at(nav)
                    && let Some(edit) = &mut page.queue_edit
                    && edit.id == id
                    && edit.saving
                {
                    edit.saving = false;
                    if result.is_ok() && crate::mentions::prompt(&page.composer) == submitted {
                        page.cancel_queue_edit();
                    }
                }
                if let Err(error) = result {
                    s.fail("Couldn't edit the queued message", error);
                }
            },
        );
    }

    pub fn delete_queued(&mut self, id: &str) {
        self.queued_action(
            id,
            "delete_queued_message",
            "Couldn't remove the queued message",
        );
    }

    pub fn steer_queued(&mut self, id: &str) {
        self.queued_action(
            id,
            "steer_queued_message",
            "Couldn't steer the queued message",
        );
    }

    fn queued_action(&mut self, id: &str, tool: &'static str, failed: &'static str) {
        let Some(page) = self.chat() else { return };
        let nav = page.nav;
        let Some(chat) = page.existing() else { return };
        let id = id.to_owned();
        self.api.call(
            tool,
            json!({"chat": chat.id, "id": id}),
            move |s, result: Result<Value, String>, _| {
                if result.is_ok()
                    && let Some(page) = s.page_at(nav)
                    && page.queue_edit.as_ref().is_some_and(|edit| edit.id == id)
                {
                    page.cancel_queue_edit();
                }
                if let Err(error) = result {
                    s.fail(failed, error);
                }
            },
        );
    }

    pub fn resume_queue(&mut self) {
        let Some(chat) = self.chat().and_then(|page| page.existing()) else {
            return;
        };
        self.api.call(
            "resume_queue",
            json!({"chat": chat.id}),
            |s, result: Result<Value, String>, _| {
                if let Err(error) = result {
                    s.fail("Couldn't send the queued message", error);
                }
            },
        );
    }

    pub fn cancel_queue_edit(&mut self) {
        if let Some(page) = self.chat_mut() {
            page.cancel_queue_edit();
        }
    }
}
