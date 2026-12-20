use piron_prompt::Completion;
use rune::{El, Image, Key, KeyEvent, SurfaceFit, Tx, auto_grow, col, icon, row, text, text_input};
use rune_kit::{
    Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit, Link, Placement,
    Popover, PopupItem, PopupList, ProgressCircle,
};
use rune_theme_opencode::file_icons;

use super::icons;
use super::model_selector::{ModelSelector, model_options};
use super::widgets::{busy, input_box, markdown_spans};
use crate::app::{Catalog, ChatPage, Config, Pick, Prep, Section, SkillList, State, Voice};
use crate::data::{Skill, levels_of};
use crate::{markup, mentions};

pub fn view(s: &State, page: &ChatPage, k: &Kit, layer: &mut Vec<El>) -> El {
    let working = page.is_working();
    let editing = page.queue_edit.as_ref();
    let typed = !page.composer.text.trim().is_empty()
        || !page.attached.is_empty()
        || !page.review_comments.is_empty()
        || editing.is_some_and(|edit| edit.images > 0);
    let stop = editing.is_none() && !typed && working;
    let dictating = page.voice.active();
    let edit = &page.composer;
    let mut cached_markup = page.composer_markup.borrow_mut();
    if cached_markup.0 != edit.text {
        cached_markup.0.clone_from(&edit.text);
        cached_markup.1 = markup::analyze(&edit.text);
    }
    let parsed = &cached_markup.1;
    let field = text_input(edit, k.ty.ui.lh(19.0))
        .key("composer")
        .label("Message")
        .description(if editing.is_some() {
            "Press Return to save. Press Escape to cancel."
        } else {
            "Press Return to send. Press Shift-Return for a new line."
        })
        .w_full()
        .color(k.c.text_base)
        .placeholder(
            "Ask anything, @ for files, $ or / for skills",
            k.c.text_faint,
        )
        .pill_style({
            let base = k.c.text_base;
            move |path| {
                rune::PillStyle::new()
                    .bg(base.alpha(0.06))
                    .fg(base.alpha(0.85))
                    .radius(5.0)
                    .icon(file_icons::file(path))
            }
        })
        .pill_copy_text(|path| Some(mentions::reference(path)))
        .caret(k.c.text_base, k.selection())
        .spans(markdown_spans(k, &parsed.shades))
        .spellcheck(true)
        .on_edit(State::composer_field)
        .on_input_key(composer_key)
        .on_input_paste(State::paste)
        .on_input_change(|s: &mut State, _| s.update_completions())
        .on_input_selection(|s: &mut State, _| s.update_completions())
        .on_focus_change(|s: &mut State, _, _| s.update_completions())
        .on_submit(State::send);
    let field = if edit.pills().next().is_some() {
        let mut field = field.on_hover_offset(|s: &mut State, offset, _| {
            if let Some(page) = s.chat_mut() {
                page.completions.hovered = offset;
            }
        });
        if let Some(at) = page.completions.hovered
            && let Some((_, path)) = edit.pills().find(|(r, _)| r.contains(&at))
        {
            field = field.help(path);
        }
        field
    } else {
        field
    };
    let creating = page.draft().is_some_and(|d| d.creating);
    let ready = page.can_send() && page.images_ready();
    let mut send = IconButton::new(if editing.is_some() {
        &icons::CHECK
    } else if stop {
        &icons::STOP
    } else {
        &icons::SEND
    })
    .variant(if stop {
        IconButtonVariant::Ghost
    } else {
        IconButtonVariant::Submit
    })
    .label(if editing.is_some() {
        "Save queued message"
    } else if stop {
        "Stop"
    } else {
        "Send"
    })
    .disabled(
        creating
            || dictating
            || editing.is_some_and(|edit| edit.saving)
            || !(stop || typed && ready),
    )
    .on_press(move |s: &mut State, tx: &mut Tx| if stop { s.stop() } else { s.send(tx) })
    .build(k)
    .radius(12.0);
    if stop {
        send = send
            .hover(rune::Color::TRANSPARENT)
            .press(rune::Color::TRANSPARENT);
    }
    let listening = page.voice.listening().is_some();
    let dictate = IconButton::new(&icons::MIC)
        .variant(if listening {
            IconButtonVariant::Contrast
        } else {
            IconButtonVariant::GhostMuted
        })
        .pressed(listening)
        .label(if listening {
            "Stop dictating"
        } else {
            "Dictate"
        })
        .disabled(matches!(
            page.voice,
            Voice::Authorizing | Voice::Transcribing
        ))
        .on_press(State::dictate)
        .build(k)
        .key("dictate")
        .preserve_focus_on_press(true);
    // Rune gives primary clicks in a text input to caret placement, not to inline links.
    let open_link = if !dictating && edit.focus == edit.anchor && !edit.is_composing() {
        parsed
            .links
            .iter()
            .find(|(range, url)| {
                (range.start..=range.end).contains(&edit.focus) && markup::is_web_url(url)
            })
            .map(|(_, url)| {
                let url = url.clone();
                Button::new("Open link")
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .on_press(move |s: &mut State, tx: &mut Tx| s.open_link(&url, tx))
                    .build(k)
                    .key("open-composer-link")
                    .preserve_focus_on_press(true)
            })
    } else {
        None
    };
    let tools = row()
        .w_full()
        .pt(10.0)
        .gap(8.0)
        .center_y()
        .child(model_picker(s, page, k, layer))
        .child(rune::spacer())
        .children(open_link)
        .child(dictate)
        .child(send);
    let mut field_box = input_box(k)
        .key("composer-box")
        .gap(8.0)
        .px(12.0)
        .pt(12.0)
        .pb(8.0);
    if let Some(edit) = editing {
        let label = if edit.images == 0 {
            "Editing queued message".to_owned()
        } else {
            format!("Editing queued message · {} image(s) kept", edit.images)
        };
        field_box = field_box.child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(text(label).font(k.ty.small).color(k.c.text_muted))
                .child(rune::spacer())
                .child(
                    IconButton::new(&icons::CLOSE)
                        .variant(IconButtonVariant::GhostMuted)
                        .label("Cancel queued message edit")
                        .disabled(edit.saving)
                        .on_press(State::cancel_queue_edit)
                        .build(k),
                ),
        );
    }
    if !page.review_comments.is_empty() && editing.is_none() {
        field_box = field_box.child(review_comments(page, k));
    }
    if !page.attached.is_empty() {
        field_box = field_box.child(attachments(page, k));
    }
    field_box = field_box
        .child(match recorder(page, k) {
            Some(recorder) => recorder,
            None => auto_grow(field, 1, 8),
        })
        .child(tools);
    completion_menu(page, k, layer);
    dictation_note(page, k, layer);
    let dock = col().key("dock").w_full().px(10.0).pb(6.0).gap(6.0).child(
        col()
            .key("composer-stack")
            .w_full()
            .children(super::queue::view(page, k))
            .child(field_box),
    );
    let footer = row()
        .w_full()
        .gap(12.0)
        .px(6.0)
        .center_y()
        .child(meta(page, k))
        .child(rune::spacer())
        .child(context(page, k));
    dock.child(footer)
}

