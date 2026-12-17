use rune::{El, col};
use rune_kit::{Kit, NumberField, Placement};

use super::{DEFAULT_MODEL, accounts, missing_model, section, setting_row, wide_row};
use crate::app::{SettingsPage, State};
use crate::view::model_selector::{ModelOption, ModelSelector, model_options};

pub(super) fn models(s: &State, page: &SettingsPage, k: &'static Kit, layer: &mut Vec<El>) -> El {
    let defaults = col()
        .w_full()
        .pt(4.0)
        .child(context_window(page, k))
        .child(background_model(s, page, k, layer));
    let (providers, add) = accounts::providers(s, page, k, layer);
    col()
        .w_full()
        .gap(28.0)
        .child(section(k, "Defaults", None, defaults))
        .child(section(k, "Providers", add, providers.pt(14.0)))
}

fn context_window(page: &SettingsPage, k: &Kit) -> El {
    let limit = page.settings.as_ref().and_then(|v| v.context_window_limit);
    let mut field = NumberField::new(&page.context_window)
        .label("Context window limit")
        .controlled_value(limit.map(f64::from))
        .integer()
        .grouping_separator(Some(','))
        .range(1.0..=f64::from(u32::MAX))
        .step(1_000.0)
        .width(Some(180.0))
        .placeholder("Model default")
        .on_edit_opt(|s: &mut State| s.settings_page_mut().map(|p| &mut p.context_window))
        .on_commit(|s: &mut State, value| {
            s.change_settings(|v| v.context_window_limit = value.map(|n| n as u32));
        });
    if limit.is_some() {
        field = field.suffix("tokens");
    }
    wide_row(
        k,
        "Context window limit",
        Some(
            "Sets the window for custom models and caps built-in models. Clear to use pi’s settings.",
        ),
        field.build(k),
    )
}

fn background_model(s: &State, page: &SettingsPage, k: &Kit, layer: &mut Vec<El>) -> El {
    let current = page
        .settings
        .as_ref()
        .and_then(|v| v.sidecar_model.as_deref());
    let default_id = s.catalog.default_model();
    let default_label = default_id
        .map(|id| format!("{} (default)", s.catalog.label(id)))
        .unwrap_or_else(|| "Default model".to_owned());
    let mut options =
        vec![ModelOption::new(DEFAULT_MODEL, default_label).mark(default_id.map(str::to_owned))];
    if let Some(models) = s.catalog.ready() {
        options.extend(model_options(models, false));
    }
    let picker = ModelSelector::new("sidecar", &page.model, &options, |s: &mut State| {
        s.settings_page_mut().map(|p| &mut p.model)
    })
    .label("Background model")
    .current_model(Some(current.unwrap_or(DEFAULT_MODEL)))
    .mark_model(current.or(default_id))
    .placeholder(missing_model(s, current))
    .placement(Placement::BottomEnd)
    .on_choose_model(|s: &mut State, id, _| {
        let model = (id != DEFAULT_MODEL).then(|| id.to_owned());
        s.change_settings(|v| v.sidecar_model = model);
    })
    .build(k, layer);
    setting_row(
        k,
        "Background model",
        Some("Names chats and cleans up dictation."),
        picker,
    )
}
