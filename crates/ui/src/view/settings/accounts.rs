mod sign_in;

use rune::{El, Tx, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, Combobox, ComboboxOption, Kit, Placement};

use super::{
    ActionLink, CONTROL, divided_rows, failed, group_by, loading, section, toggle_grid,
    toggle_item, two_col_grid,
};
use crate::app::{Catalog, SettingsPage, State};
use crate::data::{Account, Model};
use crate::view::icons;
use crate::view::widgets::{self, busy};
use sign_in::{pending_provider, sign_in_button};

const MODEL_GRID_COLS: usize = 2;
const MODEL_GRID_VISIBLE_ROWS: usize = 5;
/// Five 32 pt rows with their 2 pt gaps, plus half of the sixth row so a long
/// model grid visibly continues alongside its scrollbar.
const MODEL_GRID_MAX_HEIGHT: f32 = MODEL_GRID_VISIBLE_ROWS as f32 * 34.0 + 16.0;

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
    let sections = provider_sections(s, page, list, k);
    if sections.is_empty() {
        let body = match page.accounts.chosen() {
            Some(chosen) => pending_provider(page, chosen, k),
            None => empty_providers(page, list, k, layer),
        };
        return (body, None);
    }
    // Sections with their models run long, so adding one starts at the top of the list.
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
    let body = col()
        .w_full()
        .gap(24.0)
        .children(pending)
        .child(divided_rows(k, sections).gap(18.0));
    (body, add)
}

fn provider_sections(s: &State, page: &SettingsPage, list: &[Account], k: &Kit) -> Vec<El> {
    let models = s.catalog.ready();
    let by_provider = models.map_or_else(Vec::new, |models| group_by(models, provider_of));
    let mut providers: Vec<&str> = list
        .iter()
        .filter(|a| a.source.is_some())
        .map(|a| a.provider.as_str())
        .collect();
    for (provider, _) in &by_provider {
        if !providers.contains(provider) {
            providers.push(provider);
        }
    }
    providers.sort_by_cached_key(|p| page.accounts.name(p).to_lowercase());

    let picked = page
        .settings
        .as_ref()
        .map_or(&[][..], |v| v.chat_models.as_slice());
    let offered = |id: &str| picked.is_empty() || picked.iter().any(|m| m == id);
    let total_offered = models
        .unwrap_or_default()
        .iter()
        .filter(|m| offered(&m.id))
        .count();

    providers
        .into_iter()
        .map(|provider| {
            let account = list
                .iter()
                .find(|a| a.provider == provider && a.source.is_some());
            let hint = account.and_then(credentials_hint);
            let trailing = account.and_then(|a| sign_out_control(page, a, k));
            let items = by_provider
                .iter()
                .find(|(p, _)| *p == provider)
                .map_or(&[][..], |(_, items)| items.as_slice());
            let enabled = items.iter().filter(|m| offered(&m.id)).count();

            let note = |says: String| {
                row().w_full().py(8.0).child(
                    text(says)
                        .font(k.ty.text_small)
                        .color(k.c.text_muted)
                        .wrap(),
                )
            };
            let list_el = if let Catalog::Failed(why) = &s.catalog {
                note(format!("Couldn't load pi's models: {why}"))
            } else if models.is_none() {
                loading(k)
            } else if items.is_empty() {
                note("pi offers no models from this provider.".to_owned())
            } else {
                let toggles: Vec<El> = items
                    .iter()
                    .map(|m| {
                        let on = offered(&m.id);
                        let name = s.catalog.label(&m.id);
                        let id = m.id.clone();
                        // The picker can't be empty, and an empty list offers every model.
                        let locked = on && total_offered == 1;
                        toggle_item(
                            k,
                            name,
                            format!("Show {name} in the chat model picker"),
                            on,
                            locked,
                            move |s: &mut State| s.toggle_chat_model(&id),
                        )
                        .key(m.id.clone())
                    })
                    .collect();
                let grid = toggle_grid(toggles);
                if items.len() > MODEL_GRID_VISIBLE_ROWS * MODEL_GRID_COLS {
                    let key = format!("chat-models-scroll-{provider}");
                    widgets::visible_scroll_bar(k, key, MODEL_GRID_MAX_HEIGHT, grid)
                } else {
                    grid
                }
            };

            let sub_header = row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text("Shown in the chat model picker")
                        .font(k.ty.text_xsmall)
                        .color(k.c.text_muted)
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .children((!items.is_empty()).then(|| {
                    text(format!("{enabled} of {}", items.len()))
                        .font(k.ty.text_xsmall)
                        .color(k.c.text_faint)
                }));

            let body = col()
                .w_full()
                .gap(12.0)
                .pt(4.0)
                .children(limits(page, provider, k))
                .child(sub_header)
                .child(list_el);

            provider_section(page, provider, hint, trailing, body, k)
                .key(format!("provider-{provider}"))
        })
        .collect()
}

fn provider_section(
    page: &SettingsPage,
    provider: &str,
    meta: Option<String>,
    trailing: Option<El>,
    body: El,
    k: &Kit,
) -> El {
    let head_left = row()
        .grow(1.0)
        .min_w(0.0)
        .center_y()
        .gap(8.0)
        .child(provider_mark(provider, k))
        .child(
            text(page.accounts.name(provider).to_owned())
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .truncate(),
        )
        .children(meta.map(|h| {
            row()
                .center_y()
                .gap(6.0)
                .child(text("·").font(k.ty.text_xsmall).color(k.c.text_faint))
                .child(
                    text(h)
                        .font(k.ty.text_xsmall)
                        .color(k.c.text_faint)
                        .truncate(),
                )
        }));
    col()
        .w_full()
        .child(
            row()
                .w_full()
                .pb(6.0)
                .center_y()
                .gap(12.0)
                .child(head_left)
                .children(trailing),
        )
        .child(body)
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

fn limits(page: &SettingsPage, provider: &str, k: &Kit) -> Option<El> {
    let limits = page
        .accounts
        .quota
        .get(provider)
        .filter(|q| !q.is_empty())?;
    let now = chrono::Utc::now();
    let cards: Vec<El> = limits
        .iter()
        .map(|w| super::details::limit(w, now, k).grow(1.0).min_w(0.0))
        .collect();
    if cards.len() == 1 {
        return Some(col().w_full().pb(4.0).children(cards));
    }
    Some(two_col_grid(cards, 12.0, 18.0).pb(4.0))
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