fn dictation_note(page: &ChatPage, k: &Kit, layer: &mut Vec<El>) {
    let Voice::Note(message) = &page.voice else {
        return;
    };
    let settings = Link::new("Open Settings")
        .font(k.ty.text_small)
        .on_press(|s: &mut State| s.open_settings_section(Section::General))
        .build(k);
    Popover::new("dictation-note")
        .anchor_key("dictate")
        .label("Dictation")
        .arrow(true)
        .gutter(9.0)
        .placement(Placement::TopEnd)
        .width(244.0)
        .open(true)
        .non_blocking_dismiss(true)
        .close_on_escape(true)
        .on_close(|s: &mut State| {
            if let Some(page) = s.chat_mut()
                && matches!(page.voice, Voice::Note(_))
            {
                page.voice = Voice::Idle;
            }
        })
        .child(
            col()
                .gap(8.0)
                .child(
                    text(message.clone())
                        .font(k.ty.text_small)
                        .color(k.c.text_base)
                        .wrap(),
                )
                .child(row().justify_end().child(settings)),
        )
        .build_overlay(k, layer);
}

fn recorder(page: &ChatPage, k: &Kit) -> Option<El> {
    let line = row().key("recorder").w_full().h(19.0).gap(10.0).center_y();
    if matches!(page.voice, Voice::Transcribing) {
        return Some(
            line.child(busy(12.0, k)).child(
                text("Transcribing…")
                    .font(k.ty.text_small)
                    .color(k.c.text_muted),
            ),
        );
    }
    let d = page.voice.listening()?;
    let bars = d.levels.iter().map(|level| {
        rune::el()
            .grow(1.0)
            .max_w(4.0)
            .h((2.0 + level * 17.0).round())
            .radius(2.0)
            .fill(k.c.text_accent)
    });
    let secs = d.started.elapsed().as_secs();
    Some(
        line.child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .h(19.0)
                .gap(2.0)
                .center_y()
                .justify_between()
                .clip_fade_linear(24.0, 0.0, 0.0, 0.0)
                .children(bars),
        )
        .child(
            text(format!("{}:{:02}", secs / 60, secs % 60))
                .font(k.ty.text_small)
                .color(k.c.text_faint),
        ),
    )
}

