use rune::{El, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit, TextArea, TextInput};

use super::{
    ActionLink, CONTROL, divided_rows, entity_row, failed, group_by, inline_row, inset, line,
    link_sep, loading, retry_load, section, toggle_grid, toggle_item, wide_row,
};
use crate::app::{AddPackage, SettingsPage, State};
use crate::data::ResourceKind;
use crate::markup::{self, Shade};
use crate::view::icons;
use crate::view::widgets::{self, busy, markdown_spans};

pub(super) fn resources(page: &SettingsPage, k: &Kit) -> El {
    let list = match &page.resources {
        None => return loading(k),
        Some(Err(why)) => {
            return failed(
                k,
                format!("Couldn't list pi's skills and extensions: {why}"),
            );
        }
        Some(Ok(list)) => list,
    };
    let kinds = [
        (ResourceKind::Skills, "Skills", "skills", "Add skills"),
        (
            ResourceKind::Extensions,
            "Extensions",
            "extensions",
            "Add extension",
        ),
    ];
    let mut out = col().w_full().gap(28.0);
    for (kind, label, kind_id, add_label) in kinds {
        let groups = group_by(list.iter().filter(|r| r.kind == kind), |r| r.group.as_str());
        let mut blocks = col().w_full().gap(20.0).pt(12.0);
        let form = page.add_package.as_ref().filter(|form| form.kind == kind);
        if let Some(form) = form {
            blocks = blocks.child(
                col()
                    .w_full()
                    .key("package-add-form")
                    .child(inset(k, package_add_rows(form, k))),
            );
        } else if groups.is_empty() {
            let empty = match kind {
                ResourceKind::Skills => "No skills yet. Skills teach pi how to do a kind of task.",
                ResourceKind::Extensions => {
                    "No extensions yet. Extensions add tools and commands to pi."
                }
            };
            blocks = blocks.child(failed(k, empty.to_owned()));
        }
        for (source, items) in groups {
            let enabled = items.iter().filter(|r| r.enabled).count();
            let toggles: Vec<El> = items
                .iter()
                .map(|r| {
                    let path = r.path.clone();
                    toggle_item(
                        k,
                        &r.name,
                        format!("Load {}", r.name),
                        r.enabled,
                        page.resource_saving,
                        move |s: &mut State| s.toggle_resource(kind, &path),
                    )
                    .key(r.path.clone())
                })
                .collect();
            let remove = items.first().is_some_and(|r| r.package).then(|| {
                if page.removing.as_deref() == Some(source) {
                    return busy(14.0, k);
                }
                let package = source.to_owned();
                ActionLink::new("Remove", move |s, _| s.remove_package(&package))
                    .a11y_label(format!("Remove {source}"))
                    .subtle()
                    .disabled(page.resource_saving)
                    .help("Uninstall this package's extensions and skills")
                    .build(k)
            });
            let source_bar = row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text(source)
                        .font(k.ty.mono)
                        .color(k.c.text_muted)
                        .truncate()
                        .help(source),
                )
                .child(
                    text(format!("{enabled} of {}", items.len()))
                        .font(k.ty.text_xsmall)
                        .color(k.c.text_faint)
                        .grow(1.0),
                )
                .children(remove);
            blocks = blocks.child(
                col()
                    .key(format!("resource-{kind_id}-{source}"))
                    .w_full()
                    .gap(6.0)
                    .child(source_bar)
                    .child(toggle_grid(toggles)),
            );
        }
        let add = page.add_package.is_none().then(|| {
            Button::new(add_label)
                .icon(&icons::PLUS)
                .variant(ButtonVariant::Ghost)
                .disabled(page.resource_saving)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.open_add_package(kind);
                    tx.scroll_into_view("package-add-form");
                })
                .build(k)
                .key(format!("add-{kind_id}"))
        });
        out = out.child(section(k, label, add, blocks));
    }
    out
}

fn package_add_rows(form: &AddPackage, k: &Kit) -> Vec<El> {
    let (placeholder, hint, browse): (_, _, &[_]) = match form.kind {
        ResourceKind::Skills => (
            "anthropics/skills",
            "A GitHub repo or npm package with a skills folder. pi installs all of it, and packages can run code, so pick ones you trust.",
            &[
                ("skills.sh", "https://skills.sh"),
                ("pi.dev", "https://pi.dev/packages"),
            ],
        ),
        ResourceKind::Extensions => (
            "npm:pi-subagents",
            "An npm package, a git URL, or a GitHub owner/repo. Extensions run code on your computer, so pick ones you trust.",
            &[("pi.dev", "https://pi.dev/packages")],
        ),
    };
    let field = TextInput::new(&form.source)
        .label("Package")
        .placeholder(placeholder)
        .width(Some(CONTROL))
        .disabled(form.installing)
        .on_edit(|s: &mut State| &mut add_package_form(s).source)
        .on_change(|s: &mut State, _| add_package_form(s).error = None)
        .on_submit(|s: &mut State, _| s.install_package())
        .build(k)
        .key("package-add-source");
    let mut rows = vec![wide_row(k, "Package", Some(hint), field)];
    if let Some(why) = &form.error {
        rows.push(row().w_full().child(line(k, why.clone(), k.c.danger.fg)));
    }
    if form.installing {
        rows.push(inline_row(
            line(k, "Installing…".to_owned(), k.c.text_muted),
            busy(16.0, k),
        ));
        return rows;
    }
    let links = browse.iter().enumerate().fold(
        row().grow(1.0).min_w(0.0).center_y().gap(6.0).child(
            text("Find more on")
                .font(k.ty.text_small)
                .color(k.c.text_faint),
        ),
        |links, (i, &(label, url))| {
            links.children((i > 0).then(|| link_sep(k))).child(
                ActionLink::new(label, move |_, tx| drop(tx.open_url(url)))
                    .help(url)
                    .build(k),
            )
        },
    );
    let cancel = ActionLink::new("Cancel", |s, _| s.close_add_package())
        .subtle()
        .build(k);
    let install = Button::new("Install")
        .variant(ButtonVariant::Neutral)
        .disabled(form.source.text.trim().is_empty())
        .on_press(State::install_package)
        .build(k)
        .key("package-add-submit");
    rows.push(inline_row(
        links,
        row().center_y().gap(12.0).child(cancel).child(install),
    ));
    rows
}

