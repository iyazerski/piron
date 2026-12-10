use rune::{
    Color, Cursor, El, Icon, Link, LinkPaint, SurfaceFit, TextStyle, Tx, col, el, icon, row, text,
};
use rune_kit::shell::{Sidebar, SidebarRow};
use rune_kit::{
    Button, ButtonVariant, Combobox, ComboboxOption, IconButton, IconButtonVariant, Kit, Placement,
    SegmentedControl, ShortcutRecorder, Switch, TextArea, TextInput, shortcut_error_message,
};

use super::model_selector::{ModelOption, ModelSelector, model_options};
use super::widgets::{self, busy, dot, markdown_spans};
use super::{icons, theme};
use crate::app::{
    AddMcpForm, AddMcpKind, AddPackage, Catalog, Outcome, PiState, QR_SIZE, Section, SettingsPage,
    State, Update,
};
use crate::data::{
    Account, AgentTool, LinkStatus, McpServer, McpState, Model, Notify, Pairing, PromptKind,
    RelayLink, ResourceKind, SendBehavior, SignInPrompt, ToolStatus, levels_of,
};
use crate::markup::{self, Shade};
use crate::prefs::{Accent, TextSize};

const MAX_WIDTH: f32 = 640.0;
const CONTROL: f32 = 280.0;
const MODEL_GRID_COLS: usize = 2;
const MODEL_GRID_VISIBLE_ROWS: usize = 5;
/// Five 32 pt rows with their 2 pt gaps, plus half of the sixth row so a long
/// model grid visibly continues alongside its scrollbar.
const MODEL_GRID_MAX_HEIGHT: f32 = MODEL_GRID_VISIBLE_ROWS as f32 * 34.0 + 16.0;
/// The sidecar picker's id for pi's default model, which follows pi's
/// settings; a model's id has a `/`.
const DEFAULT_MODEL: &str = "default";
/// Cua Driver sets up on macOS only, and macOS runs the app and the engine together.
const COMPUTER_USE: bool = cfg!(target_os = "macos");
/// Only Piron.app has a login item.
const LOGIN_ITEM: bool = cfg!(target_os = "macos");