fn review_comments(page: &ChatPage, k: &Kit) -> El {
    let count = page.review_comments.len();
    let title = match count {
        1 => "1 review comment".to_owned(),
        n => format!("{n} review comments"),
    };
    let header = row()
        .w_full()
        .px(6.0)
        .gap(6.0)
        .center_y()
        .child(icon(&icons::DIFF, 12.0).color(k.c.icon_faint))
        .child(text(title).font(k.ty.small).color(k.c.text_muted))
        .child(rune::spacer())
        .child(
            Button::new("Clear")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(State::clear_review_comments)
                .build(k)
                .key("clear-review-comments")
                .preserve_focus_on_press(true),
        );
    let rows = page.review_comments.iter().map(|comment| {
        let id = comment.id;
        let preview = comment
            .body
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        row()
            .key(format!("composer-comment-{id}"))
            .w_full()
            .pl(6.0)
            .pr(2.0)
            .gap(8.0)
            .center_y()
            .child(
                text(comment.short_location())
                    .font(k.ty.text_xsmall)
                    .color(k.c.text_faint)
                    .shrink(),
            )
            .child(
                text(preview)
                    .font(k.ty.small)
                    .color(k.c.text_muted)
                    .truncate()
                    .min_w(0.0)
                    .grow(1.0),
            )
            .child(
                IconButton::new(&icons::CLOSE)
                    .variant(IconButtonVariant::GhostMuted)
                    .control_size(ControlSize::Small)
                    .label("Remove comment")
                    .on_press(move |s: &mut State| s.delete_review_comment(id))
                    .build(k)
                    .key(format!("remove-comment-{id}"))
                    .preserve_focus_on_press(true),
            )
    });
    col()
        .key("review-comments-tray")
        .w_full()
        .radius(10.0)
        .fill(k.c.text_base.alpha(0.03))
        .border(1.0, k.c.border_muted)
        .padding(4.0)
        .gap(2.0)
        .child(header)
        .child(
            col()
                .w_full()
                .max_h(140.0)
                .gap(2.0)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .children(rows),
        )
}

fn attachments(page: &ChatPage, k: &Kit) -> El {
    row()
        .w_full()
        .gap(8.0)
        .children(page.attached.iter().map(|a| {
            let id = a.id;
            let mut tile = thumb(k, a.thumb.as_ref(), 56.0);
            match &a.image {
                Prep::Reading => {
                    tile = tile.child(
                        row()
                            .size(56.0, 56.0)
                            .absolute(0.0, 0.0)
                            .center()
                            .child(busy(14.0, k)),
                    );
                }
                Prep::Failed(e) => tile = tile.border(1.5, k.c.danger.fg).help(e.clone()),
                Prep::Ready(_) => {}
            }
            let remove = k
                .interactive(
                    row()
                        .size(18.0, 18.0)
                        .radius(9.0)
                        .center()
                        .fill(k.c.layer_04)
                        .border(1.0, k.c.border_base)
                        .child(icon(&icons::CLOSE, 10.0).color(k.c.icon_base)),
                )
                .key(format!("detach-{id}"))
                .label("Remove image")
                .preserve_focus_on_press(true)
                .on_press(move |s: &mut State| s.detach(id))
                .absolute(42.0, -4.0);
            tile.key(format!("attached-{id}")).child(remove)
        }))
}

pub fn thumb(k: &Kit, image: Option<&Image>, size: f32) -> El {
    let tile = rune::el()
        .size(size, size)
        .radius(8.0)
        .fill(k.c.layer_03)
        .border(1.0, k.c.border_muted);
    // Pixels fill in when they decode, without the view re-running.
    match image.filter(|i| i.error().is_none()) {
        Some(image) => tile.pixels_fit(image.pixels(), SurfaceFit::Fill),
        None => tile,
    }
}

enum Choice<'a> {
    Skill(&'a Skill),
    File(&'a str),
}

impl Choice<'_> {
    fn value(&self) -> &str {
        match self {
            Self::Skill(skill) => &skill.name,
            Self::File(path) => path,
        }
    }

    fn item(&self, k: &Kit) -> PopupItem {
        match self {
            Self::Skill(skill) => PopupItem::new(skill.name.clone(), skill.name.clone())
                .description(skill.description.clone())
                .leading(icon(&icons::SKILL, 13.0).color(k.c.icon_muted)),
            Self::File(path) => {
                let name = mentions::name(path);
                let dir = &path[..path.len() - name.len()];
                PopupItem::new(*path, name)
                    .description(if dir.is_empty() { "./" } else { dir })
                    .leading(icon(file_icons::file(path), 14.0))
            }
        }
    }
}

