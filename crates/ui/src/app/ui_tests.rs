mod chats;
mod composer;
mod markdown;
mod mcp;
mod providers;
mod scrolling;
mod settings;
mod setup;
mod turns;
mod windows;

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use rune::{App, AppSpec, ElementInfo, Env, Runtime, TextEdit};

use super::{ChatPage, Existing, Page, SetupState, State, Target, Window};
use crate::api::{Api, Shared};
use crate::data::{Message, MessageStatus, Part, Role};

fn runtime(width: f32, window: Window) -> (tokio::runtime::Runtime, Runtime<State>) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let path = std::env::temp_dir().join(format!("piron-ui-{}", uuid::Uuid::new_v4()));
    let shared = Shared::start(
        rt.handle().clone(),
        crate::client::Link::nowhere(),
        path.join("ui.json"),
        None,
        false,
    );
    let app = App::new(AppSpec::new(
        "test",
        (width, 620.0),
        || unreachable!(),
        crate::view::view,
    ));
    let api = Api::start(&shared, app.handle(), app.handle());
    let mut prefs = crate::prefs::Prefs::default();
    prefs.onboarding_done = Some(true);
    let state = State::new(
        api,
        window,
        Rc::new(RefCell::new(prefs)),
        Rc::new(Cell::new(None)),
        Rc::new(Cell::new(true)),
        Rc::new(OnceCell::new()),
    );
    let state = State {
        setup: SetupState {
            status: Some(crate::setup::Status::Ready),
            ..SetupState::default()
        },
        ..state
    };
    let text =
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
    let mut runtime = Runtime::with_text(
        state,
        crate::view::view,
        (width, 620.0),
        Env::new(true, 1.0),
        text,
    );
    runtime.poll = Some(State::poll_reveal);
    (rt, runtime)
}

fn settle(runtime: &mut Runtime<State>) {
    for _ in 0..30 {
        runtime.frame(1.0 / 30.0);
    }
}

fn click(runtime: &mut Runtime<State>, element: &ElementInfo) {
    let [x, y, w, h] = element.rect;
    runtime.pointer_down(x + w / 2.0, y + h / 2.0);
    runtime.pointer_up(x + w / 2.0, y + h / 2.0);
    settle(runtime);
}

fn by_key<'a>(elements: &'a [ElementInfo], key: &str) -> Option<&'a ElementInfo> {
    elements.iter().find(|e| e.key.as_deref() == Some(key))
}

fn has_label(elements: &[ElementInfo], label: &str) -> bool {
    elements.iter().any(|e| e.label.as_deref() == Some(label))
}

fn by_text<'a>(elements: &'a [ElementInfo], text: &str) -> Option<&'a ElementInfo> {
    elements.iter().find(|e| e.text.as_deref() == Some(text))
}

fn has_text(elements: &[ElementInfo], text: &str) -> bool {
    by_text(elements, text).is_some()
}

fn click_text(ui: &mut Runtime<State>, text: &str) {
    let elements = ui.elements();
    let el =
        by_text(&elements, text).unwrap_or_else(|| panic!("missing element with text {text:?}"));
    click(ui, el);
}

fn click_key(ui: &mut Runtime<State>, key: &str) {
    let elements = ui.elements();
    let el = by_key(&elements, key).unwrap_or_else(|| panic!("missing element with key {key:?}"));
    click(ui, el);
}

fn click_label(ui: &mut Runtime<State>, label: &str) {
    let el = ui
        .elements()
        .into_iter()
        .find(|e| e.label.as_deref() == Some(label))
        .unwrap_or_else(|| panic!("missing element with label {label:?}"));
    click(ui, &el);
}

fn test_settings() -> crate::data::Settings {
    crate::data::Settings {
        context_window_limit: Some(300_000),
        sidecar_model: None,
        notify: crate::data::Notify::Away,
        dictation: false,
        open_at_login: false,
        expand_tools: true,
        send_behavior: crate::data::SendBehavior::Queue,
        codemode_only: true,
        background_jobs: true,
        second_opinion: false,
        browser_use: false,
        computer_use: false,
        gui_mode: crate::data::GuiMode::Direct,
        gui_model: None,
        gui_thinking: None,
        chat_models: vec![],
    }
}

fn single_message_ui(role: Role, source: &str) -> (tokio::runtime::Runtime, rune::Runtime<State>) {
    message_ui(
        role,
        Part::Text {
            text: source.into(),
        },
    )
}

fn message_ui(role: Role, part: Part) -> (tokio::runtime::Runtime, rune::Runtime<State>) {
    let (rt, mut ui) = runtime(1120.0, Window::Main);
    show_message(&mut ui, role, part, TextEdit::default());
    (rt, ui)
}

fn show_message(ui: &mut Runtime<State>, role: Role, part: Part, composer: TextEdit) {
    let mut chat = Existing::new("test".into(), None);
    chat.page = Some(vec![Message {
        id: "message".into(),
        role,
        created_at: 1_700_000_000_000,
        ended_at: 1_700_000_000_000,
        status: MessageStatus::Complete,
        parts: vec![part],
    }]);
    ui.state.page = Page::Chat(Box::new(ChatPage::new(0, Target::Existing(chat), composer)));
    settle(ui);
}
