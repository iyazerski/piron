mod disclosure;
mod messages;
mod tools;
mod transcript;

use rune::{Cx, El, ScrollSpec, TextStyle, Transition, Tx, col, icon, row, text};
use rune_kit::{
    Button, ButtonVariant, IconButton, IconButtonVariant, Kit, Menu, MenuItem, Placement,
};

use super::widgets::{engine_note, head, head_titles, hide_button};
use super::{icons, widgets};
use crate::app::{ChatPage, Draft, Overlay, ProjectApp, State, Target, Window};
use crate::data::Part;
use crate::labels;
use disclosure::{Fate, error_row};
use transcript::transcript;

const READING_WIDTH: f32 = 780.0;

pub fn view(s: &State, page: &ChatPage, k: &Kit, cx: &Cx<State>, layer: &mut Vec<El>) -> El {
    if let Some(chat) = page.existing()
        && let Some(changes) = &chat.changes
    {
        let width = match s.window {
            Window::Main => cx.window_width() - s.sidebar.shown_width(),
            Window::Quick => cx.window_width(),
        };
        return widgets::page(
            super::changes::page(s, chat, changes, k, width),
            "changes-page",
        );
    }
    if s.window == Window::Main {
        return widgets::page(body(s, page, k, layer), page_key(page));
    }
    if let Some(chat) = page.existing().filter(|chat| chat.details_open) {
        return widgets::page(super::details::page(chat, k), "details-page");
    }
    let chat = col()
        .w_full()
        .h_full()
        .child(header(s, page, k, layer))
        .child(body(s, page, k, layer));
    widgets::page(chat, page_key(page))
}

fn page_key(page: &ChatPage) -> String {
    match &page.target {
        Target::New(_) => "new-chat-page".to_owned(),
        Target::Existing(chat) => format!("chat-{}-page", chat.id),
    }
}

fn body(s: &State, page: &ChatPage, k: &Kit, layer: &mut Vec<El>) -> El {
    let chat = chat_body(s, page, k, layer);
    let Some(existing) = page.existing().filter(|_| s.window == Window::Main) else {
        return chat;
    };
    // Keep the chat in the same slot so Rune slides it instead of remounting it.
    let mut layout = row().w_full().grow(1.0).min_h(0.0).child(chat.min_w(0.0));
    if s.prefs.borrow().show_details {
        let card = super::details::card(existing, k);
        layout = layout.child(col().w(280.0).shrink().pt(12.0).pr(12.0).child(card));
    }
    layout
}