struct Picker<'a> {
    key: &'static str,
    label: &'static str,
    empty: &'a str,
    choices: Vec<Choice<'a>>,
    active: Option<usize>,
    start: usize,
    loading: bool,
}

fn picker(page: &ChatPage) -> Option<Picker<'_>> {
    let (start, query) = page.completion()?;
    let menu = &page.completions;
    let mut choices = Vec::new();
    let (key, label, empty, loading) = match query {
        Completion::File(q) => {
            let search = menu.files.as_ref().filter(|f| &*f.query == q)?;
            let empty = match &search.result {
                Some(Ok(files)) => {
                    choices.extend(files.iter().map(|path| Choice::File(path)));
                    "No matching files"
                }
                Some(Err(error)) => error.as_str(),
                None => "Searching files…",
            };
            ("files", "Files", empty, search.result.is_none())
        }
        Completion::Skill(q) => {
            let empty = match &menu.skills {
                SkillList::Loading => "Loading skills…",
                SkillList::Failed(error) => error.as_str(),
                SkillList::Ready(skills) => {
                    let q = q.to_lowercase();
                    let mut later = Vec::new();
                    for skill in skills {
                        match skill.name.to_lowercase().find(&q) {
                            Some(0) => choices.push(Choice::Skill(skill)),
                            Some(_) => later.push(Choice::Skill(skill)),
                            None => {}
                        }
                    }
                    choices.extend(later);
                    if choices.is_empty() && !skills.is_empty() {
                        return None;
                    }
                    "No skills available"
                }
            };
            (
                "skills",
                "Skills",
                empty,
                matches!(menu.skills, SkillList::Loading),
            )
        }
    };
    let active = choices
        .len()
        .checked_sub(1)
        .map(|last| menu.active.min(last));
    Some(Picker {
        key,
        label,
        empty,
        choices,
        active,
        start,
        loading,
    })
}

fn composer_key(s: &mut State, key: &KeyEvent, _: &mut Tx) -> bool {
    let Some(page) = s.chat_mut() else {
        return false;
    };
    let edit = &mut page.composer;
    let (from, to) = edit.range();
    if key.key == Key::Enter
        && key.mods.shift
        && from == to
        && !edit.is_composing()
        && let Some((range, insert)) = markup::list_break(&edit.text, to)
    {
        edit.undo_group(|e| {
            e.set_selection(range.start, range.end);
            e.insert(&insert);
        });
        return true;
    }
    if !matches!(
        key.key,
        Key::Escape | Key::Down | Key::Up | Key::Tab | Key::Enter
    ) {
        return false;
    }
    let Some(picker) = picker(page) else {
        return false;
    };
    let count = picker.choices.len();
    match (&key.key, picker.active) {
        (Key::Escape, _) => {
            page.completions.dismissed =
                Some((picker.start, page.composer.text.as_bytes()[picker.start]));
            page.completions.files = None;
        }
        (Key::Down, Some(i)) => page.completions.active = (i + 1) % count,
        (Key::Up, Some(i)) => page.completions.active = (i + count - 1) % count,
        (Key::Tab | Key::Enter, Some(i)) if !key.mods.shift => {
            let value = picker.choices[i].value().to_owned();
            choose(page, &value);
        }
        // A quick Return should never submit a partial query while the picker loads.
        (Key::Enter, None) if picker.loading && !key.mods.shift => {}
        _ => return false,
    }
    true
}

fn choose(page: &mut ChatPage, value: &str) {
    let Some((start, kind)) = page.completion() else {
        return;
    };
    let file = matches!(kind, Completion::File(_));
    page.composer.undo_group(|edit| {
        edit.set_selection(start, edit.focus);
        if file {
            edit.insert_pill(value, mentions::name(value));
        } else {
            edit.insert(&format!("${value}"));
        }
        if let Some(space) = edit.text[edit.focus..]
            .chars()
            .next()
            .filter(|c| c.is_whitespace())
        {
            edit.set_caret(edit.focus + space.len_utf8());
        } else {
            edit.insert(" ");
        }
    });
    page.completions.active = 0;
    page.completions.files = None;
}

