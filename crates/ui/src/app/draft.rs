use std::path::PathBuf;

use super::{MessageDraft, Page, Pending, State, Target, Top};
use crate::data::{ComposerInfo, Created, Model, Models, Project, Projects};
use crate::labels::short_model;
use crate::prefs::{NewChat, ProjectPick};
use rune::{FileDialogOptions, Image, TextEdit, Tx};
use serde_json::{Value, json};

pub struct Draft {
    pub projects: Vec<Project>,
    pub project: Option<String>,
    pub model: Option<String>,
    pub reasoning: Option<String>,
    pub load: Load,
    pub creating: bool,
    pub project_menu: ProjectMenu,
    use_recent_project: bool,
}

#[derive(Default)]
pub struct ProjectMenu {
    pub open: bool,
    pub search: TextEdit,
    pub active: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Load {
    Loading,
    Ready,
    Failed,
}

#[derive(Clone, Copy, Default)]
pub struct Config<'a> {
    pub model: Option<&'a str>,
    pub reasoning: Option<&'a str>,
}

pub enum Pick {
    Model(String),
    Reasoning(String),
}

#[derive(Default)]
pub enum Catalog {
    #[default]
    Unloaded,
    Loading {
        stale: bool,
    },
    Ready(Models),
    Failed(String),
}

impl Draft {
    pub fn selected_project(&self) -> Option<&Project> {
        let id = self.project.as_ref()?;
        self.projects.iter().find(|p| &p.id == id)
    }

    pub(super) fn new(saved: NewChat) -> Self {
        let NewChat {
            project,
            model,
            reasoning,
        } = saved;
        Self {
            projects: Vec::new(),
            project_menu: ProjectMenu::default(),
            use_recent_project: project == ProjectPick::Recent,
            project: match project {
                ProjectPick::Project(id) => Some(id),
                ProjectPick::Recent | ProjectPick::NoProject => None,
            },
            model,
            reasoning,
            load: Load::Loading,
            creating: false,
        }
    }
}

impl Catalog {
    pub fn ready(&self) -> Option<&[Model]> {
        match self {
            Self::Ready(got) => Some(&got.models),
            Self::Unloaded | Self::Loading { .. } | Self::Failed(_) => None,
        }
    }

    pub fn label<'a>(&'a self, id: &'a str) -> &'a str {
        self.ready()
            .and_then(|models| models.iter().find(|m| m.id == id))
            .and_then(|m| m.label.as_deref())
            .unwrap_or_else(|| short_model(id))
    }

    pub fn default_model(&self) -> Option<&str> {
        match self {
            Self::Ready(got) => got.default.as_deref(),
            Self::Unloaded | Self::Loading { .. } | Self::Failed(_) => None,
        }
    }
}

impl State {
    pub(super) fn load_draft(&mut self) {
        let Some(page) = self.chat_mut() else { return };
        let nav = page.nav;
        if let Some(draft) = page.draft_mut() {
            draft.load = Load::Loading;
        }
        self.load_catalog();
        self.fit_draft();
        self.api.call(
            "list_projects",
            json!({}),
            move |s, result: Result<Projects, String>, _| {
                let recent = s
                    .list
                    .chats
                    .as_ref()
                    .and_then(|c| c.first()?.project.as_ref())
                    .map(|p| p.id.clone());
                let Some(draft) = s.page_at(nav).and_then(|p| p.draft_mut()) else {
                    return;
                };
                match result {
                    Ok(mut got) => {
                        if let Some(selected) = draft.selected_project()
                            && !got.projects.iter().any(|p| p.id == selected.id)
                        {
                            got.projects.push(selected.clone());
                        }
                        got.projects.sort_by(|a, b| a.name.cmp(&b.name));
                        draft.projects = got.projects;
                        if draft.use_recent_project {
                            draft.project = recent;
                        }
                        if draft.selected_project().is_none() {
                            draft.project = None;
                        }
                        draft.load = Load::Ready;
                        s.load_info();
                        s.reload_completions();
                    }
                    Err(e) => {
                        draft.load = Load::Failed;
                        s.fail("Couldn't load the projects", e);
                    }
                }
            },
        );
    }

