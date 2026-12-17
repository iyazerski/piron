mod sign_in;

use rune::{El, Tx, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, Combobox, ComboboxOption, Kit, Placement, Switch};

use super::{ActionLink, CONTROL, details, divided_rows, failed, group_by, loading, section};
use crate::app::{Catalog, SettingsPage, State};
use crate::data::{Account, Model};
use crate::view::icons;
use crate::view::widgets::{self, busy};
use sign_in::{pending_provider, sign_in_button};

const PROVIDER_RAIL_WIDTH: f32 = 192.0;
const MODEL_ROWS: usize = 8;
const MODEL_ROW_HEIGHT: f32 = 32.0;

const FEATURED_PROVIDERS: [&str; 4] = ["openai", "anthropic", "google", "github-copilot"];
const GOOGLE_OAUTH_PROVIDER: &str = "google-ai-ultra";

struct FeaturedAccount<'a> {
    provider: &'a str,
    oauth: Option<&'a str>,
    api_key: Option<&'a str>,
}

fn featured_accounts(list: &[Account]) -> Vec<FeaturedAccount<'_>> {
    let find = |id: &str| list.iter().find(|a| a.provider == id);
    FEATURED_PROVIDERS
        .iter()
        .filter_map(|&id| {
            // pi keeps Google API keys under `google` and Google AI Ultra OAuth under
            // `google-ai-ultra`; pair them on one row in the start guide until either connects.
            if id == "google" {
                let api = find("google");
                let ultra = find(GOOGLE_OAUTH_PROVIDER);
                if api.is_some_and(|a| a.source.is_some())
                    || ultra.is_some_and(|a| a.source.is_some())
                {
                    return None;
                }
                let oauth = ultra
                    .filter(|a| a.oauth)
                    .or_else(|| api.filter(|a| a.oauth))
                    .map(|a| a.provider.as_str());
                let api_key = api.filter(|a| a.api_key).map(|a| a.provider.as_str());
                let provider = api.or(ultra)?.provider.as_str();
                return (oauth.is_some() || api_key.is_some()).then_some(FeaturedAccount {
                    provider,
                    oauth,
                    api_key,
                });
            }
            let account = find(id).filter(|a| a.source.is_none())?;
            Some(FeaturedAccount {
                provider: account.provider.as_str(),
                oauth: account.oauth.then_some(account.provider.as_str()),
                api_key: account.api_key.then_some(account.provider.as_str()),
            })
        })
        .collect()
}

pub(in crate::view) fn accounts_section(
    page: &SettingsPage,
    k: &'static Kit,
    layer: &mut Vec<El>,
) -> El {
    let list = match &page.accounts.list {
        None => return loading(k),
        Some(Err(why)) => return failed(k, format!("Couldn't list pi's providers: {why}")),
        Some(Ok(list)) => list,
    };
    let mut connected = list.iter().filter(|a| a.source.is_some()).peekable();
    let has_connected = connected.peek().is_some();
    let featured = featured_accounts(list);
    let pending = page.accounts.chosen().map(|c| pending_provider(page, c, k));
    let choosing = pending.is_some();

    let mut out = col().w_full().gap(24.0).children(pending);
    if has_connected {
        let add = (!choosing && featured.is_empty()).then(|| {
            provider_picker(
                page,
                list,
                &[],
                "Add provider",
                Placement::BottomEnd,
                k,
                layer,
            )
        });
        let rows = connected
            .map(|a| {
                provider_head_row(
                    page,
                    &a.provider,
                    credentials_hint(a),
                    sign_out_control(page, a, k),
                    k,
                )
                .key(format!("provider-{}", a.provider))
            })
            .collect();
        out = out.child(section(
            k,
            "Connected providers",
            add,
            divided_rows(k, rows),
        ));
    }

    if !choosing {
        if !featured.is_empty() {
            let featured_ids: Vec<&str> = featured
                .iter()
                .flat_map(|row| {
                    [row.provider]
                        .into_iter()
                        .chain(row.oauth)
                        .chain(row.api_key)
                })
                .collect();
            let has_others = list
                .iter()
                .any(|a| a.source.is_none() && !featured_ids.contains(&a.provider.as_str()));
            let more = has_others.then(|| {
                provider_picker(
                    page,
                    list,
                    &featured_ids,
                    "Other providers",
                    Placement::BottomStart,
                    k,
                    layer,
                )
            });
            let rows = featured
                .iter()
                .map(|a| featured_provider_row(page, a, k))
                .collect();
            let body = col()
                .w_full()
                .gap(12.0)
                .child(divided_rows(k, rows))
                .children(more.map(|picker| row().child(picker)));
            if has_connected {
                out = out.child(section(k, "Add a provider", None, body));
            } else {
                out = out.child(body);
            }
        } else if !has_connected {
            out = out.child(empty_providers(page, list, k, layer));
        }
    }

    out
}

