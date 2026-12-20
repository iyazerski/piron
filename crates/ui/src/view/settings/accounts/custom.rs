use rune::{El, Tx, col, el, row, text};
use rune_kit::{
    Button, ButtonVariant, Kit, Placement, Select, SelectAppearance, SelectOption, Switch,
    TextArea, TextInput,
};

use super::super::{ActionLink, CONTROL, hairline, inline_row, inset, line, wide_row};
use crate::app::{CustomProviderForm, EndpointForm, SettingsPage, State};
use crate::view::icons;
use crate::view::widgets::busy;

const API_OPTIONS: [(&str, &str, &str); 4] = [
    (
        "openai-completions",
        "OpenAI Chat",
        "https://api.example.com/v1",
    ),
    (
        "openai-responses",
        "OpenAI Responses",
        "https://api.example.com/openai/v1",
    ),
    (
        "anthropic-messages",
        "Anthropic",
        "https://api.example.com/anthropic",
    ),
    (
        "google-generative-ai",
        "Google",
        "https://api.example.com/v1beta",
    ),
];

fn custom_form(s: &mut State) -> &mut CustomProviderForm {
    s.settings_state_mut()
        .expect("the custom provider form is on the settings or setup page")
        .accounts
        .custom_form
        .as_mut()
        .expect("the custom provider form is open")
}

pub(super) fn custom_provider_form(
    _page: &SettingsPage,
    form: &CustomProviderForm,
    k: &Kit,
    layer: &mut Vec<El>,
) -> El {
    let busy_all = form.is_busy();
    let heading = if form.editing {
        let name = form.name.text.trim();
        if name.is_empty() {
            format!("Edit {}", form.id.text.trim())
        } else {
            format!("Edit {name}")
        }
    } else {
        "Custom provider".to_owned()
    };
    let cancel_top = ActionLink::new("Cancel", |s, _| s.close_custom_provider())
        .a11y_label("Cancel custom provider")
        .subtle()
        .disabled(busy_all)
        .build(k);
    let head = row()
        .w_full()
        .py(10.0)
        .min_h(44.0)
        .center_y()
        .gap(10.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text(heading).font(k.ty.ui_medium).color(k.c.text_base))
                .child(
                    text("Writes to pi’s models.json")
                        .font(k.ty.text_small)
                        .color(k.c.text_muted),
                ),
        )
        .child(cancel_top);

    let name_field = TextInput::new(&form.name)
        .label("Display name")
        .placeholder("LiteLLM")
        .width(Some(CONTROL))
        .disabled(busy_all)
        .on_edit(|s: &mut State| &mut custom_form(s).name)
        .on_change(|s: &mut State, _| s.sync_custom_provider_id())
        .on_submit(|s: &mut State, _| s.save_custom_provider())
        .build(k)
        .key("custom-provider-name");

    let id_field = TextInput::new(&form.id)
        .label("Provider ID")
        .placeholder("litellm")
        .width(Some(CONTROL))
        .disabled(busy_all || form.editing)
        .on_edit(|s: &mut State| &mut custom_form(s).id)
        .on_change(|s: &mut State, _| s.mark_custom_provider_id_edited())
        .on_submit(|s: &mut State, _| s.save_custom_provider())
        .build(k)
        .key("custom-provider-id");

    let raw_key = form.api_key.text.trim();
    let show_plain = raw_key.starts_with('$') || raw_key.starts_with('!');
    let mut key_input = TextInput::new(&form.api_key)
        .label("API key")
        .placeholder(if form.editing {
            "Leave blank to keep current key"
        } else {
            "sk-... or $ENV_VAR"
        })
        .width(Some(CONTROL))
        .disabled(busy_all)
        .on_edit(|s: &mut State| &mut custom_form(s).api_key)
        .on_change(|s: &mut State, _| s.clear_custom_provider_error())
        .on_submit(|s: &mut State, _| s.save_custom_provider());
    if !show_plain {
        key_input = key_input.secure();
    }
    let key_hint = if form.editing {
        if form.has_models_json_key {
            "Stored in models.json. Replace with a key to move to auth.json."
        } else {
            "Leave blank to keep the current key in auth.json."
        }
    } else {
        "Keys save to auth.json. $VAR and !command stay in models.json."
    };

    let bearer = Switch::new(form.auth_header)
        .hide_label()
        .label("Send Authorization: Bearer header")
        .disabled(busy_all)
        .on_toggle(|s: &mut State| {
            let next = s
                .settings_state()
                .and_then(|p| p.accounts.custom_form.as_ref())
                .is_some_and(|f| !f.auth_header);
            s.set_custom_auth_header(next);
        })
        .build(k)
        .key("custom-provider-auth-header");

    let mut fields = col()
        .w_full()
        .child(wide_row(k, "Name", None, name_field))
        .child(wide_row(
            k,
            "Provider ID",
            Some("Letters, numbers, _, and -."),
            id_field,
        ))
        .child(wide_row(
            k,
            "API key",
            Some(key_hint),
            key_input.build(k).key("custom-provider-key"),
        ))
        .child(wide_row(
            k,
            "Bearer header",
            Some("Send the API key as Authorization: Bearer (for gateways like Bifrost)."),
            bearer,
        ));

    let multi = form.endpoints.len() > 1;
    for (index, endpoint) in form.endpoints.iter().enumerate() {
        fields = fields
            .child(hairline(k))
            .child(endpoint_rows(index, endpoint, multi, busy_all, k, layer));
    }

    let add_endpoint = row().w_full().py(6.0).child(
        Button::new("Add endpoint")
            .icon(&icons::PLUS)
            .variant(ButtonVariant::GhostMuted)
            .disabled(busy_all)
            .on_press(|s: &mut State, tx: &mut Tx| {
                s.add_custom_endpoint();
                tx.scroll_into_view("custom-provider-form");
            })
            .build(k)
            .key("custom-provider-add-endpoint"),
    );

    let mut rows = vec![fields, add_endpoint];
    if let Some(why) = &form.error {
        rows.push(row().w_full().child(line(k, why.clone(), k.c.danger.fg)));
    }
    rows.push(form_footer(form, k));

    col()
        .w_full()
        .key("custom-provider-form")
        .child(head)
        .child(inset(k, rows))
}