    pub(super) fn create(
        &mut self,
        text: String,
        images: Option<Value>,
        thumbs: Vec<Option<Image>>,
    ) {
        let Some(page) = self.chat_mut() else { return };
        let nav = page.nav;
        let Some(draft) = page.draft_mut() else {
            return;
        };
        draft.creating = true;
        // Create the chat first so the UI switches to the chat view as soon as the session
        // exists instead of staying frozen on the draft while sending snapshots the repo.
        let mut args = json!({});
        for (key, value) in [
            ("project", &draft.project),
            ("model", &draft.model),
            ("reasoning", &draft.reasoning),
        ] {
            if let Some(value) = value {
                args[key] = json!(value);
            }
        }
        let pick = NewChat {
            project: ProjectPick::from(draft.project.clone()),
            model: draft.model.clone(),
            reasoning: draft.reasoning.clone(),
        };
        let submitted_ids = page.attached.iter().map(|a| a.id).collect();
        let pending = Pending {
            text,
            images: thumbs,
            at: chrono::Utc::now().timestamp_millis(),
        };
        self.api.call(
            "create_chat",
            args,
            move |s, result: Result<Created, String>, _| {
                let made = match result {
                    Ok(made) => made,
                    Err(e) => {
                        if let Some(draft) = s.page_at(nav).and_then(|p| p.draft_mut()) {
                            draft.creating = false;
                        }
                        s.fail("Couldn't start the chat", e);
                        return;
                    }
                };
                s.prefs.borrow_mut().new_chat = pick;
                s.save_prefs();
                s.chat_created(nav, made, pending, images, submitted_ids);
            },
        );
    }

    pub(super) fn chat_created(
        &mut self,
        nav: u64,
        made: Created,
        pending: Pending,
        images: Option<Value>,
        submitted_ids: Vec<u64>,
    ) {
        // The composer stays editable while the engine starts the session.
        let unchanged = |draft: &MessageDraft| {
            draft.text.trim() == pending.text
                && draft.attached.iter().map(|a| a.id).eq(submitted_ids)
        };
        let at = pending.at;
        let Some(page) = self.page_at(nav) else {
            if let Some(why) = made.send_error {
                self.fail("Chat started, but the message wasn't sent", why);
                return;
            }
            if self.drafts.get("new").is_some_and(unchanged) {
                self.drafts.remove("new");
            }
            let text = pending.text;
            self.send_to_chat(
                made.chat_id,
                None,
                text.clone(),
                text,
                images,
                Vec::new(),
                Vec::new(),
                at,
            );
            return;
        };
        let left = MessageDraft {
            text: crate::mentions::into_prompt(std::mem::take(&mut page.composer)),
            attached: std::mem::take(&mut page.attached),
            review_comments: std::mem::take(&mut page.review_comments),
        };
        let attached = if made.send_error.is_some() || !unchanged(&left) {
            self.drafts.insert(made.chat_id.clone(), left);
            Vec::new()
        } else {
            left.attached
        };
        self.open_chat(made.chat_id.clone());
        if let Some(why) = made.send_error {
            self.fail("Chat started, but the message wasn't sent", why);
            return;
        }
        let text = pending.text.clone();
        let chat_nav = self.chat().map(|p| p.nav);
        if let Some(chat) = self.chat_mut().and_then(|p| p.existing_mut()) {
            chat.page = Some(Vec::new());
            chat.top = Some(Top::new(at));
            chat.pending.push(pending);
        }
        self.sync_tick();
        self.send_to_chat(
            made.chat_id,
            chat_nav,
            text.clone(),
            text,
            images,
            attached,
            Vec::new(),
            at,
        );
    }

    pub(super) fn refresh_catalog(&mut self) {
        if let Catalog::Loading { stale } = &mut self.catalog {
            *stale = true;
            return;
        }
        self.catalog = Catalog::Unloaded;
        self.load_catalog();
    }

    pub fn load_catalog(&mut self) {
        if matches!(self.catalog, Catalog::Loading { .. } | Catalog::Ready(_)) {
            return;
        }
        self.catalog = Catalog::Loading { stale: false };
        self.api.call(
            "list_models",
            json!({}),
            |s, result: Result<Models, String>, _| {
                let stale = matches!(s.catalog, Catalog::Loading { stale: true });
                s.catalog = match result {
                    Ok(got) => Catalog::Ready(got),
                    Err(e) => {
                        eprintln!("loading the models: {e}");
                        Catalog::Failed(e)
                    }
                };
                s.fit_draft();
                s.load_info();
                if stale {
                    s.refresh_catalog();
                }
            },
        );
    }