fn add_package_form(s: &mut State) -> &mut AddPackage {
    s.settings_page_mut()
        .expect("the field is on the settings page")
        .add_package
        .as_mut()
        .expect("the add package form is open")
}

pub(super) fn instructions(page: &SettingsPage, k: &Kit) -> El {
    let editor = &page.instructions;
    let saved = match &editor.loaded {
        None => return loading(k),
        Some(Err(why)) => {
            return retry_load(
                k,
                format!("Couldn't read pi's instructions: {why}"),
                editor.busy,
                State::load_instructions,
            );
        }
        Some(Ok(saved)) => saved,
    };
    let mut out = col().w_full().gap(28.0).child(
        text("pi adds these instructions to every chat, in every project. A project's own AGENTS.md adds to them.")
            .font(k.ty.ui)
            .color(k.c.text_muted)
            .wrap(),
    );

    if saved.content.is_none() && !saved.others.is_empty() {
        let rows = saved
            .others
            .iter()
            .map(|other| {
                let agent = other.agent.clone();
                let info = col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(
                        text(other.agent.as_str())
                            .font(k.ty.ui)
                            .color(k.c.text_base),
                    )
                    .child(
                        text(other.path.as_str())
                            .font(k.ty.mono)
                            .color(k.c.text_faint)
                            .truncate(),
                    );
                let use_it = Button::new("Use")
                    .variant(ButtonVariant::Outline)
                    .disabled(editor.busy)
                    .on_press(move |s: &mut State| s.use_instructions(&agent))
                    .build(k);
                entity_row(info, use_it).key(format!("instructions-{}", other.agent))
            })
            .collect();
        let body = col()
            .w_full()
            .child(
                col().w_full().pt(10.0).child(
                    text("pi reads the file you pick, so edits here change it for both agents.")
                        .font(k.ty.text_small)
                        .color(k.c.text_muted)
                        .wrap(),
                ),
            )
            .child(divided_rows(k, rows));
        out =
            out.child(section(k, "Found from other agents", None, body).key("instructions-others"));
    }

    let path = match &saved.target {
        Some(target) => format!("{} → {target}", saved.path),
        None => saved.path.clone(),
    };
    // `$word` is a skill only in a message.
    let mut shades = markup::analyze(&editor.text.text).shades;
    shades.retain(|(_, shade)| *shade != Shade::Skill);
    let area = TextArea::new(&editor.text)
        .spans(markdown_spans(k, &shades))
        .label("Instructions")
        .placeholder("Use uv for Python.\nRun the tests before you commit.")
        .plain()
        .width(None)
        .rows(14)
        .max_height(480.0)
        .scroll_bar(true)
        .return_inserts_newline(true)
        .on_edit(|s: &mut State| {
            &mut s
                .settings_page_mut()
                .expect("the editor is on the settings page")
                .instructions
                .text
        })
        .on_submit(|s: &mut State, _| s.save_instructions())
        .on_key(|s: &mut State, key, _| {
            let save = key.is_command('s');
            if save {
                s.save_instructions();
            }
            save
        })
        .build(k);
    let area = widgets::input_box(k)
        .key("instructions-text")
        .padding(4.0)
        .child(area);
    let changed = editor.changed();
    let status = match &editor.error {
        Some(why) => line(k, why.clone(), k.c.danger.fg),
        None if editor.busy => row().grow(1.0).child(busy(14.0, k)),
        None => el().grow(1.0),
    };
    let discard = changed.then(|| {
        ActionLink::new("Discard", |s, _| s.load_instructions())
            .a11y_label("Discard changes")
            .subtle()
            .disabled(editor.busy)
            .build(k)
    });
    let save = Button::new("Save")
        .variant(ButtonVariant::Neutral)
        .disabled(!changed || editor.busy)
        .on_press(State::save_instructions)
        .build(k)
        .key("instructions-save");
    let body = col()
        .w_full()
        .gap(12.0)
        .pt(12.0)
        .child(
            text(path.clone())
                .font(k.ty.mono)
                .color(k.c.text_faint)
                .truncate()
                .help(path),
        )
        .child(area)
        .child(inline_row(
            status,
            row().center_y().gap(12.0).children(discard).child(save),
        ));
    out.child(section(k, "Global instructions", None, body))
}
