use std::borrow::Cow;
use std::rc::Rc;

use rune::{El, Key, KeyEvent, TextEdit, Tx, col, icon, row, text};
use rune_kit::{Kit, Placement, Popover, TextInput};

use super::icons;
use super::widgets::tile;
use crate::app::{ChatPage, Draft, State};
use crate::data::Project;

const NEW: &str = "new-project";
const NONE: &str = "no-project";

pub fn picker(page: &ChatPage, k: &Kit, layer: &mut Vec<El>) -> El {
    let Some(draft) = page.draft() else {
        return rune::el();
    };
    let selected = draft
        .projects
        .iter()
        .find(|p| Some(&p.id) == draft.project.as_ref());
    let open = draft.project_menu.open;
    let trigger = row()
        .gap(8.0)
        .h(34.0)
        .px(12.0)
        .radius(10.0)
        .center_y()
        .max_w(280.0)
        .fill(if open {
            k.c.pressed
        } else {
            k.c.text_base.alpha(0.04)
        })
        .border(
            1.0,
            if open {
                k.c.border_muted
            } else {
                k.c.border_weak
            },
        )
        .hover(k.c.hover)
        .press(k.c.pressed)
        .focus_ring(2.0, 1.0, k.c.border_focus)
        .child(tile(selected, 16.0))
        .child(
            text(selected.map_or("No project", |p| p.name.as_str()))
                .font(k.ty.ui)
                .color(if selected.is_some() {
                    k.c.text_base
                } else {
                    k.c.text_muted
                })
                .group_color(k.c.text_base)
                .truncate(),
        )
        .child(
            icon(k.glyph.chevron_down, 11.0)
                .color(k.c.icon_muted)
                .group_color(k.c.text_base),
        )
        .hover_group()
        .key("project-chip")
        .label("Project")
        .on_press(|s: &mut State| {
            if let Some(draft) = s.chat_mut().and_then(|p| p.draft_mut()) {
                let menu = &mut draft.project_menu;
                menu.open = !menu.open;
                menu.search.clear();
                menu.search.focused = menu.open;
                menu.active = 0;
            }
        });
    let popover = Popover::new("project-picker")
        .trigger(trigger)
        .label("Project")
        .placement(Placement::Bottom)
        .padding(0.0)
        .open(draft.project_menu.open)
        .on_close(close);
    if !draft.project_menu.open {
        return popover.build(k, layer);
    }
    let projects: Rc<Vec<Project>> = Rc::new(matching(draft).into_iter().cloned().collect());
    let count = projects.len();
    let active = draft.project_menu.active.min(count + 1);
    let current_project = draft.project.clone();
    let search = TextInput::new(&draft.project_menu.search)
        .plain()
        .leading_icon(k.glyph.search)
        .width(None)
        .height(36.0)
        .placeholder("Search projects")
        .label("Search projects")
        .on_edit(search_field)
        .on_change(|s: &mut State, _| {
            if let Some(draft) = s.chat_mut().and_then(|p| p.draft_mut()) {
                draft.project_menu.active = 0;
            }
        })
        .on_key(keys)
        .build(k)
        .key("project-search");
    let list = if count == 0 {
        col().w_full().px(8.0).py(10.0).child(
            text("No matching projects")
                .font(k.ty.ui)
                .color(k.c.text_muted),
        )
    } else {
        let projects_key = projects.clone();
        let projects_row = projects.clone();
        let kit = k.clone();
        col()
            .key("project-viewport")
            .w_full()
            .h((count as f32 * 30.0).min(224.0))
            .min_h(30.0)
            .shrink()
            .role("listbox")
            .label("Projects")
            .scroll(rune::ScrollSpec::default())
            .child(
                col()
                    .w_full()
                    .growth(rune::GrowthSpec::default())
                    .virtual_rows::<State>(
                        count,
                        30.0,
                        move |_, i| {
                            Cow::Owned(format!("project-options-option-{}", projects_key[i].id))
                        },
                        move |_, i| {
                            let p = &projects_row[i];
                            let id = p.id.clone();
                            kit.interactive(
                                row()
                                    .w_full()
                                    .h(30.0)
                                    .px(8.0)
                                    .gap(8.0)
                                    .center_y()
                                    .radius(6.0)
                                    .fill(if active == i {
                                        kit.c.hover
                                    } else {
                                        rune::Color::TRANSPARENT
                                    })
                                    .child(icon(&icons::FOLDER, 16.0).color(kit.c.icon_muted))
                                    .child(
                                        text(&p.name)
                                            .font(kit.ty.ui)
                                            .color(kit.c.text_base)
                                            .grow(1.0)
                                            .min_w(0.0)
                                            .truncate(),
                                    )
                                    .child(
                                        icon(&icons::CHECK, 13.0).color(kit.c.icon_base).opacity(
                                            if Some(&p.id) == current_project.as_ref() {
                                                1.0
                                            } else {
                                                0.0
                                            },
                                        ),
                                    ),
                            )
                            .key(format!("project-options-option-{}", p.id))
                            .role("option")
                            .label(&p.name)
                            .focus_selected(active == i)
                            .position_in_set(i + 1, count)
                            .on_hover(move |s: &mut State| {
                                if let Some(draft) = s.chat_mut().and_then(|p| p.draft_mut()) {
                                    draft.project_menu.active = i;
                                }
                            })
                            .on_press(move |s: &mut State| s.pick_project(Some(id.clone())))
                        },
                    ),
            )
    }
    .preserve_focus_on_press(true);
    let body = col()
        .w(300.0)
        .shrink()
        .min_h(0.0)
        .child(row().w_full().px(6.0).child(search))
        .child(divider(k))
        .child(col().w_full().padding(4.0).shrink().min_h(0.0).child(list))
        .child(divider(k))
        .child(
            col()
                .w_full()
                .padding(4.0)
                .gap(2.0)
                .child(action(
                    k,
                    NEW,
                    "Open folder…",
                    &icons::FOLDER_OPEN,
                    active == projects.len(),
                ))
                .child(action(
                    k,
                    NONE,
                    "Don't work in a project",
                    &icons::CLOSE,
                    active == projects.len() + 1,
                )),
        );
    popover.child(body).build(k, layer)
}