fn completion_menu(page: &ChatPage, k: &Kit, layer: &mut Vec<El>) {
    let Some(picker) = picker(page) else { return };
    let Some(width) = rune::memo::layout_with("composer-box", |rect| rect[2]) else {
        return;
    };
    PopupList::new(picker.key, "composer-box")
        .width(width)
        .items(picker.choices.iter().map(|choice| choice.item(k)))
        .active(picker.active)
        .empty_message(picker.empty)
        .label(picker.label)
        .on_active(|s: &mut State, i| {
            if let Some(page) = s.chat_mut() {
                page.completions.active = i;
            }
        })
        .on_choose(|s: &mut State, value, _| {
            if let Some(page) = s.chat_mut() {
                choose(page, value);
            }
        })
        .build(k, layer);
}

fn model_picker(s: &State, page: &ChatPage, k: &Kit, layer: &mut Vec<El>) -> El {
    let Config { model, reasoning } = s.config();
    let model = model.or(s.catalog.default_model());
    let label = model.map_or("Default model", |id| s.catalog.label(id));
    let models = s.catalog.ready().unwrap_or_default();
    let options = model_options(
        models
            .iter()
            .filter(|m| !m.hidden || Some(m.id.as_str()) == model),
        true,
    );
    let levels = levels_of(models, model.unwrap_or_default());
    let chosen = reasoning.filter(|level| levels.iter().any(|l| l == level));
    let mut out = ModelSelector::new(
        "composer-model",
        &page.model_picker,
        &options,
        |s: &mut State| s.chat_mut().map(|p| &mut p.model_picker),
    )
    .label("Model")
    .current_model(model)
    .mark_model(model)
    .placeholder(label)
    .empty_message(match &s.catalog {
        Catalog::Ready(catalog) if catalog.models.is_empty() => {
            "No models yet. Add a provider in Settings → Models.".to_owned()
        }
        Catalog::Ready(_) => "No matching models".to_owned(),
        Catalog::Failed(error) => {
            format!("Couldn't load models: {error}. Reopen the chat to retry.")
        }
        Catalog::Unloaded | Catalog::Loading { .. } => "Loading models…".to_owned(),
    })
    .reasoning(levels, chosen)
    .placement(Placement::TopStart)
    .disabled(!page.can_send())
    .on_choose_model(|s: &mut State, id, _| s.pick(Pick::Model(id.to_owned())))
    .on_choose_reasoning(|s: &mut State, level| s.pick(Pick::Reasoning(level.to_owned())))
    .build(k, layer);
    if !page.can_send() {
        out = out.help("Use Continue here after stopping terminal pi to change models.");
    } else if page
        .existing()
        .and_then(|chat| chat.run.as_ref())
        .is_some_and(|run| run.compacting.is_some())
    {
        out = out.help("Changing models stops compaction. Retry any message that was not sent.");
    } else if page.is_working() {
        out = out.help("Changes apply from the next turn.");
    }
    out
}

fn meta(page: &ChatPage, k: &Kit) -> El {
    let out = row().gap(8.0).center_y().min_w(0.0).shrink();
    let Some(info) = &page.info else { return out };
    if info.checkout.is_none() {
        return out;
    }
    out.child(
        row()
            .gap(5.0)
            .center_y()
            .min_w(0.0)
            .child(icon(&icons::BRANCH, 12.0).color(k.c.icon_faint))
            .child(
                text(info.branch.clone().unwrap_or_else(|| "No ref".into()))
                    .font(k.ty.small)
                    .color(k.c.text_faint)
                    .truncate(),
            ),
    )
}

fn context(page: &ChatPage, k: &Kit) -> El {
    let Some(usage) = page.info.as_ref().and_then(|i| i.context_usage) else {
        return rune::el();
    };
    let Some(window) = usage.window.filter(|w| *w > 0) else {
        return rune::el();
    };
    let fraction = usage.tokens.unwrap_or_default() as f64 / window as f64;
    let (arc, label) = if fraction >= 0.9 {
        (k.c.danger.fg, k.c.danger.fg)
    } else if fraction >= 0.75 {
        (k.c.warning.fg, k.c.warning.fg)
    } else {
        (k.c.text_accent, k.c.text_muted)
    };
    let ring = ProgressCircle::new(fraction as f32)
        .size(14.0)
        .color(arc)
        .track_color(k.c.icon_faint.alpha(k.c.icon_faint.a * 0.35))
        .build(k)
        .a11y_hidden();
    let percent = usage.tokens.map_or_else(
        || "—".to_owned(),
        |_| format!("{}%", (fraction * 100.0).round()),
    );
    row()
        .gap(6.0)
        .center_y()
        .child(ring)
        .child(text(percent.clone()).font(k.ty.small).color(label))
        .key("context-usage")
        .label(format!("{percent} of the context window used"))
}
