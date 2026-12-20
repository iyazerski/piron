mod custom;
mod sign_in;

use rune::{El, Key, KeyEvent, TextEdit, Tx, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, Kit, Placement, Popover, PopupItem, PopupList, TextInput};

use super::{
    ActionLink, CONTROL, details, divided_rows, failed, group_by, loading, section, selection,
};
use crate::app::{Catalog, SettingsPage, State};
use crate::data::{Account, Model};
use crate::view::icons;
use crate::view::widgets::busy;
use custom::custom_provider_form;
use sign_in::{pending_provider, sign_in_button};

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
    let pending = page
        .accounts
        .custom_form
        .as_ref()
        .map(|form| custom_provider_form(page, form, k, layer))
        .or_else(|| page.accounts.chosen().map(|c| pending_provider(page, c, k)));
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
            let more = provider_picker(
                page,
                list,
                &featured_ids,
                "Other providers",
                Placement::BottomStart,
                k,
                layer,
            );
            let rows = featured
                .iter()
                .map(|a| featured_provider_row(page, a, k))
                .collect();
            let body = col()
                .w_full()
                .gap(12.0)
                .child(divided_rows(k, rows))
                .child(more);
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
    let pending = page
        .accounts
        .custom_form
        .as_ref()
        .map(|form| custom_provider_form(page, form, k, layer))
        .or_else(|| page.accounts.chosen().map(|c| pending_provider(page, c, k)));
    let Some(panel) = provider_panel(s, page, list, k) else {
        let body = pending.unwrap_or_else(|| empty_providers(page, list, k, layer));
        return (body, None);
    };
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

    let edit = accounts.custom_provider(provider).map(|_| {
        let id = (*provider).to_owned();
        ActionLink::new("Edit", move |s, tx| {
            s.open_edit_custom_provider(&id);
            tx.scroll_into_view("custom-provider-form");
        })
        .subtle()
        .disabled(accounts.custom_form.as_ref().is_some_and(|f| f.is_busy()))
        .build(k)
        .key("edit-custom-provider")
    });
    let sign_out = account.and_then(|a| sign_out_control(page, a, k));
    let trailing = (edit.is_some() || sign_out.is_some())
        .then(|| row().center_y().gap(12.0).children(edit).children(sign_out));
    let head = provider_head_row(
        page,
        provider,
        account.and_then(credentials_hint),
        trailing,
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

    let rows = groups.iter().map(|(id, items)| {
        let count = models.map(|_| items.iter().filter(|m| offered(m)).count());
        provider_button(page, id, id == provider, count, k)
    });
    Some(selection::panel(
        k,
        "provider",
        (groups.len() > 1).then_some(rows),
        detail,
    ))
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
    let id = provider.to_owned();
    selection::source_button(k, provider_mark(provider, k), name, selected, label)
        .key(format!("provider-{provider}"))
        .children((count.is_some() || quota.is_some()).then_some(info))
        .children(quota.map(|w| details::quota_meter(w, k, 3.0, k.c.success.fg)))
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
        let name = m
            .label
            .as_deref()
            .unwrap_or_else(|| crate::labels::short_model(&m.id));
        let id = m.id.clone();
        selection::switch_row(
            k,
            name,
            format!("Show {name} in the chat model picker"),
            on,
            on && last,
            move |s| s.toggle_chat_model(&id),
        )
        .key(m.id.clone())
    });
    let list = selection::switch_list(k, format!("chat-models-scroll-{provider}"), rows);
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
        .child(button)
}

const CUSTOM_PROVIDER_OPTION: &str = "custom";

fn provider_matches(query: &str, name: &str, id: &str) -> bool {
    query.is_empty() || name.to_lowercase().contains(query) || id.to_lowercase().contains(query)
}

fn provider_ids(list: &[Account], exclude: &[String], query: &str) -> (bool, Vec<String>) {
    let query = query.trim().to_lowercase();
    let show_custom = provider_matches(&query, "Custom provider", CUSTOM_PROVIDER_OPTION);
    let builtins = list
        .iter()
        .filter(|a| {
            a.source.is_none()
                && !exclude.iter().any(|ex| ex == &a.provider)
                && provider_matches(&query, &a.name, &a.provider)
        })
        .map(|a| a.provider.clone())
        .collect();
    (show_custom, builtins)
}

fn choose_provider_option(s: &mut State, id: &str, tx: &mut Tx) {
    if let Some(page) = s.settings_state_mut() {
        page.accounts.picker.close();
    }
    if id == CUSTOM_PROVIDER_OPTION {
        s.open_add_custom_provider();
        tx.scroll_into_view("custom-provider-form");
    } else {
        s.choose_provider(id);
        tx.scroll_into_view("provider-pending");
    }
}