fn featured_provider_row(page: &SettingsPage, account: &FeaturedAccount<'_>, k: &Kit) -> El {
    let key_variant = if account.oauth.is_some() {
        ButtonVariant::Outline
    } else {
        ButtonVariant::Neutral
    };
    let oauth = account.oauth.map(|id| {
        sign_in_button(
            "Sign in",
            ButtonVariant::Neutral,
            Some(id.to_owned()),
            false,
            k,
        )
    });
    let key = account
        .api_key
        .map(|id| sign_in_button("Use API key", key_variant, Some(id.to_owned()), true, k));
    let actions = row().center_y().gap(8.0).children(key).children(oauth);
    provider_head_row(page, account.provider, None, Some(actions), k)
        .key(format!("featured-provider-{}", account.provider))
}

pub(super) fn providers(
    s: &State,
    page: &SettingsPage,
    k: &'static Kit,
    layer: &mut Vec<El>,
) -> (El, Option<El>) {
    let list = match &page.accounts.list {
        None => return (loading(k), None),
        Some(Err(why)) => {
            return (
                failed(k, format!("Couldn't list pi's providers: {why}")),
                None,
            );
        }
        Some(Ok(list)) => list,
    };
    let Some(panel) = provider_panel(s, page, list, k) else {
        let body = match page.accounts.chosen() {
            Some(chosen) => pending_provider(page, chosen, k),
            None => empty_providers(page, list, k, layer),
        };
        return (body, None);
    };
    let pending = page.accounts.chosen().map(|c| pending_provider(page, c, k));
    let add = pending.is_none().then(|| {
        provider_picker(
            page,
            list,
            &[],
            "Add provider",
            Placement::BottomEnd,
            k,
            layer,
        )
    });
    let body = col().w_full().gap(14.0).children(pending).child(panel);
    (body, add)
}

fn provider_panel(s: &State, page: &SettingsPage, list: &[Account], k: &Kit) -> Option<El> {
    let accounts = &page.accounts;
    let models = s.catalog.ready();
    let mut groups = group_by(models.unwrap_or_default(), provider_of);
    // Keep signed-in providers visible even before their models arrive.
    for account in list.iter().filter(|a| a.source.is_some()) {
        if !groups.iter().any(|(id, _)| *id == account.provider) {
            groups.push((&account.provider, Vec::new()));
        }
    }
    groups.sort_by_cached_key(|(id, _)| accounts.name(id).to_lowercase());
    let (provider, items) = groups
        .iter()
        .find(|(id, _)| Some(*id) == accounts.selected.as_deref())
        .or_else(|| groups.first())?;
    let account = list
        .iter()
        .find(|a| a.provider == *provider && a.source.is_some());
    let picked = page
        .settings
        .as_ref()
        .map_or(&[][..], |v| v.chat_models.as_slice());
    let offered = |m: &Model| picked.is_empty() || picked.contains(&m.id);

    let head = provider_head_row(
        page,
        provider,
        account.and_then(credentials_hint),
        account.and_then(|a| sign_out_control(page, a, k)),
        k,
    );
    let now = chrono::Utc::now();
    let limits = accounts
        .quota
        .get(*provider)
        .into_iter()
        .flatten()
        .map(|window| details::limit(window, now, k, k.c.success.fg).pb(12.0));
    let detail = col()
        .key(format!("provider-detail-{provider}"))
        .w_full()
        .px(16.0)
        .pt(2.0)
        .pb(12.0)
        .child(head)
        .children(limits)
        .child(model_picker(&s.catalog, provider, items, offered, k));

    let panel = if groups.len() == 1 {
        detail
    } else {
        let rows = groups.iter().map(|(id, items)| {
            let count = models.map(|_| items.iter().filter(|m| offered(m)).count());
            provider_button(page, id, id == provider, count, k)
        });
        provider_split(rows, detail, k)
    };
    Some(
        panel
            .radius(k.radius.lg)
            .fill(k.c.layer_01)
            .border(1.0, k.c.border_muted)
            .border_layout(),
    )
}