fn endpoint_rows(
    index: usize,
    endpoint: &EndpointForm,
    multi: bool,
    busy_all: bool,
    k: &Kit,
    layer: &mut Vec<El>,
) -> El {
    let options: Vec<SelectOption> = API_OPTIONS
        .iter()
        .map(|(id, label, _)| SelectOption::new(*id, *label))
        .collect();
    let placeholder = API_OPTIONS
        .iter()
        .find(|(id, _, _)| *id == endpoint.api)
        .map_or("https://api.example.com/v1", |(_, _, url)| *url);

    let api_select = Select::options(format!("custom-endpoint-api-{index}"), options)
        .appearance(SelectAppearance::Field)
        .label(format!("Endpoint {} API", index + 1))
        .current(Some(&endpoint.api))
        .width(CONTROL)
        .placement(Placement::BottomStart)
        .disabled(busy_all || endpoint.fetching)
        .open_state(&endpoint.api_picker, move |s: &mut State| {
            &mut custom_form(s).endpoints[index].api_picker
        })
        .on_choose(move |s: &mut State, api, _| s.set_custom_endpoint_api(index, api))
        .build(k, layer);

    let url_field = TextInput::new(&endpoint.base_url)
        .label(format!("Endpoint {} base URL", index + 1))
        .placeholder(placeholder)
        .width(Some(CONTROL))
        .disabled(busy_all || endpoint.fetching)
        .on_edit(move |s: &mut State| &mut custom_form(s).endpoints[index].base_url)
        .on_change(|s: &mut State, _| s.clear_custom_provider_error())
        .on_submit(|s: &mut State, _| s.save_custom_provider())
        .build(k)
        .key(format!("custom-endpoint-url-{index}"));

    let models_field = TextArea::new(&endpoint.models)
        .label(format!("Endpoint {} models", index + 1))
        .placeholder("gpt-4o\nclaude-sonnet-4")
        .width(Some(CONTROL))
        .auto_grow(2, 6)
        .return_inserts_newline(true)
        .disabled(busy_all || endpoint.fetching)
        .on_edit(move |s: &mut State| &mut custom_form(s).endpoints[index].models)
        .on_change(|s: &mut State, _| s.clear_custom_provider_error())
        .build(k)
        .key(format!("custom-endpoint-models-{index}"));

    let fetch = if endpoint.fetching {
        row().center_y().gap(6.0).child(busy(12.0, k)).child(
            text("Fetching…")
                .font(k.ty.text_xsmall)
                .color(k.c.text_muted),
        )
    } else {
        row().child(
            ActionLink::new("Fetch models", move |s, _| {
                s.fetch_custom_endpoint_models(index);
            })
            .disabled(busy_all || endpoint.base_url.text.trim().is_empty())
            .build(k),
        )
    };

    let models_control =
        col().w(CONTROL).gap(6.0).child(models_field).child(
            row().w_full().center_y().gap(8.0).child(fetch).children(
                endpoint.error.as_deref().map(|err| {
                    text(err)
                        .font(k.ty.text_xsmall)
                        .color(k.c.danger.fg)
                        .wrap()
                        .grow(1.0)
                        .min_w(0.0)
                }),
            ),
        );

    let mut block = col().w_full().pt(4.0);
    if multi {
        let remove = ActionLink::new("Remove", move |s, _| s.remove_custom_endpoint(index))
            .subtle()
            .disabled(busy_all)
            .build(k);
        block = block.child(
            row()
                .w_full()
                .py(6.0)
                .center_y()
                .child(
                    text(format!("Endpoint {}", index + 1))
                        .font(k.ty.text_xsmall)
                        .color(k.c.text_muted)
                        .grow(1.0),
                )
                .child(remove),
        );
    }

    block
        .child(wide_row(k, "API", None, api_select))
        .child(wide_row(k, "Base URL", None, url_field))
        .child(wide_row(
            k,
            "Models",
            Some("One model ID per line, or fetch from the endpoint."),
            models_control,
        ))
}