fn provider_search_field(s: &mut State) -> &mut TextEdit {
    &mut s
        .settings_state_mut()
        .expect("the picker is on the settings or setup page")
        .accounts
        .picker
        .search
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
    let picker = &page.accounts.picker;
    let open = picker.open;
    let trigger = Button::new(label)
        .icon(&icons::PLUS)
        .variant(ButtonVariant::Ghost)
        .expanded(open)
        .on_press(|s: &mut State| {
            if let Some(page) = s.settings_state_mut() {
                let picker = &mut page.accounts.picker;
                picker.open = !picker.open;
                picker.search.clear();
                picker.search.focused = picker.open;
                picker.active = 0;
            }
        })
        .build(k)
        .key("add-provider");
    let popover = Popover::new("provider-popover")
        .trigger(trigger)
        .label(label)
        .placement(placement)
        .padding(0.0)
        .open(open)
        .on_close(|s: &mut State| {
            if let Some(page) = s.settings_state_mut() {
                page.accounts.picker.close();
            }
        });
    if !open {
        return popover.build(k, layer);
    }

    let exclude_owned: Vec<String> = exclude.iter().map(|id| (*id).to_owned()).collect();
    let query = picker.search.text.trim().to_lowercase();
    let show_custom = provider_matches(&query, "Custom provider", CUSTOM_PROVIDER_OPTION);
    let builtins: Vec<&Account> = list
        .iter()
        .filter(|a| {
            a.source.is_none()
                && !exclude.contains(&a.provider.as_str())
                && provider_matches(&query, &a.name, &a.provider)
        })
        .collect();
    let has_divider = show_custom && !builtins.is_empty();
    let count = usize::from(show_custom) + builtins.len();
    let active = (count > 0).then(|| picker.active.min(count - 1));
    let popup_active = active.map(|i| if has_divider && i >= 1 { i + 1 } else { i });

    let mut items = Vec::with_capacity(count + usize::from(has_divider));
    if show_custom {
        items.push(
            PopupItem::new(CUSTOM_PROVIDER_OPTION, "Custom provider").leading(
                icon(&icons::PLUS, k.text_size(14.0))
                    .color(k.c.icon_muted)
                    .a11y_hidden(),
            ),
        );
    }
    if has_divider {
        items.push(PopupItem::divider("custom-divider"));
    }
    for account in builtins {
        items.push(
            PopupItem::new(account.provider.clone(), account.name.clone())
                .description(account.provider.clone()),
        );
    }

    let key_exclude = exclude_owned;
    let search = TextInput::new(&picker.search)
        .plain()
        .leading_icon(k.glyph.search)
        .height(36.0)
        .width(None)
        .placeholder("Search providers")
        .label("Search providers")
        .on_edit(provider_search_field)
        .on_change(|s: &mut State, _| {
            if let Some(page) = s.settings_state_mut() {
                page.accounts.picker.active = 0;
            }
        })
        .on_key(move |s: &mut State, event: &KeyEvent, tx: &mut Tx| {
            let Some(page) = s.settings_state_mut() else {
                return false;
            };
            let Some(Ok(list)) = page.accounts.list.as_ref() else {
                return false;
            };
            let (show_custom, builtins) =
                provider_ids(list, &key_exclude, &page.accounts.picker.search.text);
            let count = usize::from(show_custom) + builtins.len();
            match event.key {
                Key::Escape => page.accounts.picker.close(),
                Key::Down | Key::Up if count > 0 => {
                    let active = page.accounts.picker.active.min(count - 1);
                    let next = if event.key == Key::Down {
                        (active + 1) % count
                    } else {
                        (active + count - 1) % count
                    };
                    let next_id = if show_custom && next == 0 {
                        CUSTOM_PROVIDER_OPTION
                    } else {
                        builtins[next - usize::from(show_custom)].as_str()
                    };
                    tx.scroll_into_view(format!("provider-option-{next_id}"));
                    page.accounts.picker.active = next;
                }
                Key::Enter if !event.mods.shift && count > 0 => {
                    let active = page.accounts.picker.active.min(count - 1);
                    let chosen = if show_custom && active == 0 {
                        CUSTOM_PROVIDER_OPTION.to_owned()
                    } else {
                        builtins[active - usize::from(show_custom)].clone()
                    };
                    choose_provider_option(s, &chosen, tx);
                }
                _ => return false,
            }
            true
        })
        .build(k)
        .key("provider-search");

    let list_el = PopupList::new("provider", "")
        .width(CONTROL)
        .max_height(240.0)
        .items(items)
        .active(popup_active)
        .empty_message("No results")
        .label(label)
        .on_active(move |s: &mut State, row_index| {
            if has_divider && row_index == 1 {
                return;
            }
            if let Some(page) = s.settings_state_mut() {
                page.accounts.picker.active = if has_divider && row_index > 1 {
                    row_index - 1
                } else {
                    row_index
                };
            }
        })
        .on_choose(choose_provider_option)
        .build_list(k);

    let body = col()
        .w(CONTROL)
        .shrink()
        .min_h(0.0)
        .child(row().key("header").w_full().px(4.0).child(search))
        .child(
            el().key("divider")
                .w_full()
                .h(1.0)
                .fill(k.c.border_weak)
                .a11y_hidden(),
        )
        .child(
            col()
                .key("results")
                .w_full()
                .padding(4.0)
                .shrink()
                .min_h(0.0)
                .child(list_el),
        );
    popover.child(body).build(k, layer)
}
