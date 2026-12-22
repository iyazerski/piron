mod about;
mod accounts;
mod agent_tools;
mod general;
mod import;
mod mcp;
mod models;
mod phone;
mod resources;
mod selection;

use rune::{Color, El, Icon, Link, LinkPaint, TextStyle, Tx, col, el, row, text};
use rune_kit::shell::{Sidebar, SidebarRow, SidebarSection};
use rune_kit::{Button, ButtonVariant, Kit, Switch};

use super::model_selector::ModelOption;
use super::widgets::{self, busy};
use super::{details, icons};
use crate::app::{Section, SettingsPage, State};
use crate::data::Settings;

use about::about;
pub(super) use accounts::accounts_section;
use agent_tools::agent_tools;
use general::{appearance, general};
use import::import;
pub(super) use import::import_section;
use mcp::mcp;
use models::models;
use phone::phone;
use resources::{instructions, resources};

const MAX_WIDTH: f32 = 896.0;
const ABOUT_MAX_WIDTH: f32 = 640.0;
const CONTROL: f32 = 280.0;

/// The sidecar picker's id for pi's default model, which follows pi's
/// settings; a model's id has a `/`.
const DEFAULT_MODEL: &str = "default";
/// Cua Driver sets up on macOS only, and macOS runs the app and the engine together.
const COMPUTER_USE: bool = cfg!(target_os = "macos");

pub fn view(s: &State, page: &SettingsPage, k: &'static Kit, layer: &mut Vec<El>) -> El {
    let mut header_action = None;
    let content = match page.section {
        Section::General => loaded(page, k, || general(s, page, k)),
        Section::Appearance => appearance(s, k),
        Section::Models => loaded(page, k, || models(s, page, k, layer)),
        Section::AgentTools => loaded(page, k, || agent_tools(page, k, Some((s, layer)))),
        Section::Instructions => instructions(page, k),
        Section::Resources => resources(page, k),
        Section::Mcp => {
            let (body, refresh) = mcp(page, k);
            header_action = refresh;
            body
        }
        Section::Import => {
            let (body, refresh) = import(page, k);
            header_action = refresh;
            body
        }
        Section::Phone => loaded(page, k, || phone(page, k)),
        Section::About => about(s, page, k),
    };
    let title_font = TextStyle {
        size: 20.0,
        line_height: 26.0,
        ..k.ty.body_medium
    };
    let (heading_title, _, section_page_key, _) = section_meta(page.section);
    let heading = (page.section != Section::About).then(|| {
        row()
            .w_full()
            .min_h(30.0)
            .center_y()
            .gap(12.0)
            .child(
                text(heading_title)
                    .font(title_font)
                    .color(k.c.text_base)
                    .grow(1.0),
            )
            .children(header_action)
    });
    let body = col()
        .w_full()
        .max_w(if page.section == Section::About {
            ABOUT_MAX_WIDTH
        } else {
            MAX_WIDTH
        })
        .gap(26.0)
        .px(24.0)
        .py(28.0)
        .children(heading)
        .child(content);
    // Keyed by section so each one swaps cleanly and opens scrolled to its top.
    widgets::page(
        col()
            .w_full()
            .h_full()
            .scroll(rune::ScrollSpec {
                stick_bottom: false,
            })
            .child(row().w_full().justify_center().child(body)),
        section_page_key,
    )
}

pub fn sidebar(s: &State, page: &SettingsPage, k: &Kit) -> El {
    let back = SidebarRow::new("Back to chats")
        .icon(&icons::BACK)
        .detail("Esc")
        .on_select(|s: &mut State, _| s.close_settings())
        .build(k)
        .key("back");
    let item = |section| {
        let (title, key, _, icon) = section_meta(section);
        let selected = page.section == section;
        let row = if section == Section::About && s.prefs.borrow().available_release.is_some() {
            super::sidebar::update_row(k, title, icon, selected)
        } else {
            SidebarRow::new(title)
                .icon(icon)
                .selected(selected)
                .build(k)
        };
        row.key(key)
            .on_press(move |s: &mut State| s.show_settings_section(section))
            .role("listitem")
    };

    Sidebar::new()
        .label("Settings")
        .header(back)
        .row_gap(12.0)
        .section(
            SidebarSection::new("Application")
                .row(item(Section::General))
                .row(item(Section::Appearance))
                .row(item(Section::Import))
                .row(item(Section::Phone))
                .row(item(Section::About)),
        )
        .section(
            SidebarSection::new("Agent")
                .row(item(Section::Models))
                .row(item(Section::AgentTools))
                .row(item(Section::Instructions))
                .row(item(Section::Resources))
                .row(item(Section::Mcp)),
        )
        .build(k)
}