pub fn view(s: &State, page: &SettingsPage, k: &'static Kit, layer: &mut Vec<El>) -> El {
    let mut header_action = None;
    let content = match page.section {
        Section::General => loaded(page, k, || general(s, page, k, layer)),
        Section::Appearance => appearance(s, k),
        Section::Providers => loaded(page, k, || {
            let (body, add) = providers(s, page, k, layer);
            header_action = add;
            body
        }),
        Section::AgentTools => loaded(page, k, || agent_tools(page, k, Some((s, layer)))),
        Section::Instructions => instructions(page, k),
        Section::Resources => resources(page, k),
        Section::Mcp => {
            let (body, refresh) = mcp(page, k);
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
        .max_w(MAX_WIDTH)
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

pub fn sidebar(page: &SettingsPage, k: &Kit) -> El {
    let back = SidebarRow::new("Back to chats")
        .icon(&icons::BACK)
        .detail("Esc")
        .on_select(|s: &mut State, _| s.close_settings())
        .build(k)
        .key("back");
    Section::ALL
        .into_iter()
        .fold(
            Sidebar::new().label("Settings").header(back),
            |bar, section| {
                let (title, key, _, icon) = section_meta(section);
                bar.child(
                    SidebarRow::new(title)
                        .icon(icon)
                        .selected(page.section == section)
                        .on_select(move |s: &mut State, _| s.show_settings_section(section))
                        .build(k)
                        .key(key),
                )
            },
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
        Section::Providers => (
            "Model providers",
            "providers",
            "settings-providers-page",
            &icons::MODELS,
        ),
        Section::AgentTools => (
            "Agent tools",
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

fn loading(k: &Kit) -> El {
    row()
        .w_full()
        .py(24.0)
        .justify_center()
        .child(busy(18.0, k))
}

pub(super) fn accounts_section(page: &SettingsPage, k: &'static Kit, layer: &mut Vec<El>) -> El {
    accounts(page, k, layer)
}

pub(super) fn agent_tools_section(page: &SettingsPage, k: &Kit) -> El {
    loaded(page, k, || agent_tools(page, k, None))
}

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

fn accounts(page: &SettingsPage, k: &'static Kit, layer: &mut Vec<El>) -> El {
    let list = match &page.accounts.list {
        None => return loading(k),
        Some(Err(why)) => return failed(k, format!("Couldn't list pi's providers: {why}")),
        Some(Ok(list)) => list,
    };
    let connected: Vec<&Account> = list.iter().filter(|a| a.source.is_some()).collect();
    let featured = featured_accounts(list);
    let has_connected = !connected.is_empty();
    let choosing = page.accounts.chosen().is_some();
    let pending = page.accounts.chosen().map(|c| pending_provider(page, c, k));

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
            .into_iter()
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

fn sign_in_button(
    label: &'static str,
    variant: ButtonVariant,
    choose: Option<String>,
    api_key: bool,
    k: &Kit,
) -> El {
    Button::new(label)
        .variant(variant)
        .on_press_tx(move |s: &mut State, tx: &mut Tx| {
            if let Some(id) = &choose {
                s.choose_provider(id);
            }
            start_sign_in(s, tx, api_key);
        })
        .build(k)
}

fn sign_in_buttons(account: &Account, k: &Kit) -> El {
    let key_variant = if account.oauth {
        ButtonVariant::Outline
    } else {
        ButtonVariant::Neutral
    };
    let oauth = account
        .oauth
        .then(|| sign_in_button("Sign in", ButtonVariant::Neutral, None, false, k));
    let key = account
        .api_key
        .then(|| sign_in_button("Use API key", key_variant, None, true, k));
    row().center_y().gap(8.0).children(key).children(oauth)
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

fn providers(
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

fn start_sign_in(s: &mut State, tx: &mut Tx, api_key: bool) {
    s.start_sign_in(api_key);
    tx.scroll_into_view("provider-pending");
}

fn pending_provider(page: &SettingsPage, chosen: &Account, k: &Kit) -> El {
    let flow = &page.accounts.sign_in;
    let state = &flow.state;
    let dismiss = ActionLink::new("Cancel", |s, _| s.dismiss_provider())
        .a11y_label(format!("Cancel adding {}", chosen.name))
        .subtle()
        .help("Cancel")
        .build(k);
    let mut rows = Vec::new();
    if flow.is_running() {
        rows.extend(sign_in(page, k));
    } else if state.result.as_ref().is_some_and(|r| r.signed_in) {
        rows.push(inline_row(
            line(k, "Signed in.".to_owned(), k.c.success.fg),
            busy(16.0, k),
        ));
    } else {
        let says = match state.result.as_ref() {
            Some(failed) => {
                let why = failed.error.as_deref().unwrap_or("pi didn't say why");
                line(k, format!("Couldn't sign in: {why}"), k.c.danger.fg)
            }
            None => {
                let how = match (chosen.oauth, chosen.api_key) {
                    (true, true) => "Sign in with your account or an API key.",
                    (true, false) => "Sign in with your account.",
                    _ => "Sign in with an API key.",
                };
                line(k, how.to_owned(), k.c.text_muted)
            }
        };
        rows.push(inline_row(says, sign_in_buttons(chosen, k)));
    }
    provider_section(
        page,
        &chosen.provider,
        Some("Adding provider".to_owned()),
        Some(dismiss),
        col().w_full().pt(10.0).child(inset(k, rows)),
        k,
    )
    .key("provider-pending")
}

fn line(k: &Kit, says: String, color: Color) -> El {
    text(says)
        .font(k.ty.text_small)
        .color(color)
        .wrap()
        .grow(1.0)
        .min_w(0.0)
}

fn sign_in(page: &SettingsPage, k: &Kit) -> Vec<El> {
    let flow = &page.accounts.sign_in;
    let state = &flow.state;
    let cancel = || {
        ActionLink::new("Cancel", |s, _| s.close_sign_in())
            .subtle()
            .build(k)
    };
    let mut rows = Vec::new();
    if let Some(note) = &state.note {
        let links = (!state.note_links.is_empty()).then(|| {
            state.note_links.iter().enumerate().fold(
                row().center_y().gap(6.0),
                |links, (i, link)| {
                    let label = link.label.clone().unwrap_or_else(|| link.url.clone());
                    let url = link.url.clone();
                    let help = link.url.clone();
                    links.children((i > 0).then(|| link_sep(k))).child(
                        ActionLink::new(label, move |_, tx| drop(tx.open_url(&url)))
                            .help(help)
                            .build(k),
                    )
                },
            )
        });
        rows.push(
            col()
                .w_full()
                .gap(4.0)
                .child(row().w_full().child(line(k, note.clone(), k.c.text_muted)))
                .children(links),
        );
    }
    // pi's browser callback usually wins over a pasted code.
    let pasted = |p: &&SignInPrompt| p.kind != PromptKind::ManualCode || flow.paste;
    if let Some(prompt) = state.prompt.as_ref().filter(pasted) {
        let label = prompt.message.trim_end().trim_end_matches(':');
        if prompt.kind == PromptKind::Select {
            let choices = prompt.options.iter().map(|option| {
                let choice = option.clone();
                Button::new(option.clone())
                    .variant(ButtonVariant::Outline)
                    .on_press(move |s: &mut State| s.answer_sign_in(Some(choice.clone())))
                    .build(k)
            });
            rows.push(wide_row(
                k,
                label,
                None,
                col().gap(8.0).items_end().children(choices),
            ));
            rows.push(inline_row(el().grow(1.0), cancel()));
            return rows;
        }
        let mut field = TextInput::new(&flow.answer)
            .label(label)
            .placeholder(prompt.placeholder.as_deref().unwrap_or(""))
            .width(Some(CONTROL))
            .on_edit(|s: &mut State| {
                &mut s
                    .settings_state_mut()
                    .expect("the field is on the settings or setup page")
                    .accounts
                    .sign_in
                    .answer
            })
            .on_submit(|s: &mut State, _| s.answer_sign_in(None));
        if prompt.kind != PromptKind::Text {
            field = field.secure();
        }
        rows.push(wide_row(k, label, None, field.build(k)));
        let next = Button::new("Continue")
            .variant(ButtonVariant::Neutral)
            .on_press(|s: &mut State| s.answer_sign_in(None))
            .build(k);
        rows.push(inline_row(
            el().grow(1.0),
            row().center_y().gap(12.0).child(cancel()).child(next),
        ));
        return rows;
    }
    if let Some(device) = &state.device_code {
        let info = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(4.0)
            .child(
                text("Enter this code in your browser")
                    .font(k.ty.ui)
                    .color(k.c.text_base),
            )
            .child(
                text(device.code.clone())
                    .font(k.ty.mono)
                    .color(k.c.text_accent)
                    .selectable(true),
            );
        let (code, url) = (device.code.clone(), device.url.clone());
        let buttons = row()
            .center_y()
            .gap(12.0)
            .child(cancel())
            .child(ActionLink::new("Open page", move |_, tx| drop(tx.open_url(&url))).build(k))
            .child(
                Button::new("Copy code")
                    .variant(ButtonVariant::Neutral)
                    .on_press_tx(move |_: &mut State, tx: &mut Tx| tx.copy(&code))
                    .build(k),
            );
        rows.push(inline_row(info, buttons));
        return rows;
    }
    let (says, paste) = match &state.browser {
        Some(_) => (
            "Finish signing in in your browser.",
            state
                .prompt
                .is_some()
                .then(|| ActionLink::new("Paste code", |s, _| s.paste_sign_in_code()).build(k)),
        ),
        None => ("Signing in…", None),
    };
    rows.push(inline_row(
        line(k, says.to_owned(), k.c.text_base),
        row().center_y().gap(12.0).children(paste).child(cancel()),
    ));
    rows
}

fn resources(page: &SettingsPage, k: &Kit) -> El {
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
                .on_press_tx(move |s: &mut State, tx: &mut Tx| {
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

fn instructions(page: &SettingsPage, k: &Kit) -> El {
    let editor = &page.instructions;
    let saved = match &editor.loaded {
        None => return loading(k),
        Some(Err(why)) => {
            return col()
                .w_full()
                .gap(12.0)
                .child(failed(k, format!("Couldn't read pi's instructions: {why}")))
                .child(
                    row().child(
                        Button::new("Try again")
                            .variant(ButtonVariant::Outline)
                            .disabled(editor.busy)
                            .on_press(State::load_instructions)
                            .build(k),
                    ),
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

fn mcp(page: &SettingsPage, k: &Kit) -> (El, Option<El>) {
    let state = &page.mcp;
    let busy_all = state.op.is_busy() || state.sign_in.is_running();
    let refresh = if state.op.is_loading() {
        busy(14.0, k)
    } else {
        IconButton::new(&icons::REFRESH)
            .variant(IconButtonVariant::GhostMuted)
            .label("Refresh MCP servers")
            .help("Refresh")
            .disabled(busy_all)
            .on_press(State::load_mcp_servers)
            .build(k)
            .key("refresh-mcp-servers")
    };
    let list = match &state.list {
        None => return (loading(k), None),
        Some(Err(why)) => {
            let body = col()
                .w_full()
                .gap(12.0)
                .child(failed(k, format!("Couldn't list pi's MCP servers: {why}")))
                .child(
                    row().child(
                        Button::new("Try again")
                            .variant(ButtonVariant::Outline)
                            .disabled(busy_all)
                            .on_press(State::load_mcp_servers)
                            .build(k),
                    ),
                );
            return (body, None);
        }
        Some(Ok(list)) => list,
    };

    let mut out = col().w_full().gap(20.0);
    if !list.errors.is_empty() {
        let rows = list
            .errors
            .iter()
            .map(|err| row().w_full().child(line(k, err.clone(), k.c.danger.fg)))
            .collect();
        out = out.child(inset(k, rows));
    }

    let mut body = col().w_full();
    if let Some(form) = &state.add {
        body = body.child(col().w_full().py(10.0).key("mcp-add-form").child(inset(
            k,
            mcp_add_rows(form, state.op.is_adding(), busy_all, k),
        )));
        if !list.servers.is_empty() {
            body = body.child(hairline(k));
        }
    }

    if list.servers.is_empty() {
        if state.add.is_none() && list.errors.is_empty() {
            body = body.child(col().w_full().py(14.0).child(failed(
                k,
                "No MCP servers configured. Add one here or in ~/.pi/agent/mcp.json.".to_owned(),
            )));
        }
    } else {
        let mut rows = Vec::with_capacity(list.servers.len());
        for server in &list.servers {
            let active_for_server =
                state.sign_in.state.provider.as_deref() == Some(server.name.as_str());
            let mut entry = col().w_full().child(mcp_row(page, server, k));
            if active_for_server {
                entry = entry.child(
                    col()
                        .w_full()
                        .pb(8.0)
                        .child(inset(k, mcp_sign_in_rows(page, &server.name, k))),
                );
            }
            rows.push(entry);
        }
        body = body.child(divided_rows(k, rows));
    }

    let add = state.add.is_none().then(|| {
        Button::new("Add server")
            .icon(&icons::PLUS)
            .variant(ButtonVariant::Ghost)
            .disabled(busy_all)
            .on_press_tx(|s: &mut State, tx: &mut Tx| {
                s.open_add_mcp_server();
                tx.scroll_into_view("mcp-add-form");
            })
            .build(k)
            .key("add-mcp-server")
    });

    let body = out.child(section(k, "Configured servers", add, body).key("mcp-servers"));
    (body, Some(refresh))
}

fn add_mcp_form(s: &mut State) -> &mut AddMcpForm {
    s.settings_page_mut()
        .expect("the field is on the settings page")
        .mcp
        .add
        .as_mut()
        .expect("the add MCP server form is open")
}

fn mcp_add_rows(form: &AddMcpForm, saving: bool, busy_all: bool, k: &Kit) -> Vec<El> {
    let mut picker = SegmentedControl::new(
        &["HTTP", "Command"],
        Some(match form.kind {
            AddMcpKind::Http => 0,
            AddMcpKind::Command => 1,
        }),
    )
    .label("Server type")
    .width(Some(CONTROL))
    .on_pick(|s: &mut State, i, _| {
        s.set_add_mcp_kind(if i == 0 {
            AddMcpKind::Http
        } else {
            AddMcpKind::Command
        });
    });
    if busy_all {
        picker = picker
            .segment_state(0, rune_kit::State::Disabled)
            .segment_state(1, rune_kit::State::Disabled);
    }

    let input = |state, label, placeholder, key, edit: fn(&mut State) -> &mut rune::TextEdit| {
        TextInput::new(state)
            .label(label)
            .placeholder(placeholder)
            .width(Some(CONTROL))
            .disabled(saving)
            .on_edit(edit)
            .on_change(|s: &mut State, _| s.clear_add_mcp_error())
            .on_submit(|s: &mut State, _| s.add_mcp_server())
            .build(k)
            .key(key)
    };
    let area = |state, label, placeholder, key, edit: fn(&mut State) -> &mut rune::TextEdit| {
        TextArea::new(state)
            .label(label)
            .placeholder(placeholder)
            .width(Some(CONTROL))
            .auto_grow(2, 5)
            .return_inserts_newline(true)
            .disabled(saving)
            .on_edit(edit)
            .on_change(|s: &mut State, _| s.clear_add_mcp_error())
            .on_submit(|s: &mut State, _| s.add_mcp_server())
            .build(k)
            .key(key)
    };

    let name_field = input(
        &form.name,
        "Server name",
        match form.kind {
            AddMcpKind::Http => "sentry",
            AddMcpKind::Command => "filesystem",
        },
        "mcp-add-name",
        |s| &mut add_mcp_form(s).name,
    );

    let mut fields = col()
        .w_full()
        .child(wide_row(k, "Type", None, picker.build(k)))
        .child(wide_row(
            k,
            "Name",
            Some("Letters, numbers, _, and -."),
            name_field,
        ));

    match form.kind {
        AddMcpKind::Http => {
            fields = fields
                .child(wide_row(
                    k,
                    "URL",
                    Some("Streamable HTTP endpoint."),
                    input(
                        &form.url,
                        "Server URL",
                        "https://example.com/mcp",
                        "mcp-add-url",
                        |s| &mut add_mcp_form(s).url,
                    ),
                ))
                .child(wide_row(
                    k,
                    "Headers",
                    Some("Optional. One Name: value per line. Leave blank for OAuth."),
                    area(
                        &form.headers,
                        "HTTP headers",
                        "Authorization: Bearer ${API_TOKEN}",
                        "mcp-add-headers",
                        |s| &mut add_mcp_form(s).headers,
                    ),
                ));
        }
        AddMcpKind::Command => {
            fields = fields
                .child(wide_row(
                    k,
                    "Command",
                    Some("Executable and arguments."),
                    input(
                        &form.command,
                        "Server command",
                        "npx -y @modelcontextprotocol/server-filesystem .",
                        "mcp-add-command",
                        |s| &mut add_mcp_form(s).command,
                    ),
                ))
                .child(wide_row(
                    k,
                    "Environment",
                    Some("Optional. One KEY=VALUE per line."),
                    area(
                        &form.env,
                        "Environment variables",
                        "API_KEY=${MY_API_KEY}",
                        "mcp-add-env",
                        |s| &mut add_mcp_form(s).env,
                    ),
                ));
        }
    }

    let mut rows = vec![fields];
    if let Some(why) = &form.error {
        rows.push(row().w_full().child(line(k, why.clone(), k.c.danger.fg)));
    }
    if saving {
        rows.push(inline_row(
            line(k, "Adding server…".to_owned(), k.c.text_muted),
            busy(16.0, k),
        ));
    } else {
        let can_submit = !busy_all
            && !form.name.text.trim().is_empty()
            && match form.kind {
                AddMcpKind::Http => !form.url.text.trim().is_empty(),
                AddMcpKind::Command => !form.command.text.trim().is_empty(),
            };
        let cancel = ActionLink::new("Cancel", |s, _| s.close_add_mcp_server())
            .subtle()
            .build(k);
        let submit = Button::new("Add server")
            .variant(ButtonVariant::Neutral)
            .disabled(!can_submit)
            .on_press(State::add_mcp_server)
            .build(k)
            .key("mcp-add-submit");
        rows.push(inline_row(
            el().grow(1.0),
            row().center_y().gap(12.0).child(cancel).child(submit),
        ));
    }
    rows
}

fn mcp_row(page: &SettingsPage, server: &McpServer, k: &Kit) -> El {
    let mcp = &page.mcp;
    let signing_in_any = mcp.sign_in.is_running();
    let signing_in_this =
        signing_in_any && mcp.sign_in.state.provider.as_deref() == Some(&server.name);
    let signing_out_this = mcp.op.signing_out(&server.name);
    let busy_all = signing_in_any || mcp.op.is_busy();

    let status = mcp_status(server, k);
    let name_color = if server.enabled {
        k.c.text_base
    } else {
        k.c.text_faint
    };
    let top = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            text(server.name.as_str())
                .font(k.ty.ui)
                .color(name_color)
                .truncate(),
        )
        .child(status);

    let subtitle = match (&server.auth_provider, server.state) {
        (Some(provider), McpState::NeedsAuth) => {
            format!(
                "Sign in to {provider} under Model providers · {}",
                server.transport
            )
        }
        (Some(provider), _) => format!("Uses {provider} account · {}", server.transport),
        (None, _) => server.transport.clone(),
    };
    let mut info = col().grow(1.0).min_w(0.0).gap(2.0).child(top).child(
        text(subtitle)
            .font(k.ty.mono)
            .color(k.c.text_faint)
            .truncate()
            .help(server.transport.clone()),
    );
    if server.state == McpState::Failed
        && let Some(err) = server.error.as_deref().filter(|e| !e.trim().is_empty())
    {
        let first = err.lines().next().unwrap_or(err).trim();
        info = info.child(
            text(first)
                .font(k.ty.text_small)
                .color(k.c.danger.fg)
                .wrap()
                .help(err),
        );
    }

    let mut controls = row().center_y().gap(12.0);
    if server.oauth && server.auth_provider.is_none() {
        let sign_out = || {
            let name = server.name.clone();
            ActionLink::new("Sign out", move |s, _| s.mcp_sign_out(&name))
                .subtle()
                .disabled(busy_all)
                .build(k)
        };
        if signing_out_this {
            controls = controls.child(busy(16.0, k));
        } else if !signing_in_this {
            if server.enabled && server.state == McpState::NeedsAuth {
                if server.has_stored_auth {
                    controls = controls.child(sign_out());
                }
                let name = server.name.clone();
                controls = controls.child(
                    ActionLink::new("Sign in", move |s, _| s.start_mcp_sign_in(&name, false))
                        .disabled(busy_all)
                        .build(k),
                );
            } else if server.has_stored_auth {
                if server.enabled {
                    let name = server.name.clone();
                    controls = controls.child(
                        ActionLink::new("Re-auth", move |s, _| s.start_mcp_sign_in(&name, true))
                            .subtle()
                            .disabled(busy_all)
                            .help("Sign in again in your browser")
                            .build(k),
                    );
                }
                controls = controls.child(sign_out());
            }
        }
    }

    let toggle_name = server.name.clone();
    let toggle = Switch::new(server.enabled)
        .hide_label()
        .label(format!("Enable {}", server.name))
        .disabled(busy_all)
        .on_toggle(move |s: &mut State| s.toggle_mcp_server(&toggle_name))
        .build(k);
    controls = controls.child(toggle);

    entity_row(info, controls).key(format!("mcp-{}", server.name))
}

fn mcp_status(server: &McpServer, k: &Kit) -> El {
    let mut badge = row().center_y().gap(5.0);
    if !server.enabled || server.state == McpState::Disabled {
        return badge.child(dot(k.c.icon_muted)).child(
            text("Disabled")
                .font(k.ty.text_xsmall)
                .color(k.c.text_muted),
        );
    }
    match server.state {
        McpState::Connected => {
            let count = if server.tools.len() == 1 {
                "1 tool".to_owned()
            } else {
                format!("{} tools", server.tools.len())
            };
            badge = badge
                .child(dot(k.c.success.icon))
                .child(text(count).font(k.ty.text_xsmall).color(k.c.text_muted));
            if !server.tools.is_empty() {
                badge = badge.help(server.tools.join(", "));
            }
            badge
        }
        McpState::NeedsAuth => badge.child(dot(k.c.warning.icon)).child(
            text("Needs sign-in")
                .font(k.ty.text_xsmall)
                .color(k.c.warning.fg),
        ),
        McpState::Failed => badge
            .child(dot(k.c.danger.icon))
            .child(text("Failed").font(k.ty.text_xsmall).color(k.c.danger.fg)),
        McpState::Connecting => badge.child(busy(12.0, k)).child(
            text("Connecting…")
                .font(k.ty.text_xsmall)
                .color(k.c.text_muted),
        ),
        McpState::Disconnected | McpState::Closed | McpState::Disabled | McpState::Unknown => {
            badge.child(dot(k.c.icon_muted)).child(
                text("Disconnected")
                    .font(k.ty.text_xsmall)
                    .color(k.c.text_muted),
            )
        }
    }
}

fn mcp_sign_in_rows(page: &SettingsPage, server: &str, k: &Kit) -> Vec<El> {
    let flow = &page.mcp.sign_in;
    let state = &flow.state;
    if let Some(result) = &state.result {
        let notice = if result.signed_in {
            line(k, format!("Signed in to {server}."), k.c.success.fg)
        } else {
            let why = result.error.as_deref().unwrap_or("pi didn't say why");
            line(k, format!("Couldn't sign in: {why}"), k.c.danger.fg)
        };
        return vec![inline_row(notice, el())];
    }

    let cancel = || {
        ActionLink::new("Cancel", |s, _| s.close_mcp_sign_in())
            .subtle()
            .build(k)
    };
    if flow.paste
        && let Some(prompt) = &state.prompt
    {
        let label = prompt.message.trim_end().trim_end_matches(':');
        let field = TextInput::new(&flow.answer)
            .label(label)
            .placeholder(
                prompt
                    .placeholder
                    .as_deref()
                    .unwrap_or("http://127.0.0.1:.../callback?code=..."),
            )
            .width(Some(CONTROL))
            .on_edit(|s: &mut State| {
                &mut s
                    .settings_page_mut()
                    .expect("the field is on the settings page")
                    .mcp
                    .sign_in
                    .answer
            })
            .on_submit(|s: &mut State, _| s.answer_mcp_sign_in())
            .build(k);
        let next = Button::new("Continue")
            .variant(ButtonVariant::Neutral)
            .on_press(State::answer_mcp_sign_in)
            .build(k);
        return vec![
            wide_row(k, label, None, field),
            inline_row(
                el().grow(1.0),
                row().center_y().gap(12.0).child(cancel()).child(next),
            ),
        ];
    }

    let mut buttons = row().center_y().gap(10.0);
    let says = if let Some(url) = &state.browser {
        let page_url = url.clone();
        buttons = buttons.child(
            ActionLink::new("Open page", move |_, tx| drop(tx.open_url(&page_url))).build(k),
        );
        if state.prompt.is_some() {
            buttons = buttons
                .child(link_sep(k))
                .child(ActionLink::new("Paste URL", |s, _| s.paste_mcp_redirect_url()).build(k));
        }
        buttons = buttons.child(link_sep(k));
        "Finish signing in in your browser."
    } else {
        "Signing in…"
    };
    buttons = buttons.child(cancel());
    vec![inline_row(line(k, says.to_owned(), k.c.text_base), buttons)]
}

fn appearance(s: &State, k: &Kit) -> El {
    section(
        k,
        "Theme",
        None,
        col()
            .w_full()
            .pt(4.0)
            .child(accents(s, k))
            .child(text_size(s, k)),
    )
}

fn accents(s: &State, k: &Kit) -> El {
    let current = s.prefs.borrow().accent;
    let choices = row()
        .role("radiogroup")
        .label("Accent color")
        .gap(8.0)
        .children(Accent::ALL.map(|accent| {
            let color = theme::get(accent).base.c.bg_accent;
            el().key(accent.name())
                .role("radio")
                .label(accent.name())
                .checked(current == accent)
                .focusable(true)
                .focus_ring(2.0, 2.0, k.c.border_focus)
                .size(28.0, 28.0)
                .radius(14.0)
                .border(
                    2.0,
                    if current == accent {
                        color
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .child(el().size(18.0, 18.0).radius(9.0).fill(color).a11y_hidden())
                .items_center()
                .justify_center()
                .cursor(Cursor::Pointer)
                .help(accent.name())
                .on_press(move |s: &mut State| {
                    s.prefs.borrow_mut().accent = accent;
                    s.save_prefs();
                })
        }));
    setting_row(
        k,
        "Accent color",
        Some("Used for links, active indicators, and focus rings."),
        choices,
    )
}

fn text_size(s: &State, k: &Kit) -> El {
    let current = s.prefs.borrow().text_size;
    let picker = SegmentedControl::new(
        &TextSize::ALL.map(TextSize::name),
        TextSize::ALL.iter().position(|&size| size == current),
    )
    .width(Some(CONTROL))
    .on_pick(|s: &mut State, i, _| s.set_text_size(TextSize::ALL[i]))
    .build(k);
    wide_row(
        k,
        "Text size",
        Some("Scales chat messages and interface labels."),
        picker,
    )
}

fn general(s: &State, page: &SettingsPage, k: &'static Kit, layer: &mut Vec<El>) -> El {
    let at_login = page.settings.as_ref().is_some_and(|s| s.open_at_login);
    let expanded = page.settings.as_ref().is_some_and(|s| s.expand_tools);
    let conflict = shortcut_conflict(s, page);
    let shortcut = wide_row(
        k,
        "Quick window",
        Some(if conflict {
            "Another app uses this shortcut. Record another to use the quick window."
        } else {
            "Global shortcut to open the floating chat window from any app."
        }),
        ShortcutRecorder::new("shortcut", &page.shortcut, |s: &mut State| {
            &mut s
                .settings_page_mut()
                .expect("the recorder is on the settings page")
                .shortcut
        })
        .label("Show the quick window")
        .on_change(|s: &mut State, shortcut, _| s.change_shortcut(shortcut))
        .error_message(shortcut_error_message)
        .width(CONTROL)
        .build(k),
    );
    let login = LOGIN_ITEM.then(|| {
        setting_row(
            k,
            "Open at login",
            Some(
                "Starts Piron in the background so your phone can connect without opening the app.",
            ),
            Switch::new(at_login)
                .hide_label()
                .label("Open at login")
                .on_toggle(|s: &mut State| {
                    s.change_settings(|v| v.open_at_login = !v.open_at_login)
                })
                .build(k),
        )
    });
    let tools = wide_row(
        k,
        "Tool calls",
        None,
        SegmentedControl::new(&["Collapsed", "Expanded"], Some(usize::from(expanded)))
            .width(Some(CONTROL))
            .on_pick(|s: &mut State, i, _| s.change_settings(|v| v.expand_tools = i == 1))
            .build(k),
    );
    let send = wide_row(
        k,
        "Send while working",
        None,
        SegmentedControl::new(
            &["Queue", "Steer"],
            Some(usize::from(page.settings.as_ref().is_some_and(
                |settings| settings.send_behavior == SendBehavior::Steer,
            ))),
        )
        .width(Some(CONTROL))
        .on_pick(|s: &mut State, index, _| {
            s.change_settings(|settings| {
                settings.send_behavior = if index == 0 {
                    SendBehavior::Queue
                } else {
                    SendBehavior::Steer
                };
            })
        })
        .build(k),
    );

    col()
        .w_full()
        .gap(28.0)
        .child(section(
            k,
            "Window",
            None,
            col().w_full().pt(4.0).child(shortcut).children(login),
        ))
        .child(section(
            k,
            "Chat",
            None,
            col()
                .w_full()
                .pt(4.0)
                .child(tools)
                .child(send)
                .child(background_model(s, page, k, layer)),
        ))
}

fn shortcut_conflict(s: &State, page: &SettingsPage) -> bool {
    s.prefs.borrow().shortcut.is_some() && s.hotkey.get().is_none() && !page.shortcut.is_recording()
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

fn missing_model(s: &State, model: Option<&str>) -> String {
    match (model, s.catalog.ready()) {
        (None, _) => String::new(),
        (Some(model), Some(_)) => format!("{model} (unavailable)"),
        (Some(model), None) => model.to_owned(),
    }
}

fn gui_model(s: &State, page: &SettingsPage, k: &Kit, layer: &mut Vec<El>) -> El {
    let settings = page.settings.as_ref();
    let current = settings.and_then(|v| v.gui_model.as_deref());
    let default_id = s.catalog.default_model();
    let models = s.catalog.ready().unwrap_or_default();
    let default_has_reasoning = default_id.is_some_and(|id| levels_of(models, id).len() > 1);
    let default_label = default_id
        .map(|id| format!("{} (default)", s.catalog.label(id)))
        .unwrap_or_else(|| "Default model".to_owned());
    let mut options = vec![
        ModelOption::new(DEFAULT_MODEL, default_label)
            .mark(default_id.map(str::to_owned))
            .has_reasoning(default_has_reasoning),
    ];
    options.extend(model_options(models, true));

    let effective = current.or(default_id);
    let levels = effective.map_or(&[][..], |model| levels_of(models, model));
    // The extension's default, when the setting is unset.
    let saved_thinking = settings
        .and_then(|v| v.gui_thinking.as_deref())
        .unwrap_or("medium");
    let chosen_thinking = levels
        .iter()
        .find(|l| l.as_str() == saved_thinking)
        .or_else(|| levels.iter().find(|l| l.as_str() == "medium"))
        .or_else(|| levels.first())
        .map(String::as_str);

    let tools = if COMPUTER_USE {
        "Browser and computer use"
    } else {
        "Browser use"
    };
    let picker = ModelSelector::new("gui-model", &page.gui_model, &options, |s: &mut State| {
        s.settings_page_mut().map(|p| &mut p.gui_model)
    })
    .label(format!("{tools} model"))
    .current_model(Some(current.unwrap_or(DEFAULT_MODEL)))
    .mark_model(effective)
    .placeholder(missing_model(s, current))
    .reasoning(levels, chosen_thinking)
    .placement(Placement::BottomEnd)
    .on_choose_model(|s: &mut State, id, _| {
        let model = (id != DEFAULT_MODEL).then(|| id.to_owned());
        let effective = model.as_deref().or_else(|| s.catalog.default_model());
        let clear_thinking = s
            .settings_page()
            .and_then(|p| p.settings.as_ref()?.gui_thinking.as_deref())
            .is_some_and(|thinking| {
                !effective
                    .zip(s.catalog.ready())
                    .is_some_and(|(m, all)| levels_of(all, m).iter().any(|l| l == thinking))
            });
        s.change_settings(|v| {
            v.gui_model = model;
            if clear_thinking {
                v.gui_thinking = None;
            }
        });
    })
    .on_choose_reasoning(|s: &mut State, level| {
        let level = level.to_owned();
        s.change_settings(|v| v.gui_thinking = Some(level));
    })
    .build(k, layer);
    setting_row(
        k,
        "Model",
        Some(if COMPUTER_USE {
            "Runs browser and computer tasks for the agent."
        } else {
            "Runs browser tasks for the agent."
        }),
        picker,
    )
}

/// Each tool's section shows its model pickers while it's on. The setup tour leaves `pickers` out,
/// since it has no model list yet.
fn agent_tools(page: &SettingsPage, k: &Kit, mut pickers: Option<(&State, &mut Vec<El>)>) -> El {
    let on = |get: fn(&crate::data::Settings) -> bool| page.settings.as_ref().is_some_and(get);
    let routing = setting_row(
        k,
        "Tool routing",
        Some(
            "Improves tool selection by guiding the agent to batch calls, keep output bounded, and avoid wasted turns.",
        ),
        Switch::new(on(|v| v.tool_routing))
            .hide_label()
            .label("Tool routing")
            .on_toggle(|s: &mut State| s.change_settings(|v| v.tool_routing = !v.tool_routing))
            .build(k),
    );
    let background_jobs = setting_row(
        k,
        "Background jobs",
        Some(
            "Lets the agent run long commands in the background, notify you, or resume the chat when they finish.",
        ),
        Switch::new(on(|v| v.background_jobs))
            .hide_label()
            .label("Background jobs")
            .on_toggle(|s: &mut State| {
                s.change_settings(|v| v.background_jobs = !v.background_jobs)
            })
            .build(k),
    );

    let mut out = col().w_full().gap(28.0).child(section(
        k,
        "Workflow",
        None,
        col().w_full().pt(4.0).child(routing).child(background_jobs),
    ));
    let second_opinion = setting_row(
        k,
        "Peer review",
        Some("Lets the agent ask a model from another family to review its plans and changes."),
        Switch::new(on(|v| v.second_opinion))
            .hide_label()
            .label("Second opinion")
            .on_toggle(|s: &mut State| s.change_settings(|v| v.second_opinion = !v.second_opinion))
            .build(k),
    );
    out = out.child(section(
        k,
        "Second opinion",
        None,
        col().w_full().pt(4.0).child(second_opinion),
    ));

    let web_body = col()
        .w_full()
        .pt(4.0)
        .children(agent_tool(page, k, AgentTool::Web));
    out = out.child(section(k, "Web", None, web_body));

    let mut gui_body = col()
        .w_full()
        .pt(4.0)
        .children(agent_tool(page, k, AgentTool::Browser));
    if COMPUTER_USE {
        gui_body = gui_body.children(agent_tool(page, k, AgentTool::Computer));
    }
    if on(|v| v.browser_use || v.computer_use)
        && let Some((s, layer)) = &mut pickers
    {
        gui_body = gui_body.child(gui_model(s, page, k, layer));
    }
    if let Some(why) = &page.tools.failed {
        gui_body = gui_body.child(error_line(k, &format!("Couldn't check the tools: {why}")));
    }

    let gui_heading = if COMPUTER_USE {
        "Browser and computer"
    } else {
        "Browser"
    };

    out.child(section(k, gui_heading, None, gui_body))
}

fn agent_tool(page: &SettingsPage, k: &Kit, tool: AgentTool) -> Vec<El> {
    let (label, about, install, done) = match tool {
        AgentTool::Web => (
            "Web access",
            "Lets the agent search the web and read pages, PDFs, repos, and videos.",
            "Install pi-web-access from npm? Searches use your Codex account or Exa by default, until you configure another provider.",
            "pi-web-access is ready.",
        ),
        AgentTool::Browser => (
            "Browser use",
            "Lets the agent use Chrome, Brave, Opera, and other Chromium browsers.",
            if COMPUTER_USE {
                "Install browse from opencode.ai? It then opens your browser to add its extension."
            } else {
                "Install browse from opencode.ai? You then add its browser extension and enter a code."
            },
            "browse is connected to your browser.",
        ),
        AgentTool::Computer => (
            "Computer use",
            "Lets the agent use Mac apps.",
            "Install Cua Driver from cua.ai? It then asks for Accessibility and Screen Recording.",
            "Cua Driver is ready.",
        ),
    };
    let tools = &page.tools;
    let status = tools.status.as_ref().and_then(|all| all.get(tool));
    let check_error = tools.status.as_ref().and_then(|all| all.error(tool));
    let on = match tool {
        AgentTool::Web => status == Some(ToolStatus::Ready),
        AgentTool::Browser | AgentTool::Computer => {
            page.settings.as_ref().is_some_and(|v| v.gui_tool(tool))
        }
    };
    let hint = match status {
        Some(ToolStatus::NeedsPermissions) => "Needs Accessibility and Screen Recording.",
        Some(ToolStatus::Unpaired) => "Needs its browser extension.",
        _ => about,
    };
    let control = if tools.running == Some(tool) {
        busy(16.0, k)
    } else {
        Switch::new(on)
            .hide_label()
            .label(label)
            // Turning it on may install it, so wait until the status says whether it must.
            .disabled(
                (!on && status.is_none()) || tools.running.is_some() || tools.pairing.is_some(),
            )
            .on_toggle(move |s: &mut State| s.toggle_agent_tool(tool))
            .build(k)
    };
    let mut rows = vec![setting_row(k, label, Some(hint), control)];
    let mut extra = Vec::new();
    if tools.confirm == Some(tool) {
        let buttons = row()
            .center_y()
            .gap(12.0)
            .child(
                ActionLink::new("Cancel", |s, _| s.cancel_agent_tool_setup())
                    .subtle()
                    .build(k),
            )
            .child(
                Button::new("Install")
                    .variant(ButtonVariant::Neutral)
                    .on_press(move |s: &mut State| s.set_up_agent_tool(tool))
                    .build(k),
            );
        let question = text(install)
            .font(k.ty.ui)
            .color(k.c.text_base)
            .wrap()
            .grow(1.0)
            .min_w(0.0);
        extra.push(inline_row(question, buttons));
    }
    if let Some(pairing) = tools
        .pairing
        .as_ref()
        .filter(|_| tool == AgentTool::Browser)
    {
        let code_copy = pairing.code.clone();
        let buttons = row()
            .center_y()
            .gap(12.0)
            .child(
                ActionLink::new("Cancel", |s, _| s.cancel_agent_tool_setup())
                    .subtle()
                    .build(k),
            )
            .child(
                Button::new("Copy code")
                    .variant(ButtonVariant::Neutral)
                    .on_press_tx(move |_: &mut State, tx: &mut Tx| tx.copy(&code_copy))
                    .build(k),
            );
        let info = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(3.0)
            .child(
                row()
                    .center_y()
                    .gap(6.0)
                    .child(text("Code:").font(k.ty.ui).color(k.c.text_base))
                    .child(
                        text(pairing.code.clone())
                            .font(k.ty.mono)
                            .color(k.c.text_accent)
                            .selectable(true),
                    ),
            )
            .child(
                text("Add browse from the Chrome Web Store, then enter the code on its page. If it's already added, open its options and choose Pair with a code.")
                    .font(k.ty.text_small)
                    .color(k.c.text_muted)
                    .wrap(),
            );
        extra.push(inline_row(info, buttons));
    }
    match &tools.outcome {
        Some((ended, Outcome::Done)) if *ended == tool => extra.push(
            text(done)
                .font(k.ty.text_small)
                .color(k.c.success.fg)
                .wrap(),
        ),
        Some((ended, Outcome::Failed { error, log })) if *ended == tool => {
            let why = text(format!("Couldn't set up {}: {error}", label.to_lowercase()))
                .font(k.ty.text_small)
                .color(k.c.danger.fg)
                .wrap()
                .grow(1.0)
                .min_w(0.0);
            let copy = copy_log_link(k, false, log);
            extra.push(inline_row(why, row().children(copy)));
        }
        _ => {
            if let Some(why) = check_error {
                extra.push(
                    text(format!("Couldn't check {}: {why}", label.to_lowercase()))
                        .font(k.ty.text_small)
                        .color(k.c.danger.fg)
                        .wrap(),
                );
            }
        }
    }
    if !extra.is_empty() {
        rows.push(inset(k, extra));
    }
    rows
}

fn error_line(k: &Kit, why: &str) -> El {
    row()
        .w_full()
        .py(8.0)
        .child(text(why).font(k.ty.text_small).color(k.c.danger.fg).wrap())
}

fn phone(page: &SettingsPage, k: &Kit) -> El {
    let notify = page.settings.as_ref().map_or(Notify::Away, |v| v.notify);
    let notify = wide_row(
        k,
        "Send notifications",
        None,
        SegmentedControl::new(
            &["When I'm away", "Always"],
            Some(usize::from(notify == Notify::Always)),
        )
        .width(Some(CONTROL))
        .on_pick(|s: &mut State, i, _| {
            let notify = if i == 0 { Notify::Away } else { Notify::Always };
            s.change_settings(|v| v.notify = notify);
        })
        .build(k),
    );
    let mut out = col().w_full().gap(28.0);
    match &page.phone.state {
        None => {
            out = out.child(loading(k));
            if let Some(why) = &page.phone.error {
                out = out.child(error_line(k, why));
            }
        }
        Some(state) => {
            let pairing = state.pairing.as_ref();
            let (relay_badge, relay_body) = match &state.link {
                Some(link) => relay_status(link, k),
                None => (None, relay_field(page, pairing.is_none(), k)),
            };
            out = out.child(section(
                k,
                "Relay",
                relay_badge,
                col()
                    .w_full()
                    .pt(4.0)
                    .child(relay_body)
                    .children(page.phone.error.as_deref().map(|why| error_line(k, why))),
            ));

            let add_phone = (!state.phones.is_empty()).then(|| {
                ActionLink::new("+ Link phone", |s, _| s.link_phone())
                    .a11y_label("Link phone")
                    .disabled(pairing.is_some())
                    .help("Show a QR code to scan with another phone")
                    .build(k)
            });

            let mut phones_body = col().w_full().pt(4.0);
            if !state.phones.is_empty() {
                let phones = state
                    .phones
                    .iter()
                    .map(|id| linked_phone(k, id, page.phone.confirm_unlink.as_deref() == Some(id)))
                    .collect();
                phones_body = phones_body.child(divided_rows(k, phones));
            } else if pairing.is_none() {
                let add = Button::new("Link phone")
                    .icon(&icons::PLUS)
                    .variant(ButtonVariant::Contrast)
                    .help("Show a QR code to scan with your phone")
                    .on_press(State::link_phone)
                    .build(k);
                phones_body = phones_body.child(setting_row(
                    k,
                    "No phones linked",
                    Some("Scan a QR code to follow chats from your phone."),
                    add,
                ));
            }
            if let Some(pairing) = pairing {
                phones_body = phones_body.child(pairing_block(page, pairing, k));
            }
            out = out.child(section(k, "Linked phones", add_phone, phones_body));
        }
    }
    out.child(section(
        k,
        "Notifications",
        None,
        col().w_full().pt(4.0).child(notify),
    ))
}

fn relay_status(link: &RelayLink, k: &Kit) -> (Option<El>, El) {
    let (color, badge_label, detail) = match link.status {
        LinkStatus::Connected => (
            k.c.success.icon,
            "Connected",
            Some("End-to-end encrypted sync between this device and your phones."),
        ),
        LinkStatus::Connecting => (k.c.warning.icon, "Connecting…", None),
        LinkStatus::Rejected => (
            k.c.danger.icon,
            "Rejected",
            Some("Relay rejected this device. Link a phone again."),
        ),
    };
    let badge = row().center_y().gap(5.0).child(dot(color)).child(
        text(badge_label)
            .font(k.ty.text_xsmall)
            .color(k.c.text_muted),
    );
    let address = host(&link.relay);
    let mut info = col().grow(1.0).min_w(0.0).gap(2.0);
    if !address.is_empty() {
        info = info.child(
            text(address.to_owned())
                .font(k.ty.mono)
                .color(k.c.text_base)
                .truncate(),
        );
    }
    if let Some(why) = link.error.as_deref().or(detail) {
        info = info.child(
            text(why.to_owned())
                .font(k.ty.text_small)
                .color(k.c.text_muted)
                .wrap(),
        );
    }
    (Some(badge), entity_row(info, el()))
}

fn linked_phone(k: &Kit, id: &str, confirm: bool) -> El {
    let name = format!("Phone {}", id.chars().take(8).collect::<String>());
    let label = if confirm {
        format!("Unlink {name}?")
    } else {
        name
    };
    let info = row()
        .grow(1.0)
        .min_w(0.0)
        .center_y()
        .gap(10.0)
        .child(
            icon(&icons::PHONE, 15.0)
                .color(k.c.icon_muted)
                .a11y_hidden(),
        )
        .child(
            text(label)
                .font(k.ty.ui)
                .color(k.c.text_base)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        );
    let phone = id.to_owned();
    let buttons = if confirm {
        row()
            .center_y()
            .gap(12.0)
            .child(
                ActionLink::new("Cancel", |s, _| s.confirm_unlink(None))
                    .subtle()
                    .build(k),
            )
            .child(
                Button::new("Unlink")
                    .variant(ButtonVariant::Danger)
                    .on_press(move |s: &mut State| s.unlink_phone(&phone))
                    .build(k),
            )
    } else {
        row().child(
            ActionLink::new("Unlink", move |s, _| s.confirm_unlink(Some(phone.clone())))
                .subtle()
                .build(k),
        )
    };
    entity_row(info, buttons)
        .key(format!("phone-{id}"))
        .help(id)
}

fn host(relay: &str) -> &str {
    relay.split_once("://").map_or(relay, |(_, host)| host)
}

fn relay_field(page: &SettingsPage, editable: bool, k: &Kit) -> El {
    let input = TextInput::new(&page.phone.relay)
        .label("Relay")
        .placeholder("https://")
        .width(Some(CONTROL))
        .disabled(!editable)
        .on_edit(|s: &mut State| {
            &mut s
                .settings_page_mut()
                .expect("the field is on the settings page")
                .phone
                .relay
        })
        .on_submit(|s: &mut State, _| s.link_phone())
        .build(k);
    wide_row(
        k,
        "Relay address",
        Some("Used to pair and sync with Piron on your phone."),
        input,
    )
}

fn pairing_block(page: &SettingsPage, pairing: &Pairing, k: &Kit) -> El {
    let cancel = ActionLink::new("Cancel", |s, _| s.stop_linking_phone())
        .subtle()
        .build(k);
    let body = match pairing {
        Pairing::Waiting { url } => {
            // White around the code, like paper, so cameras find it in dark mode too.
            let mut tile = el()
                .size(QR_SIZE + 16.0, QR_SIZE + 16.0)
                .radius(10.0)
                .fill(rune::Color::WHITE)
                .center();
            if let Some((_, qr)) = &page.phone.qr {
                tile = tile.child(
                    el().size(QR_SIZE, QR_SIZE)
                        .pixels_fit(qr.pixels(), SurfaceFit::Fill),
                );
            }
            let link = url.clone();
            let copy = Button::new("Copy link")
                .variant(ButtonVariant::Neutral)
                .help("Copy the pairing link to paste into Piron on your phone")
                .on_press_tx(move |_: &mut State, tx: &mut Tx| tx.copy(&link))
                .build(k);
            col()
                .items_center()
                .gap(12.0)
                .child(tile)
                .child(
                    text("Scan with your phone's camera, or copy the link")
                        .font(k.ty.ui)
                        .color(k.c.text_base),
                )
                .child(row().center_y().gap(12.0).child(cancel).child(copy))
        }
        Pairing::Failed { error } => col()
            .items_center()
            .gap(10.0)
            .child(
                text(format!("Couldn't link a phone: {error}"))
                    .font(k.ty.ui)
                    .color(k.c.danger.fg)
                    .wrap(),
            )
            .child(
                row().center_y().gap(12.0).child(cancel).child(
                    Button::new("Try again")
                        .variant(ButtonVariant::Neutral)
                        .on_press(State::link_phone)
                        .build(k),
                ),
            ),
        Pairing::Starting | Pairing::Linked => col().items_center().gap(10.0).child(busy(18.0, k)),
    };
    row().w_full().py(18.0).justify_center().child(body)
}

fn about(s: &State, page: &SettingsPage, k: &Kit) -> El {
    let web = page
        .tools
        .status
        .as_ref()
        .is_some_and(|status| status.web == Some(ToolStatus::Ready))
        .then(|| agent_tool_about(page, AgentTool::Web, k));
    let browser = page
        .settings
        .as_ref()
        .is_some_and(|settings| settings.browser_use)
        .then(|| agent_tool_about(page, AgentTool::Browser, k));
    let computer = (COMPUTER_USE
        && page
            .settings
            .as_ref()
            .is_some_and(|settings| settings.computer_use))
    .then(|| agent_tool_about(page, AgentTool::Computer, k));
    let components = [Some(pi_about(s, k)), web, browser, computer]
        .into_iter()
        .flatten()
        .collect();
    col()
        .w_full()
        .gap(20.0)
        .child(about_hero(page, k))
        .children(piron_update(page, k))
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(
                    text("Components")
                        .font(k.ty.text_small_medium)
                        .color(k.c.text_muted),
                )
                .child(
                    col()
                        .w_full()
                        .radius(k.radius.lg)
                        .fill(k.c.layer_01)
                        .border(1.0, k.c.border_muted)
                        .child(divided_rows(k, components)),
                ),
        )
        .child(help(k))
}

fn about_hero(page: &SettingsPage, k: &Kit) -> El {
    let name_font = TextStyle {
        size: 20.0,
        line_height: 26.0,
        ..k.ty.body_medium
    };
    let status = match &page.update {
        Update::Latest => Some(
            row()
                .center_y()
                .gap(6.0)
                .child(up_to_date_icon(k))
                .child(
                    text("Piron is up to date")
                        .font(k.ty.text_small)
                        .color(k.c.text_muted),
                )
                .child(link_sep(k))
                .child(
                    ActionLink::new("Check for updates", |s, _| s.check_updates())
                        .help("Checks for new versions of Piron, pi, and enabled tools.")
                        .build(k),
                ),
        ),
        Update::Checking => Some(
            row().center_y().gap(8.0).child(busy(14.0, k)).child(
                text("Checking for updates…")
                    .font(k.ty.text_small)
                    .color(k.c.text_muted),
            ),
        ),
        Update::Available(_) | Update::Installing(_) | Update::Failed { .. } => None,
    };
    col()
        .w_full()
        .items_center()
        .gap(2.0)
        .pb(4.0)
        .child(icon(&icons::PIRON, 72.0).pb(6.0))
        .child(text("Piron").font(name_font).color(k.c.text_base))
        .child(
            text(format!("Version {}", crate::VERSION))
                .font(k.ty.ui)
                .color(k.c.text_muted)
                .selectable(true),
        )
        .children(status.map(|status| status.pt(10.0)))
}

/// A Piron update outranks the components, so it gets a card of its own.
fn piron_update(page: &SettingsPage, k: &Kit) -> Option<El> {
    let accent = (k.c.bg_accent.alpha(0.08), k.c.bg_accent.alpha(0.35));
    let (title, detail, actions, (fill, border)) = match &page.update {
        Update::Checking | Update::Latest => return None,
        Update::Available(version) => {
            let notes = version.clone();
            (
                format!("Piron {version} is available"),
                Some("Updating restarts Piron and stops running chats."),
                row()
                    .center_y()
                    .gap(12.0)
                    .child(
                        ActionLink::new("Release notes", move |s, tx| {
                            s.open_release_notes(&notes, tx);
                        })
                        .build(k),
                    )
                    .child(
                        Button::new("Update now")
                            .variant(ButtonVariant::Contrast)
                            .on_press_tx(State::install_update)
                            .build(k),
                    ),
                accent,
            )
        }
        Update::Installing(version) => (
            format!("Updating to Piron {version}…"),
            Some("Piron restarts when it's done."),
            row().child(busy(16.0, k)),
            accent,
        ),
        Update::Failed { message, log } => (
            message.clone(),
            None,
            row()
                .center_y()
                .gap(12.0)
                .children(copy_log_link(k, false, log))
                .child(ActionLink::new("Try again", |s, _| s.check_updates()).build(k)),
            (k.c.danger.bg.alpha(0.4), k.c.danger.border),
        ),
    };
    let title_color = if matches!(page.update, Update::Failed { .. }) {
        k.c.danger.fg
    } else {
        k.c.text_base
    };
    Some(
        row()
            .w_full()
            .px(16.0)
            .py(14.0)
            .center_y()
            .gap(12.0)
            .radius(k.radius.lg)
            .fill(fill)
            .border(1.0, border)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text(title).font(k.ty.ui_medium).color(title_color).wrap())
                    .children(detail.map(|detail| {
                        text(detail)
                            .font(k.ty.text_small)
                            .color(k.c.text_muted)
                            .wrap()
                    })),
            )
            .child(actions),
    )
}

/// What a component row shows right of its name: its version or progress, a note under the
/// name, and its actions.
struct Status {
    meta: Option<El>,
    note: Option<Hint>,
    actions: Option<El>,
}

impl Status {
    fn busy(k: &Kit, meta: Option<El>, note: Option<Hint>) -> Self {
        Self {
            meta,
            note,
            actions: Some(busy(16.0, k)),
        }
    }
}

fn component_row(k: &Kit, name: &str, kind: &str, status: Status) -> El {
    let note = status.note.map(|hint| {
        let (line, color) = match hint {
            Hint::Plain(line) => (line, k.c.text_muted),
            Hint::Error(line) => (line, k.c.danger.fg),
        };
        text(line).font(k.ty.text_small).color(color).wrap()
    });
    row()
        .w_full()
        .px(14.0)
        .py(9.0)
        .min_h(40.0)
        .center_y()
        .gap(12.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    row()
                        .center_y()
                        .gap(8.0)
                        .child(
                            text(name.to_owned())
                                .font(k.ty.ui_medium)
                                .color(k.c.text_base),
                        )
                        .child(
                            text(kind.to_owned())
                                .font(k.ty.text_small)
                                .color(k.c.text_faint),
                        ),
                )
                .children(note),
        )
        .children(status.meta)
        .children(status.actions.map(|actions| actions.center_y()))
}

fn version_text(k: &Kit, version: impl Into<String>, color: Color) -> El {
    text(version.into())
        .font(k.ty.mono)
        .color(color)
        .selectable(true)
}

fn up_to_date_icon(k: &Kit) -> El {
    icon(&icons::CHECK, 13.0)
        .color(k.c.success.icon)
        .role("img")
        .label("Up to date")
}

fn update_status(
    k: &Kit,
    version: &str,
    state: Option<&Update>,
    update_label: String,
    on_update: impl Fn(&mut State) + 'static,
    on_retry: impl Fn(&mut State) + 'static,
) -> Status {
    let current = || Some(version_text(k, version, k.c.text_faint));
    match state {
        None => Status {
            meta: current(),
            note: None,
            actions: None,
        },
        Some(Update::Checking) => Status::busy(k, current(), None),
        Some(Update::Latest) => Status {
            meta: Some(
                row()
                    .center_y()
                    .gap(8.0)
                    .child(version_text(k, version, k.c.text_faint))
                    .child(up_to_date_icon(k)),
            ),
            note: None,
            actions: None,
        },
        Some(Update::Available(next)) => Status {
            meta: Some(
                row()
                    .center_y()
                    .gap(4.0)
                    .label(format!("Version {next} is available"))
                    .child(version_text(k, version, k.c.text_faint))
                    .child(text("→").font(k.ty.mono).color(k.c.text_faint))
                    .child(version_text(k, next.clone(), k.c.text_accent)),
            ),
            note: None,
            actions: Some(
                Button::new("Update")
                    .variant(ButtonVariant::Neutral)
                    .on_press(on_update)
                    .build(k)
                    .label(update_label),
            ),
        },
        Some(Update::Installing(next)) => Status::busy(
            k,
            Some(
                text(format!("Updating to {next}…"))
                    .font(k.ty.text_small)
                    .color(k.c.text_muted),
            ),
            None,
        ),
        Some(Update::Failed { message, log }) => Status {
            meta: current(),
            note: Some(Hint::Error(message.clone())),
            actions: Some(
                row()
                    .center_y()
                    .gap(12.0)
                    .children(copy_log_link(k, true, log))
                    .child(ActionLink::new("Try again", move |s, _| on_retry(s)).build(k)),
            ),
        },
    }
}

fn pi_about(s: &State, k: &Kit) -> El {
    let check_again = || {
        ActionLink::new("Check again", |s, _| s.check_pi_info())
            .subtle()
            .build(k)
    };
    let install = || {
        Button::new("Install pi")
            .variant(ButtonVariant::Neutral)
            .on_press(State::install_pi)
            .build(k)
    };
    let status = match &s.setup.pi {
        PiState::Unknown | PiState::Checking => Status::busy(k, None, None),
        PiState::Installed(info) => update_status(
            k,
            &info.version,
            s.setup.pi_update.as_ref(),
            "Update pi".to_owned(),
            State::update_pi,
            State::check_pi_update,
        ),
        PiState::Missing => Status {
            meta: None,
            note: Some(Hint::Error(
                "pi isn't installed. Piron needs it to run agents.".to_owned(),
            )),
            actions: Some(
                row()
                    .center_y()
                    .gap(12.0)
                    .child(check_again())
                    .child(install()),
            ),
        },
        PiState::Installing => Status::busy(
            k,
            Some(
                text("Installing…")
                    .font(k.ty.text_small)
                    .color(k.c.text_muted),
            ),
            Some(Hint::Plain(
                "Piron also installs Node.js if needed. This may take a minute.".to_owned(),
            )),
        ),
        PiState::Failed { message, log } => Status {
            meta: None,
            note: Some(Hint::Error(message.clone())),
            actions: Some(
                row()
                    .center_y()
                    .gap(12.0)
                    .children(copy_log_link(k, true, log))
                    .child(check_again())
                    .child(install()),
            ),
        },
    };
    component_row(k, "pi", "Coding agent", status)
}

fn agent_tool_about(page: &SettingsPage, tool: AgentTool, k: &Kit) -> El {
    let (name, kind) = match tool {
        AgentTool::Web => ("pi-web-access", "Web access"),
        AgentTool::Browser => ("browse", "Browser use"),
        AgentTool::Computer => ("cua-driver", "Computer use"),
    };
    let open_agent_tools = || {
        Some(
            ActionLink::new("Agent tools", |s, _| {
                s.show_settings_section(Section::AgentTools)
            })
            .a11y_label("Open Agent tools")
            .build(k),
        )
    };
    let entry = page.tools.update(tool);
    let status = if entry.missing {
        Status {
            meta: None,
            note: Some(Hint::Plain(
                "Not installed. Set it up in Agent tools.".to_owned(),
            )),
            actions: open_agent_tools(),
        }
    } else if let Some(version) = &entry.version {
        if matches!(entry.state, Some(Update::Latest)) && entry.needs_permissions {
            Status {
                meta: Some(version_text(k, version, k.c.text_faint)),
                note: Some(Hint::Plain(
                    "Up to date. Re-grant permissions in Agent tools.".to_owned(),
                )),
                actions: open_agent_tools(),
            }
        } else {
            update_status(
                k,
                version,
                entry.state.as_ref(),
                format!("Update {name}"),
                move |s| s.update_agent_tool(tool),
                move |s| s.check_agent_tool_update(tool, true),
            )
        }
    } else if let Some(Update::Failed { message, log }) = &entry.state {
        Status {
            meta: None,
            note: Some(Hint::Error(message.clone())),
            actions: Some(
                row()
                    .center_y()
                    .gap(12.0)
                    .children(copy_log_link(k, true, log))
                    .child(
                        ActionLink::new("Try again", move |s, _| {
                            s.check_agent_tool_update(tool, true)
                        })
                        .build(k),
                    ),
            ),
        }
    } else {
        Status::busy(k, None, None)
    };
    component_row(k, name, kind, status)
}

fn help(k: &Kit) -> El {
    row()
        .w_full()
        .justify_center()
        .center_y()
        .gap(8.0)
        .pt(4.0)
        .child(help_link(
            k,
            "Setup guide",
            "Install pi, sign in to a provider, and enable agent tools.",
            |s, _| s.open_setup_tour(),
        ))
        .child(link_sep(k))
        .child(help_link(
            k,
            "Release notes",
            format!("See what's new in Piron {}.", crate::VERSION),
            |s, tx| {
                s.open_release_notes(crate::VERSION, tx);
            },
        ))
        .child(link_sep(k))
        .child(help_link(
            k,
            "Report a bug",
            "Opens a bug report with your Piron and pi versions filled in.",
            State::report_bug,
        ))
}

fn help_link(
    k: &Kit,
    label: &'static str,
    help: impl Into<String>,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let hover = LinkPaint::new()
        .color(k.c.text_base)
        .underline(k.c.text_base);
    text(label)
        .font(k.ty.ui)
        .color(k.c.text_muted)
        .link(Link::new(0..label.len(), label).hover(hover).help(help))
        .on_link(move |s: &mut State, _, tx| on_press(s, tx))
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

enum Hint {
    Plain(String),
    Error(String),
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

fn two_col_grid(items: Vec<El>, row_gap: f32, col_gap: f32) -> El {
    let mut grid = col().w_full().gap(row_gap);
    let mut iter = items.into_iter();
    while let Some(left) = iter.next() {
        let right = iter.next().unwrap_or_else(|| el().grow(1.0).min_w(0.0));
        grid = grid.child(row().w_full().gap(col_gap).child(left).child(right));
    }
    grid
}

fn toggle_grid(items: Vec<El>) -> El {
    two_col_grid(items, 2.0, 16.0)
}

fn toggle_item(
    k: &Kit,
    label: &str,
    a11y_label: String,
    enabled: bool,
    disabled: bool,
    on_toggle: impl Fn(&mut State) + 'static,
) -> El {
    let indicator = el()
        .size(14.0, 14.0)
        .center()
        .a11y_hidden()
        .child(if enabled {
            icon(&icons::CHECK, 13.0).color(k.c.bg_accent)
        } else {
            el().size(4.5, 4.5).radius(2.25).fill(k.c.border_strong)
        });
    let mut name = text(label.to_owned())
        .font(k.ty.ui)
        .color(if enabled {
            k.c.text_base
        } else {
            k.c.text_faint
        })
        .truncate()
        .grow(1.0)
        .min_w(0.0);
    if !enabled {
        name = name.strike(0, label.len(), Some(k.c.text_faint.alpha(0.45)));
    }
    let mut item = row()
        .grow(1.0)
        .min_w(0.0)
        .px(6.0)
        .py(6.0)
        .min_h(32.0)
        .radius(7.0)
        .center_y()
        .gap(9.0)
        .role("switch")
        .label(a11y_label)
        .checked(enabled)
        .disabled(disabled)
        .focusable(!disabled)
        .focus_ring(2.0, 2.0, k.c.border_focus)
        .help(label)
        .child(indicator)
        .child(name);
    if !disabled {
        item = item
            .cursor(Cursor::Pointer)
            .hover_fill(k.c.hover)
            .on_press(on_toggle);
    }
    item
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