fn matching(draft: &Draft) -> Vec<&Project> {
    let query = draft.project_menu.search.text.trim().to_lowercase();
    draft
        .projects
        .iter()
        .filter(|p| {
            p.name.to_lowercase().contains(&query) || p.path.to_lowercase().contains(&query)
        })
        .collect()
}

fn divider(k: &Kit) -> El {
    rune::el()
        .w_full()
        .h(1.0)
        .fill(k.c.border_weak)
        .a11y_hidden()
}

fn action(
    k: &Kit,
    id: &'static str,
    label: &'static str,
    glyph: &'static rune::Icon,
    active: bool,
) -> El {
    k.interactive(
        row()
            .w_full()
            .gap(8.0)
            .px(8.0)
            .py(7.0)
            .radius(6.0)
            .center_y()
            .fill(if active {
                k.c.text_base.alpha(0.08)
            } else {
                rune::Color::TRANSPARENT
            })
            .child(icon(glyph, 16.0).color(k.c.icon_muted))
            .child(text(label).font(k.ty.ui).color(k.c.text_base)),
    )
    .key(id)
    .label(label)
    .on_press(move |s: &mut State, tx: &mut Tx| choose(s, id, tx))
}

fn search_field(s: &mut State) -> &mut TextEdit {
    &mut s
        .chat_mut()
        .expect("the project search is on a chat")
        .draft_mut()
        .expect("only drafts choose projects")
        .project_menu
        .search
}

fn close(s: &mut State) {
    if let Some(draft) = s.chat_mut().and_then(|p| p.draft_mut()) {
        draft.project_menu.open = false;
        draft.project_menu.search.focused = false;
    }
}

fn choose(s: &mut State, id: &str, tx: &mut Tx) {
    match id {
        NEW => s.new_project(tx),
        NONE => s.pick_project(None),
        id => s.pick_project(Some(id.to_owned())),
    }
}

fn keys(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    match event.key {
        Key::Escape => {
            if s.chat().and_then(|p| p.draft()).is_none() {
                return false;
            }
            close(s);
        }
        Key::Down | Key::Up => {
            let Some(draft) = s.chat_mut().and_then(|p| p.draft_mut()) else {
                return false;
            };
            let matches = matching(draft);
            let count = matches.len() + 2;
            let active = draft.project_menu.active.min(count - 1);
            let next = if event.key == Key::Down {
                (active + 1) % count
            } else {
                (active + count - 1) % count
            };
            let target = matches
                .get(next)
                .map(|p| p.id.as_str())
                .unwrap_or(if next == matches.len() { NEW } else { NONE });
            tx.scroll_into_view(format!("project-options-option-{target}"));
            draft.project_menu.active = next;
        }
        Key::Enter if !event.mods.shift => {
            let Some(draft) = s.chat().and_then(|p| p.draft()) else {
                return false;
            };
            let matches = matching(draft);
            let active = draft.project_menu.active.min(matches.len() + 1);
            let chosen = matches
                .get(active)
                .map(|p| p.id.clone())
                .unwrap_or_else(|| if active == matches.len() { NEW } else { NONE }.to_owned());
            choose(s, &chosen, tx);
        }
        _ => return false,
    }
    true
}