fn section_meta(section: Section) -> (&'static str, &'static str, &'static str, &'static Icon) {
    match section {
        Section::General => (
            "General",
            "general",
            "settings-general-page",
            &icons::SLIDERS,
        ),
        Section::Appearance => (
            "Appearance",
            "appearance",
            "settings-appearance-page",
            &icons::APPEARANCE,
        ),
        Section::Models => ("Models", "models", "settings-models-page", &icons::MODELS),
        Section::AgentTools => (
            "Tools",
            "agent-tools",
            "settings-agent-tools-page",
            &icons::EXTENSIONS,
        ),
        Section::Instructions => (
            "Instructions",
            "instructions",
            "settings-instructions-page",
            &icons::READ,
        ),
        Section::Resources => (
            "Skills and extensions",
            "resources",
            "settings-resources-page",
            &icons::SKILL,
        ),
        Section::Mcp => ("MCP servers", "mcp", "settings-mcp-page", &icons::MCP),
        Section::Import => (
            "Import chats",
            "import",
            "settings-import-page",
            &icons::IMPORT,
        ),
        Section::Phone => ("Phone", "phone", "settings-phone-page", &icons::PHONE),
        Section::About => ("About", "about", "settings-about-page", &icons::INFO),
    }
}

fn loaded(page: &SettingsPage, k: &Kit, content: impl FnOnce() -> El) -> El {
    match (&page.settings, &page.error) {
        (Some(_), _) => content(),
        (None, Some(why)) => failed(k, format!("Couldn't load the settings: {why}")),
        (None, None) => loading(k),
    }
}

fn failed(k: &Kit, why: String) -> El {
    text(why).font(k.ty.ui).color(k.c.text_muted).wrap()
}

fn retry_load(k: &Kit, why: String, busy: bool, retry: fn(&mut State)) -> El {
    col().w_full().gap(12.0).child(failed(k, why)).child(
        row().child(
            Button::new("Try again")
                .variant(ButtonVariant::Outline)
                .disabled(busy)
                .on_press(retry)
                .build(k),
        ),
    )
}

fn loading(k: &Kit) -> El {
    row()
        .w_full()
        .py(24.0)
        .justify_center()
        .child(busy(18.0, k))
}

pub(super) fn agent_tools_section(page: &SettingsPage, k: &Kit) -> El {
    loaded(page, k, || agent_tools(page, k, None))
}

fn default_model_option(s: &State) -> ModelOption {
    let id = s.catalog.default_model();
    let label = match id {
        Some(id) => format!("{} (default)", s.catalog.label(id)),
        None => "Default model".to_owned(),
    };
    ModelOption::new(DEFAULT_MODEL, label).mark(id.map(str::to_owned))
}

fn missing_model(s: &State, model: Option<&str>) -> String {
    match (model, s.catalog.ready()) {
        (None, _) => String::new(),
        (Some(model), Some(_)) => format!("{model} (unavailable)"),
        (Some(model), None) => model.to_owned(),
    }
}

fn line(k: &Kit, says: String, color: Color) -> El {
    text(says)
        .font(k.ty.text_small)
        .color(color)
        .wrap()
        .grow(1.0)
        .min_w(0.0)
}

fn error_line(k: &Kit, why: &str) -> El {
    row()
        .w_full()
        .py(8.0)
        .child(text(why).font(k.ty.text_small).color(k.c.danger.fg).wrap())
}

fn link_sep(k: &Kit) -> El {
    text("·").font(k.ty.ui).color(k.c.text_faint)
}

struct ActionLink<F> {
    label: String,
    a11y_label: Option<String>,
    subtle: bool,
    disabled: bool,
    help: Option<String>,
    on_press: F,
}

impl<F: Fn(&mut State, &mut Tx) + 'static> ActionLink<F> {
    fn new(label: impl Into<String>, on_press: F) -> Self {
        Self {
            label: label.into(),
            a11y_label: None,
            subtle: false,
            disabled: false,
            help: None,
            on_press,
        }
    }

    fn a11y_label(mut self, label: impl Into<String>) -> Self {
        self.a11y_label = Some(label.into());
        self
    }

    fn subtle(mut self) -> Self {
        self.subtle = true;
        self
    }

    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    fn help(mut self, tip: impl Into<String>) -> Self {
        self.help = Some(tip.into());
        self
    }

    fn build(self, k: &Kit) -> El {
        let font = if self.subtle {
            k.ty.text_xsmall
        } else {
            k.ty.text_small
        };
        let color = if self.disabled || self.subtle {
            k.c.text_faint
        } else {
            k.c.text_muted
        };
        let a11y = self.a11y_label.unwrap_or_else(|| self.label.clone());
        let len = self.label.len();
        let base = text(self.label.clone())
            .font(font)
            .color(color)
            .role("button")
            .label(a11y);
        if self.disabled {
            return base.disabled(true);
        }
        let mut link = Link::new(0..len, self.label).hover(
            LinkPaint::new()
                .color(k.c.text_base)
                .underline(k.c.text_base),
        );
        if let Some(tip) = self.help {
            link = link.help(tip);
        }
        let on_press = self.on_press;
        base.link(link)
            .on_link(move |s: &mut State, _, tx| on_press(s, tx))
    }
}

