use rune::TextEdit;
use serde_json::{Value, json};

use super::{AddPackage, State};
use crate::data::{Instructions, Resource, ResourceKind};

impl State {
    pub fn toggle_resource(&mut self, kind: ResourceKind, path: &str) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        let Some(Ok(list)) = page.resources.as_mut() else {
            return;
        };
        let Some(item) = list.iter_mut().find(|r| r.kind == kind && r.path == path) else {
            return;
        };
        if page.resource_saving {
            return;
        }
        item.enabled = !item.enabled;
        let args = json!({"kind": kind, "path": path, "enabled": item.enabled});
        page.resource_saving = true;
        self.resources_call("set_resource", args);
    }

    pub(super) fn resources_call(&mut self, tool: &'static str, args: Value) {
        self.api.call(
            tool,
            args,
            move |s, result: Result<Vec<Resource>, String>, _| {
                if tool == "set_resource"
                    && let Err(e) = result
                {
                    s.fail("Couldn't change pi's settings", e);
                    return s.resources_call("list_resources", json!({}));
                }
                let changed = tool == "set_resource" && result.is_ok();
                if let Some(page) = s.settings_page_mut() {
                    page.resources = Some(result);
                    page.resource_saving = false;
                }
                if changed {
                    s.load_tools();
                }
            },
        );
    }

    pub fn open_add_package(&mut self, kind: ResourceKind) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        if page.resource_saving {
            return;
        }
        let mut source = TextEdit::default();
        source.focused = true;
        page.add_package = Some(AddPackage {
            kind,
            source,
            error: None,
            installing: false,
        });
    }

    pub fn close_add_package(&mut self) {
        if let Some(page) = self.settings_page_mut()
            && !page
                .add_package
                .as_ref()
                .is_some_and(|form| form.installing)
        {
            page.add_package = None;
        }
    }

    pub fn install_package(&mut self) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        let Some(form) = page.add_package.as_mut() else {
            return;
        };
        let source = form.source.text.trim().to_owned();
        if page.resource_saving || source.is_empty() {
            return;
        }
        form.error = None;
        form.installing = true;
        page.resource_saving = true;
        self.api.call(
            "install_package",
            json!({ "source": source }),
            |s, result: Result<Vec<Resource>, String>, _| {
                let Some(page) = s.settings_page_mut() else {
                    return;
                };
                page.resource_saving = false;
                match (result, page.add_package.as_mut()) {
                    (Ok(list), form) => {
                        // pi can normalize the entered URL, so select the source it added.
                        if let Some(form) = form
                            && let Some(Ok(before)) = &page.resources
                            && let Some(added) = list.iter().find(|r| {
                                r.kind == form.kind
                                    && r.package
                                    && !before
                                        .iter()
                                        .any(|old| old.kind == r.kind && old.group == r.group)
                            })
                        {
                            page.selected_sources.insert(form.kind, added.group.clone());
                        }
                        page.resources = Some(Ok(list));
                        page.add_package = None;
                        s.load_tools();
                    }
                    (Err(why), Some(form)) => {
                        form.installing = false;
                        form.error = Some(why);
                    }
                    (Err(why), None) => s.fail("Couldn't install the package", why),
                }
            },
        );
    }

    pub fn remove_package(&mut self, source: &str) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        if page.resource_saving {
            return;
        }
        page.resource_saving = true;
        page.removing = Some(source.to_owned());
        self.api.call(
            "remove_package",
            json!({ "source": source }),
            |s, result: Result<Vec<Resource>, String>, _| {
                let Some(page) = s.settings_page_mut() else {
                    return;
                };
                page.resource_saving = false;
                page.removing = None;
                match result {
                    Ok(list) => {
                        page.resources = Some(Ok(list));
                        s.load_tools();
                    }
                    Err(why) => s.fail("Couldn't remove the package", why),
                }
            },
        );
    }

    pub fn load_instructions(&mut self) {
        self.instructions_call("get_instructions", json!({}));
    }

    pub fn save_instructions(&mut self) {
        let Some(editor) = self.settings_page().map(|p| &p.instructions) else {
            return;
        };
        let Some(saved) = editor.saved().filter(|_| editor.changed()) else {
            return;
        };
        let args = json!({"content": editor.text.text, "expected": saved.content});
        self.instructions_call("save_instructions", args);
    }

    pub fn use_instructions(&mut self, agent: &str) {
        self.instructions_call("link_instructions", json!({ "agent": agent }));
    }

    fn instructions_call(&mut self, tool: &'static str, args: Value) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        if page.instructions.busy {
            return;
        }
        page.instructions.busy = true;
        self.api.call(
            tool,
            args,
            move |s, result: Result<Instructions, String>, _| {
                let Some(page) = s.settings_page_mut() else {
                    return;
                };
                let editor = &mut page.instructions;
                editor.busy = false;
                editor.error = None;
                match result {
                    // The text stays as it is, so the caret doesn't move while the user types.
                    Ok(saved) if tool == "save_instructions" => editor.loaded = Some(Ok(saved)),
                    Ok(loaded) => {
                        editor.text = TextEdit::new(loaded.content.clone().unwrap_or_default());
                        editor.loaded = Some(Ok(loaded));
                    }
                    Err(why) if tool == "get_instructions" => editor.loaded = Some(Err(why)),
                    Err(why) => editor.error = Some(why),
                }
            },
        );
    }
}