fn provider_split(rows: impl Iterator<Item = El>, detail: El, k: &Kit) -> El {
    let stacked = rune::memo::layout_with("provider-panel", |rect| {
        rect[2] < PROVIDER_RAIL_WIDTH + 290.0
    })
    .unwrap_or(false);
    // Stretch the rail to the card, not the height of its scrollable list.
    let rail = col()
        .key("provider-rail")
        .fill(k.c.layer_01.mix(k.c.bg_deep, 0.15))
        .border_layout()
        .child(
            col()
                .key("model-providers")
                .w_full()
                .padding(7.0)
                .gap(3.0)
                .max_h(if stacked { 170.0 } else { 388.0 })
                .scroll(rune::ScrollSpec::default())
                .children(rows),
        );
    let r = k.radius.lg - 1.0;
    let split = if stacked {
        col()
            .child(
                rail.w_full()
                    .corners([r, r, 0.0, 0.0])
                    .border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_muted),
            )
            .child(detail)
    } else {
        row()
            .items_stretch()
            .child(
                rail.w(PROVIDER_RAIL_WIDTH)
                    .corners([r, 0.0, 0.0, r])
                    .border_sides([0.0, 1.0, 0.0, 0.0], k.c.border_muted),
            )
            .child(detail.grow(1.0).min_w(0.0))
    };
    split.key("provider-panel").w_full()
}

fn provider_button(
    page: &SettingsPage,
    provider: &str,
    selected: bool,
    count: Option<usize>,
    k: &Kit,
) -> El {
    let name = page.accounts.name(provider);
    // The most depleted window is the one most likely to block the next chat.
    let quota = page
        .accounts
        .quota
        .get(provider)
        .into_iter()
        .flatten()
        .filter(|w| w.used.is_finite())
        .max_by(|a, b| a.used.total_cmp(&b.used));
    let summary = count.map(|n| format!("{n} in chat")).unwrap_or_default();
    let mut label = if summary.is_empty() {
        name.to_owned()
    } else {
        format!("{name}, {summary}")
    };
    let mut info = row().w_full().center_y().child(
        text(summary)
            .font(k.ty.text_xsmall)
            .color(k.c.text_muted)
            .grow(1.0)
            .truncate(),
    );
    if let Some(window) = quota {
        let percent = format!("{:.1}%", window.used * 100.0);
        label.push_str(&format!(", {}: {percent} used", window.label));
        info = info.child(text(percent).font(k.ty.text_xsmall).color(k.c.text_muted));
    }
    let (font, color) = if selected {
        (k.ty.ui_medium, k.c.text_base)
    } else {
        (k.ty.ui, k.c.icon_base)
    };
    let mut button = col()
        .w_full()
        .px(10.0)
        .py(11.0)
        .gap(5.0)
        .radius(k.radius.md)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(provider_mark(provider, k))
                .child(
                    text(name.to_owned())
                        .font(font)
                        .color(color)
                        .grow(1.0)
                        .truncate(),
                ),
        )
        .children((count.is_some() || quota.is_some()).then_some(info))
        .children(quota.map(|w| details::quota_meter(w, k, 3.0, k.c.success.fg)));
    if selected {
        button = button.fill(k.c.layer_02);
    }
    let id = provider.to_owned();
    k.interactive(button)
        .key(format!("provider-{provider}"))
        .role("button")
        .checked(selected)
        .label(label.clone())
        .help(label)
        .focusable(true)
        .focus_ring(2.0, 2.0, k.c.border_focus)
        .on_press(move |s: &mut State| {
            if let Some(page) = s.settings_page_mut() {
                page.accounts.selected = Some(id.clone());
            }
        })
}

fn model_picker(
    catalog: &Catalog,
    provider: &str,
    items: &[&Model],
    offered: impl Fn(&Model) -> bool,
    k: &Kit,
) -> El {
    let models = match catalog {
        Catalog::Failed(why) => return failed(k, format!("Couldn't load pi's models: {why}")),
        Catalog::Unloaded | Catalog::Loading { .. } => return loading(k),
        Catalog::Ready(_) if items.is_empty() => {
            return failed(k, "pi offers no models from this provider.".into());
        }
        Catalog::Ready(ready) => &ready.models,
    };
    // Only the last model across all providers is locked.
    let last = models.iter().filter(|m| offered(m)).nth(1).is_none();
    let enabled = items.iter().filter(|m| offered(m)).count();
    let rows = items.iter().map(|m| {
        let on = offered(m);
        model_row(k, m, on, on && last)
    });
    let list = col().w_full().children(rows);
    let list = if items.len() > MODEL_ROWS {
        // Leave half a row visible to hint that the list continues.
        let height = (MODEL_ROWS as f32 + 0.5) * MODEL_ROW_HEIGHT;
        widgets::visible_scroll_bar(k, format!("chat-models-scroll-{provider}"), height, list)
    } else {
        list
    };
    col()
        .w_full()
        .gap(4.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text("Chat model picker")
                        .font(k.ty.text_xsmall)
                        .color(k.c.text_muted)
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(format!("{enabled} of {}", items.len()))
                        .font(k.ty.text_xsmall)
                        .color(k.c.text_muted),
                ),
        )
        .child(list)
}

