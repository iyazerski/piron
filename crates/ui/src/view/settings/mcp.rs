use rune::{El, Tx, col, el, row, text};
use rune_kit::{
    Button, ButtonVariant, IconButton, IconButtonVariant, Kit, SegmentedControl, Switch, TextArea,
    TextInput,
};

use super::{
    ActionLink, CONTROL, divided_rows, entity_row, failed, hairline, inline_row, inset, line,
    link_sep, loading, retry_load, section, wide_row,
};
use crate::app::{AddMcpForm, AddMcpKind, SettingsPage, State};
use crate::data::{McpServer, McpState};
use crate::view::icons;
use crate::view::widgets::{busy, dot};

pub(super) fn mcp(page: &SettingsPage, k: &Kit) -> (El, Option<El>) {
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
            let body = retry_load(
                k,
                format!("Couldn't list pi's MCP servers: {why}"),
                busy_all,
                State::load_mcp_servers,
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
            .on_press(|s: &mut State, tx: &mut Tx| {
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
                    Some("Use shell quoting for spaces or a leading #."),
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