fn copy_log_link(k: &Kit, subtle: bool, log: &Option<String>) -> Option<El> {
    log.clone().map(|log| {
        let mut link = ActionLink::new("Copy log", move |_, tx| tx.copy(&log));
        if subtle {
            link = link.subtle();
        }
        link.build(k)
    })
}

fn group_by<'a, T>(
    items: impl IntoIterator<Item = &'a T>,
    key: impl Fn(&'a T) -> &'a str,
) -> Vec<(&'a str, Vec<&'a T>)> {
    let mut groups: Vec<(&'a str, Vec<&'a T>)> = Vec::new();
    for item in items {
        let name = key(item);
        if let Some((_, list)) = groups.iter_mut().find(|(existing, _)| *existing == name) {
            list.push(item);
        } else {
            groups.push((name, vec![item]));
        }
    }
    groups
}

fn hairline(k: &Kit) -> El {
    el().w_full().h(1.0).fill(k.c.border_muted)
}

fn section(k: &Kit, title: &str, trailing: Option<El>, body: El) -> El {
    col()
        .w_full()
        .child(
            row()
                .w_full()
                .pb(8.0)
                .center_y()
                .gap(12.0)
                .child(
                    text(title.to_owned())
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .grow(1.0),
                )
                .children(trailing),
        )
        .child(hairline(k))
        .child(body)
}

fn divided_rows(k: &Kit, rows: Vec<El>) -> El {
    let mut list = col().w_full();
    for (i, line) in rows.into_iter().enumerate() {
        if i > 0 {
            list = list.child(hairline(k));
        }
        list = list.child(line);
    }
    list
}

fn inset(k: &Kit, rows: Vec<El>) -> El {
    row()
        .w_full()
        .items_stretch()
        .pl(2.0)
        .py(4.0)
        .gap(16.0)
        .child(el().w(1.0).fill(k.c.border_base))
        .child(col().grow(1.0).min_w(0.0).gap(10.0).children(rows))
}

fn labeled_row(k: &Kit, label: &str, hint: Option<&str>, shrink: bool, control: El) -> El {
    let hint = hint.map(|h| {
        text(h.to_owned())
            .font(k.ty.text_small)
            .color(k.c.text_muted)
            .wrap()
    });
    let mut text_col = col().grow(1.0).min_w(0.0).gap(2.0);
    if shrink {
        text_col = text_col.shrink();
    }
    row()
        .w_full()
        .py(10.0)
        .min_h(42.0)
        .center_y()
        .gap(16.0)
        .child(
            text_col
                .child(
                    text(label.to_owned())
                        .font(k.ty.ui)
                        .color(k.c.text_base)
                        .wrap(),
                )
                .children(hint),
        )
        .child(control)
}

fn setting_row(k: &Kit, label: &str, hint: Option<&str>, control: El) -> El {
    labeled_row(k, label, hint, false, control)
}

fn switch_setting(
    k: &Kit,
    label: &'static str,
    hint: &str,
    on: bool,
    toggle: fn(&mut Settings),
) -> El {
    let switch = Switch::new(on)
        .hide_label()
        .label(label)
        .on_toggle(move |s: &mut State| s.change_settings(toggle))
        .build(k);
    setting_row(k, label, Some(hint), switch)
}

fn wide_row(k: &Kit, label: &str, hint: Option<&str>, control: El) -> El {
    labeled_row(k, label, hint, true, row().justify_end().child(control))
}

fn entity_row(info: El, controls: El) -> El {
    row()
        .w_full()
        .py(11.0)
        .min_h(44.0)
        .center_y()
        .gap(14.0)
        .child(info)
        .child(controls)
}

fn inline_row(info: El, actions: El) -> El {
    row()
        .w_full()
        .min_h(30.0)
        .center_y()
        .gap(12.0)
        .child(info)
        .child(actions)
}
