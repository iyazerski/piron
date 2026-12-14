use std::borrow::Cow;
use std::rc::Rc;

use rune::{El, Key, KeyEvent, TextEdit, Tx, col, icon, row, text};
use rune_kit::{Kit, Placement, Popover, TextInput};

use super::icons;
use super::widgets::tile;
use crate::app::{ChatPage, Draft, State};
use crate::data::Project;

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
        .gap(5.0)
        .h(34.0)
        .px(8.0)
        .radius(10.0)
        .center_y()
        .max_w(280.0)
        .shrink()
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
        .open(open)
        .on_close(close);
    if !open {
        return popover.build(k, layer);
    }
    let projects: Vec<_> = matching(draft)
        .map(|p| (p.id.clone(), p.name.clone()))
        .collect();
    let count = projects.len();
    let active = draft.project_menu.active.min(count + 1);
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
        let projects = Rc::new(projects);
        let projects_key = projects.clone();
        let current_project = draft.project.clone();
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
                        move |_, i| Cow::Owned(option_key(&projects_key[i].0)),
                        move |_, i| {
                            let (id, name) = &projects[i];
                            let id = id.clone();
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
                                        text(name)
                                            .font(kit.ty.ui)
                                            .color(kit.c.text_base)
                                            .grow(1.0)
                                            .min_w(0.0)
                                            .truncate(),
                                    )
                                    .child(
                                        icon(&icons::CHECK, 13.0).color(kit.c.icon_base).opacity(
                                            if Some(&id) == current_project.as_ref() {
                                                1.0
                                            } else {
                                                0.0
                                            },
                                        ),
                                    ),
                            )
                            .key(option_key(&id))
                            .role("option")
                            .label(name)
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
                    "new-project",
                    "Open folder…",
                    &icons::FOLDER_OPEN,
                    active == count,
                    State::new_project,
                ))
                .child(action(
                    k,
                    "no-project",
                    "Don't work in a project",
                    &icons::CLOSE,
                    active == count + 1,
                    |s, _| s.pick_project(None),
                )),
        );
    popover.child(body).build(k, layer)
}

fn option_key(id: &str) -> String {
    format!("project-options-option-{id}")
}

fn matching(draft: &Draft) -> impl Iterator<Item = &Project> {
    let query = draft.project_menu.search.text.trim().to_lowercase();
    draft.projects.iter().filter(move |p| {
        query.is_empty()
            || p.name.to_lowercase().contains(&query)
            || p.path.to_lowercase().contains(&query)
    })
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
    on_press: fn(&mut State, &mut Tx),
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
    .on_press(on_press)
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

fn keys(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(draft) = s.chat_mut().and_then(|p| p.draft_mut()) else {
        return false;
    };
    match event.key {
        Key::Escape => close(s),
        Key::Down | Key::Up => {
            let matches: Vec<_> = matching(draft).collect();
            let count = matches.len() + 2;
            let active = draft.project_menu.active.min(count - 1);
            let next = if event.key == Key::Down {
                (active + 1) % count
            } else {
                (active + count - 1) % count
            };
            if let Some(project) = matches.get(next) {
                tx.scroll_into_view(option_key(&project.id));
            }
            draft.project_menu.active = next;
        }
        Key::Enter if !event.mods.shift => {
            let matches: Vec<_> = matching(draft).collect();
            let active = draft.project_menu.active;
            if let Some(project) = matches.get(active) {
                let id = project.id.clone();
                s.pick_project(Some(id));
            } else if active == matches.len() {
                s.new_project(tx);
            } else {
                s.pick_project(None);
            }
        }
        _ => return false,
    }
    true
}
