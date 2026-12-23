use rune::Runtime;

use super::{by_key, runtime, settle};
use crate::app::{State, Window};

fn list_chats(ui: &mut Runtime<State>, chats: &[(&str, &str)]) {
    let chats = chats
        .iter()
        .map(|(id, cwd)| {
            let name = cwd.rsplit('/').next();
            serde_json::from_value(serde_json::json!({
                "id": id, "title": id, "status": "idle", "createdAt": "2026-01-01T00:00:00Z",
                "cwd": cwd, "project": {"id": cwd, "name": name, "path": cwd},
            }))
            .unwrap()
        })
        .collect();
    ui.state.list.chats = Some(chats);
    settle(ui);
}

fn center(ui: &Runtime<State>, key: &str) -> (f32, f32) {
    let elements = ui.elements();
    let [x, y, w, h] = by_key(&elements, key).unwrap().rect;
    (x + w / 2.0, y + h / 2.0)
}

#[test]
fn a_dragged_chat_can_drop_anywhere_in_another_project() {
    for (width, window) in [(1120.0, Window::Main), (420.0, Window::Quick)] {
        let (_rt, mut ui) = runtime(width, window);
        list_chats(
            &mut ui,
            &[("a", "/work/api"), ("b", "/work/app"), ("c", "/work/app")],
        );
        let (x, y) = center(&ui, "chat-a");
        ui.pointer_move(x, y);
        ui.pointer_down(x, y);
        settle(&mut ui);

        // Every point counts: the header, the chats and the gaps between them.
        let elements = ui.elements();
        let [_, top, _, height] = by_key(&elements, "project-/work/app").unwrap().rect;
        let mut at = top + 0.5;
        while at < top + height {
            ui.pointer_move(x, at);
            ui.frame(1.0 / 60.0);
            ui.frame(1.0 / 60.0);
            assert_eq!(
                ui.state.list.drop_project.as_deref(),
                Some("/work/app"),
                "{} of {height}",
                at - top
            );
            at += 1.0;
        }

        ui.pointer_move(x, y);
        settle(&mut ui);
        assert_eq!(ui.state.list.drop_project, None, "its own project");
        ui.pointer_up(x, y);
        settle(&mut ui);
        assert_eq!(ui.state.list.drag_chat, None);
    }
}

#[test]
fn the_chat_menu_moves_to_the_other_projects() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    list_chats(
        &mut ui,
        &[
            ("a", "/work/api"),
            ("b", "/work/app"),
            ("c", "/other/app"),
            ("d", "/work/site"),
        ],
    );
    let (x, y) = center(&ui, "chat-a");
    ui.secondary_down(x, y);
    ui.secondary_up(x, y);
    settle(&mut ui);

    let menu = ui.popup_menu().unwrap();
    let title = |project: &str| {
        menu.find(&format!("move-to:{project}"))
            .map(|item| item.title().to_owned())
    };
    assert_eq!(title("/work/api"), None);
    assert_eq!(title("/work/site").as_deref(), Some("site"));
    assert_eq!(title("/work/app").as_deref(), Some("app (/work/app)"));
    assert_eq!(title("/other/app").as_deref(), Some("app (/other/app)"));
    ui.resolve_popup(Some("move-to:/work/site")).unwrap();
}