fn chat_body(s: &State, page: &ChatPage, k: &Kit, layer: &mut Vec<El>) -> El {
    let wide = s.window == Window::Main;
    let measure_height = |s: &mut State, [_, _, _, height]: [f32; 4], tx: &mut Tx| {
        if let Some(page) = s.chat_mut() {
            if (page.transcript_height - height).abs() < 0.5 {
                tx.live_only();
            } else {
                page.transcript_height = height;
            }
        }
    };
    let mut stack = match &page.target {
        Target::New(draft) => {
            let mut center = col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .justify_center()
                .items_center()
                .child(hero(draft, s.window, k, layer));
            if wide {
                center = center.max_w(READING_WIDTH);
            }
            let mut area = col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(14.0)
                .py(10.0)
                .on_layout_tx(measure_height)
                .children(engine_note(s, k).map(|note| {
                    if wide {
                        note.max_w(READING_WIDTH)
                    } else {
                        note
                    }
                }))
                .child(center);
            if wide {
                area = area.items_center();
            }
            rune::el().w_full().grow(1.0).min_h(0.0).child(area)
        }
        Target::Existing(chat) => {
            let mut body = col().key("messages").w_full().px(14.0).py(10.0).gap(32.0);
            if wide {
                body = body.max_w(READING_WIDTH);
            }
            let error = chat.error.as_deref().filter(|why| {
                !chat.messages().any(|message| {
                    message
                        .parts
                        .iter()
                        .any(|part| matches!(part, Part::Error { error, .. } if error == why))
                })
            });
            if let Some(note) = engine_note(s, k) {
                body = body.child(note);
            } else if let Some(why) = error {
                body = body.child(error_row(
                    chat,
                    k,
                    "chat",
                    why,
                    Fate::Ended {
                        attempts: 1,
                        hint: labels::is_auth_error(why),
                    },
                ));
            }
            if !page.can_send() {
                body = body.child(row().w_full().gap(10.0).padding(10.0).center_y().radius(10.0).fill(k.c.warning.bg)
                    .child(text("Open in terminal pi. Stop it there before continuing here to send or change models.")
                        .font(k.ty.ui).color(k.c.text_base).wrap().grow(1.0).min_w(0.0))
                    .child(Button::new("Continue here").variant(ButtonVariant::Outline).on_press(State::take_over).build(k)));
            }
            let expanded = s.expand_tools.get();
            body = body.children(transcript(chat, k, expanded, page.transcript_height));
            // Hold off bottom-pinning on the send commit so `scroll_to_bottom` glides smoothly up
            // to the new turn instead of snapping straight to the new max.
            let stick_bottom = chat.top.as_ref().is_none_or(|top| top.shown);
            let mut scroll = col()
                .key("transcript")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec { stick_bottom })
                .scroll_anchor()
                .on_layout_tx(measure_height)
                .on_far_from_bottom_if(160.0, None, |s: &mut State, far| {
                    s.chat_mut().is_some_and(|page| {
                        std::mem::replace(&mut page.far_from_bottom, far) != far
                    })
                })
                .child(body);
            if wide {
                scroll = scroll.items_center();
            }
            rune::el().w_full().grow(1.0).min_h(0.0).child(scroll)
        }
    };
    if page.far_from_bottom {
        let jump = IconButton::new(&icons::CHEV_DOWN)
            .variant(IconButtonVariant::Neutral)
            .label("Scroll to bottom")
            .on_press(|s: &mut State, tx: &mut Tx| {
                if let Some(chat) = s.chat_mut().and_then(ChatPage::existing_mut) {
                    chat.top = None;
                }
                tx.scroll_to_bottom("transcript");
            })
            .build(k);
        stack = stack.child(
            row()
                .pin(None, None, Some(0.0), Some(10.0))
                .w_full()
                .justify_center()
                .transition(Transition::scale(0.9))
                .child(jump),
        );
    }
    let mut composer = super::composer::view(s, page, k, layer);
    if wide {
        composer = row()
            .w_full()
            .justify_center()
            .child(composer.max_w(READING_WIDTH));
    }
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(stack)
        .child(composer)
}

pub fn titles(page: &ChatPage) -> (String, String) {
    let title = match &page.target {
        Target::New(_) => "New chat",
        Target::Existing(chat) => chat.chat.as_ref().map_or("", |c| c.title()),
    };
    (
        title.to_owned(),
        page.project().map(|p| p.name.clone()).unwrap_or_default(),
    )
}

fn header(s: &State, page: &ChatPage, k: &Kit, layer: &mut Vec<El>) -> El {
    let (title, sub) = titles(page);
    let back = IconButton::new(&icons::BACK)
        .variant(IconButtonVariant::Ghost)
        .label("Back")
        .help("Back (⌘[)")
        .on_press(State::back)
        .build(k);
    let titles = head_titles()
        .gap(1.0)
        .child(
            text(title)
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .truncate(),
        )
        .child(
            text(sub)
                .font(k.ty.text_xsmall)
                .color(k.c.text_faint)
                .truncate(),
        );
    let mut bar = head("chat-head")
        .child(back)
        .child(titles)
        .children(open_in(s, page, k, layer));
    if let Some(chat) = page.existing() {
        let id = chat.id.clone();
        bar = bar
            .child(
                IconButton::new(&icons::EXPAND)
                    .variant(IconButtonVariant::Ghost)
                    .label("Open in the main window")
                    .help("Open in the main window")
                    .on_press(move |s: &mut State| s.open_in_peer(id.clone()))
                    .build(k),
            )
            .child(super::details::toggle(s, k))
            .child(more_menu(page, k, layer));
    }
    bar.child(hide_button(k))
}

fn app_icon(app: &ProjectApp, size: f32, k: &Kit) -> El {
    match app.icon.as_ref().filter(|image| image.error().is_none()) {
        Some(image) => rune::el()
            .size(size, size)
            .pixels_fit(image.pixels(), rune::SurfaceFit::Fit),
        None => icon(&icons::FOLDER_OPEN, size - 4.0).color(k.c.icon_base),
    }
}