fn model_row(k: &Kit, model: &Model, on: bool, locked: bool) -> El {
    let name = model
        .label
        .as_deref()
        .unwrap_or_else(|| crate::labels::short_model(&model.id));
    let id = model.id.clone();
    let toggle = move |s: &mut State| s.toggle_chat_model(&id);
    let mut label = text(name.to_owned())
        .font(if on { k.ty.ui_medium } else { k.ty.ui })
        .color(if on { k.c.text_base } else { k.c.text_muted })
        .grow(1.0)
        .truncate()
        .help(name);
    if !locked {
        label = label
            .cursor(rune::Cursor::Pointer)
            .on_press(toggle.clone())
            .focusable(false);
    }
    row()
        .key(model.id.clone())
        .w_full()
        .h(MODEL_ROW_HEIGHT)
        .center_y()
        .gap(8.0)
        .child(label)
        .child(
            Switch::new(on)
                .hide_label()
                .label(format!("Show {name} in the chat model picker"))
                .disabled(locked)
                .on_toggle(toggle)
                .build(k),
        )
}

fn provider_head_row(
    page: &SettingsPage,
    provider: &str,
    hint: Option<String>,
    trailing: Option<El>,
    k: &Kit,
) -> El {
    let hint = hint.map(|h| text(h).font(k.ty.text_small).color(k.c.text_muted).wrap());
    row()
        .w_full()
        .py(10.0)
        .min_h(44.0)
        .center_y()
        .gap(10.0)
        .child(provider_mark(provider, k))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(page.accounts.name(provider).to_owned())
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .truncate(),
                )
                .children(hint),
        )
        .children(trailing)
}

fn provider_mark(provider: &str, k: &Kit) -> El {
    icon(icons::mark(provider), 18.0).color(k.c.icon_base)
}

fn provider_of(model: &Model) -> &str {
    model.id.split_once('/').map_or("Other", |(p, _)| p)
}

/// Where pi finds credentials outside its own sign-ins, which signing out can't remove.
fn credentials_hint(account: &Account) -> Option<String> {
    match (account.source.as_deref()?, &account.label) {
        ("stored", _) => None,
        (_, Some(label)) => Some(format!("From {label}")),
        ("models_json_key" | "models_json_command", None) => Some("From models.json".to_owned()),
        _ => None,
    }
}

fn sign_out_control(page: &SettingsPage, account: &Account, k: &Kit) -> Option<El> {
    let signing_out = page.accounts.signing_out.as_ref();
    if signing_out == Some(&account.provider) {
        return Some(busy(16.0, k));
    }
    if account.source.as_deref() != Some("stored") {
        return None;
    }
    let provider = account.provider.clone();
    Some(
        ActionLink::new("Sign out", move |s, _| s.sign_out(&provider))
            .subtle()
            .disabled(signing_out.is_some())
            .build(k),
    )
}

fn empty_providers(
    page: &SettingsPage,
    list: &[Account],
    k: &'static Kit,
    layer: &mut Vec<El>,
) -> El {
    let button = provider_picker(
        page,
        list,
        &[],
        "Add provider",
        Placement::BottomStart,
        k,
        layer,
    );
    col()
        .w_full()
        .py(16.0)
        .gap(12.0)
        .child(
            text("No providers yet. Add one to start chatting.")
                .font(k.ty.ui)
                .color(k.c.text_muted)
                .wrap(),
        )
        .child(row().child(button))
}

fn provider_picker(
    page: &SettingsPage,
    list: &[Account],
    exclude: &[&str],
    label: &str,
    placement: Placement,
    k: &'static Kit,
    layer: &mut Vec<El>,
) -> El {
    let accounts = &page.accounts;
    let options: Vec<ComboboxOption> = list
        .iter()
        .filter(|a| a.source.is_none() && !exclude.contains(&a.provider.as_str()))
        .map(|a| {
            let mut option = ComboboxOption::new(a.provider.clone(), a.name.clone());
            option.detail.clone_from(&a.provider);
            option
        })
        .collect();
    Combobox::new("provider", &accounts.picker, &options, |s: &mut State| {
        &mut s
            .settings_state_mut()
            .expect("the picker is on the settings or setup page")
            .accounts
            .picker
    })
    .label(label)
    .search_placeholder("Search providers")
    .trigger(
        Button::new(label)
            .icon(&icons::PLUS)
            .variant(ButtonVariant::Ghost)
            .expanded(accounts.picker.is_open())
            .build(k)
            .key("add-provider"),
    )
    .width(CONTROL)
    .placement(placement)
    .on_choose(|s: &mut State, id, tx: &mut Tx| {
        s.choose_provider(id);
        tx.scroll_into_view("provider-pending");
    })
    .build(k, layer)
}