fn form_footer(form: &CustomProviderForm, k: &Kit) -> El {
    if form.removing {
        return inline_row(
            line(k, "Removing provider…".to_owned(), k.c.text_muted),
            busy(16.0, k),
        );
    }
    if form.saving {
        return inline_row(
            line(k, "Saving provider…".to_owned(), k.c.text_muted),
            busy(16.0, k),
        );
    }
    if form.confirm_remove {
        let cancel = ActionLink::new("Cancel", |s, _| s.cancel_remove_custom_provider())
            .subtle()
            .build(k);
        let confirm = Button::new("Remove provider")
            .variant(ButtonVariant::Outline)
            .on_press(State::remove_custom_provider)
            .build(k)
            .key("custom-provider-remove-confirm");
        return inline_row(
            line(
                k,
                "Remove this provider from models.json?".to_owned(),
                k.c.danger.fg,
            ),
            row().center_y().gap(12.0).child(cancel).child(confirm),
        );
    }

    let left = if form.editing {
        ActionLink::new("Remove", |s, _| s.ask_remove_custom_provider())
            .subtle()
            .build(k)
            .key("custom-provider-remove")
    } else {
        el().grow(1.0)
    };
    let cancel = ActionLink::new("Cancel", |s, _| s.close_custom_provider())
        .subtle()
        .build(k);
    let can_submit = !form.id.text.trim().is_empty()
        && (form.editing || !form.api_key.text.trim().is_empty())
        && form
            .endpoints
            .iter()
            .all(|ep| !ep.base_url.text.trim().is_empty() && !ep.models.text.trim().is_empty());
    let label = if form.editing {
        "Save provider"
    } else {
        "Add provider"
    };
    let submit = Button::new(label)
        .variant(ButtonVariant::Neutral)
        .disabled(!can_submit)
        .on_press(State::save_custom_provider)
        .build(k)
        .key("custom-provider-submit");
    inline_row(left, row().center_y().gap(12.0).child(cancel).child(submit))
}