    pub fn config(&self) -> Config<'_> {
        let Some(page) = self.chat() else {
            return Config::default();
        };
        let chat = match &page.target {
            Target::New(d) => {
                return Config {
                    model: d.model.as_deref(),
                    reasoning: d.reasoning.as_deref(),
                };
            }
            Target::Existing(chat) => chat.chat.as_ref(),
        };
        match &page.info {
            Some(info) => Config {
                model: info.model.as_deref(),
                reasoning: info.reasoning.as_deref(),
            },
            None => Config {
                model: chat.and_then(|c| c.model.as_deref()),
                reasoning: chat.and_then(|c| c.reasoning.as_deref()),
            },
        }
    }

    pub fn pick(&mut self, pick: Pick) {
        let Some(page) = self.chat_mut() else { return };
        let nav = page.nav;
        let id = match &mut page.target {
            Target::New(draft) => {
                match pick {
                    Pick::Model(model) => draft.model = Some(model),
                    Pick::Reasoning(level) => draft.reasoning = Some(level),
                }
                return self.fit_draft();
            }
            Target::Existing(chat) => &chat.id,
        };
        page.info_req += 1;
        let req = page.info_req;
        let previous = page
            .info
            .as_ref()
            .map(|i| (i.model.clone(), i.reasoning.clone()));
        if let Some(info) = page.info.as_mut() {
            match &pick {
                Pick::Model(model) => info.model = Some(model.clone()),
                Pick::Reasoning(level) => info.reasoning = Some(level.clone()),
            }
        }
        let args = match pick {
            Pick::Model(model) => json!({ "chat": id, "model": model, "reasoning": null }),
            Pick::Reasoning(level) => json!({ "chat": id, "model": null, "reasoning": level }),
        };
        self.api.call(
            "set_chat_model",
            args,
            move |s, result: Result<ComposerInfo, String>, _| match result {
                Ok(saved) => {
                    {
                        let mut prefs = s.prefs.borrow_mut();
                        prefs.new_chat.model = saved.model.clone();
                        prefs.new_chat.reasoning = saved.reasoning.clone();
                    }
                    s.save_prefs();
                    let Some(page) = s.page_at(nav) else { return };
                    if let Some(chat) = page.existing_mut() {
                        chat.invalidate_details();
                    }
                    if page.info_req == req
                        && let Some(info) = page.info.as_mut()
                    {
                        info.model = saved.model;
                        info.reasoning = saved.reasoning;
                        info.context_usage = saved.context_usage;
                    } else {
                        s.load_info();
                    }
                    s.load_details();
                }
                Err(e) => {
                    if let Some((model, reasoning)) = previous
                        && let Some(info) = s
                            .page_at(nav)
                            .filter(|p| p.info_req == req)
                            .and_then(|p| p.info.as_mut())
                    {
                        info.model = model;
                        info.reasoning = reasoning;
                    }
                    s.fail("Couldn't change the model", e);
                }
            },
        );
    }

    fn fit_draft(&mut self) {
        let Page::Chat(page) = &mut self.page else {
            return;
        };
        let Some(draft) = page.draft_mut() else {
            return;
        };
        let Catalog::Ready(models) = &self.catalog else {
            return;
        };
        (draft.model, draft.reasoning) =
            models.fitted(draft.model.as_deref(), draft.reasoning.as_deref());
    }

    pub fn new_project(&mut self, tx: &mut Tx) {
        let Some(page) = self.chat_mut() else { return };
        let nav = page.nav;
        let Some(draft) = page.draft_mut() else {
            return;
        };
        draft.project_menu.open = false;
        draft.project_menu.search.focused = false;
        let options = FileDialogOptions {
            title: "Choose project folder".into(),
            // On Windows the project is a path inside WSL, which the dialog can't start in.
            directory: draft
                .project
                .as_ref()
                .filter(|_| cfg!(not(windows)))
                .map(PathBuf::from),
            ..Default::default()
        };
        tx.open_folder(options, move |s: &mut State, result, _| {
            if s.page_at(nav).and_then(|p| p.draft_mut()).is_none() {
                return;
            }
            match result {
                #[cfg(not(windows))]
                Ok(Some(path)) => s.add_project(path),
                #[cfg(windows)]
                Ok(Some(path)) => s.api.run(
                    move |_| async move { crate::paths::to_wsl(&path).await },
                    move |s, path, _| {
                        if s.page_at(nav).and_then(|p| p.draft_mut()).is_none() {
                            return;
                        }
                        match path {
                            Ok(path) => s.add_project(PathBuf::from(path)),
                            Err(e) => s.fail("Couldn't use the folder", e),
                        }
                    },
                ),
                Ok(None) => {}
                Err(error) => s.fail("Couldn't choose the project", error.to_string()),
            }
        });
    }

    pub fn add_project(&mut self, path: PathBuf) {
        let Some(draft) = self.chat_mut().and_then(|page| page.draft_mut()) else {
            return;
        };
        let id = path.to_string_lossy().into_owned();
        if !draft.projects.iter().any(|p| p.id == id) {
            let name = path
                .file_name()
                .map_or_else(|| id.clone(), |name| name.to_string_lossy().into_owned());
            draft.projects.push(Project {
                id: id.clone(),
                path: id.clone(),
                name,
            });
            draft.projects.sort_by(|a, b| a.name.cmp(&b.name));
        }
        self.pick_project(Some(id));
    }

    pub fn pick_project(&mut self, project: Option<String>) {
        let Some(page) = self.chat_mut() else { return };
        let Some(draft) = page.draft_mut() else {
            return;
        };
        draft.project_menu.open = false;
        draft.project_menu.search.focused = false;
        draft.use_recent_project = false;
        if draft.project == project {
            return;
        }
        draft.project = project;
        page.info = None;
        self.load_info();
        self.reload_completions();
    }
}