pub fn open_in(s: &State, page: &ChatPage, k: &Kit, layer: &mut Vec<El>) -> Option<El> {
    page.project()?;
    let open = page.overlay == Overlay::OpenIn;
    let preferred = s.preferred_project_app();
    let name = preferred.name;
    let trigger = k
        .interactive(row().h(28.0).center_y().justify_center())
        .label("Open in")
        .help("Choose an app")
        .on_press(State::toggle_open_in);
    let trigger = match s.window {
        Window::Main => trigger
            .w(26.0)
            .pr(5.0)
            .corners([0.0, 13.0, 13.0, 0.0])
            .child(icon(&icons::CHEV_DOWN, 14.0).color(k.c.icon_base)),
        Window::Quick => trigger
            .w(28.0)
            .radius(8.0)
            .child(app_icon(preferred, 22.0, k)),
    };
    let mut menu = Menu::new("open-in")
        .trigger(trigger)
        .placement(Placement::BottomEnd)
        .open(open)
        .on_close(close_menu);
    if open {
        for app in &s.project_apps {
            let name = app.name;
            menu = menu.item(
                MenuItem::new(name)
                    .lead(app_icon(app, 20.0, k))
                    .checked(name == preferred.name)
                    .on_select_tx(move |s: &mut State, tx| {
                        close_menu(s);
                        s.open_project(name, tx);
                    }),
            );
        }
    }
    let selector = menu.build(k, layer);
    if s.window == Window::Quick {
        return Some(selector);
    }
    let label = format!("Open project in {name}");
    let launch = k
        .interactive(row().h(28.0).pl(5.0).pr(2.0).gap(5.0).center_y())
        .corners([13.0, 0.0, 0.0, 13.0])
        .child(app_icon(preferred, 24.0, k))
        .child(text("Open").font(k.ty.ui_medium).color(k.c.text_base))
        .label(label.clone())
        .help(label)
        .on_press(move |s: &mut State, tx: &mut Tx| s.open_project(name, tx));
    Some(
        row()
            .h(30.0)
            .center_y()
            .radius(13.0)
            .border(1.0, k.c.border_muted)
            .child(launch)
            .child(selector),
    )
}

pub fn more_menu(page: &ChatPage, k: &Kit, layer: &mut Vec<El>) -> El {
    let trigger = IconButton::new(&icons::MORE)
        .variant(IconButtonVariant::Ghost)
        .label("More")
        .expanded(page.overlay == Overlay::Menu)
        .on_press(|s: &mut State| {
            if let Some(p) = s.chat_mut() {
                p.overlay = match p.overlay {
                    Overlay::Menu => Overlay::Closed,
                    _ => Overlay::Menu,
                };
            }
        })
        .build(k);
    let mut menu = Menu::new("chat-menu")
        .trigger(trigger)
        .open(page.overlay == Overlay::Menu)
        .on_close(close_menu);
    if page.is_working() {
        menu = menu.item(
            MenuItem::new("Stop the agent")
                .icon(&icons::STOP)
                .danger(true)
                .on_select(|s: &mut State| {
                    close_menu(s);
                    s.stop();
                }),
        );
    }
    let Some(chat) = page.existing() else {
        return menu.build(k, layer);
    };
    let (rename, delete) = (chat.id.clone(), chat.id.clone());
    let copy = chat.id.clone();
    menu.item(
        MenuItem::new("Copy Chat ID")
            .icon(&icons::COPY)
            .on_select_tx(move |s: &mut State, tx| {
                close_menu(s);
                tx.copy(&copy);
            }),
    )
    .item(
        MenuItem::new("Rename…")
            .icon(&icons::EDIT)
            .on_select(move |s: &mut State| {
                close_menu(s);
                s.ask_rename(rename.clone());
            }),
    )
    .item(
        MenuItem::new("Delete…")
            .icon(&icons::DELETE)
            .danger(true)
            .on_select(move |s: &mut State| {
                close_menu(s);
                s.ask_delete(delete.clone());
            }),
    )
    .build(k, layer)
}

fn close_menu(s: &mut State) {
    if let Some(p) = s.chat_mut() {
        p.overlay = Overlay::Closed;
    }
}

fn hero(draft: &Draft, window: Window, k: &Kit, layer: &mut Vec<El>) -> El {
    let font = match window {
        Window::Main => TextStyle {
            size: 20.0,
            ..k.ty.body_medium
        },
        Window::Quick => k.ty.body_medium,
    };
    let (prompt, name) = match draft.selected_project().map(|p| p.name.as_str()) {
        Some(name) => ("What are we building in", name),
        None => ("What are we building?", "No project"),
    };
    row()
        .w_full()
        .justify_center()
        .center_y()
        .gap(1.0)
        .child(
            row()
                .max_w_frac(0.6)
                .child(text(prompt).font(font).color(k.c.text_muted).truncate()),
        )
        .child(super::project::picker(draft, name, font, k, layer).shrink())
}

fn single_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
