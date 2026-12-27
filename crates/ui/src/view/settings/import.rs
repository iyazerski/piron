use rune::{El, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit};

use super::{divided_rows, error_line, inset, line, loading, retry_load, section, setting_row};
use crate::app::{SettingsPage, State};
use crate::data::{HarnessImport, ImportReport};
use crate::labels::plural;
use crate::view::icons;
use crate::view::widgets::busy;

pub(super) fn import(page: &SettingsPage, k: &Kit) -> (El, Option<El>) {
    let state = &page.import;
    let busy_all = state.loading || state.importing.is_some();
    let refresh = if state.loading {
        busy(14.0, k)
    } else {
        IconButton::new(&icons::REFRESH)
            .variant(IconButtonVariant::GhostMuted)
            .label("Check for chats")
            .help("Check again")
            .disabled(busy_all)
            .on_press(State::load_import_status)
            .build(k)
            .key("refresh-import-status")
    };
    let body = import_body(page, k, false);
    (body, Some(refresh))
}

pub(in crate::view) fn import_section(page: &SettingsPage, k: &Kit) -> El {
    import_body(page, k, true)
}

fn import_body(page: &SettingsPage, k: &Kit, in_tour: bool) -> El {
    let state = &page.import;
    let busy_all = state.loading || state.importing.is_some();

    let harnesses = match &state.status {
        None => return loading(k),
        Some(Err(why)) => {
            return retry_load(
                k,
                format!("Couldn't check for chats to import: {why}"),
                busy_all,
                State::load_import_status,
            );
        }
        Some(Ok(harnesses)) => harnesses,
    };

    let mut out = col().w_full().gap(14.0);
    #[cfg(windows)]
    {
        let note = format!(
            "Piron is running in {}. You can import chats between Windows and WSL. For best performance, run Piron in the same environment as your project files.",
            environment(page, false)
        );
        out = out.child(text(note).font(k.ty.text_small).color(k.c.text_base).wrap());
    }

    if let Some(error) = &state.error {
        out = out.child(error_line(k, error));
    }

    if let Some(report) = state.last_report.as_ref().filter(|r| r.failed > 0) {
        out = out.child(failure_banner(report, k));
    }

    let rows: Vec<El> = harnesses
        .iter()
        .map(|item| harness_row(item, page, busy_all, in_tour, k))
        .collect();

    let body = if in_tour {
        divided_rows(k, rows)
    } else {
        let intro = text(
            "Import copies chats into pi's session folder. Originals stay in place and duplicates are skipped.",
        )
        .font(k.ty.text_small)
        .color(k.c.text_muted)
        .wrap();
        col()
            .w_full()
            .gap(16.0)
            .child(intro)
            .child(section(k, "Harnesses", None, divided_rows(k, rows)).key("import-harnesses"))
    };

    out = out.child(body).child(
        text("Import reads local files only. Signing in to OpenAI doesn't download Codex chats.")
            .font(k.ty.text_small)
            .color(k.c.text_muted)
            .wrap(),
    );

    #[cfg(windows)]
    if crate::native_windows() {
        if state.distributions.is_empty() {
            out = out.child(
                Button::new("Find WSL distributions")
                    .disabled(busy_all)
                    .on_press(State::list_import_distributions)
                    .build(k),
            );
        } else {
            for name in &state.distributions {
                let name = name.clone();
                out = out.child(
                    Button::new(format!("Check {name} in WSL"))
                        .disabled(busy_all)
                        .on_press(move |s: &mut State| s.choose_import_distribution(name.clone()))
                        .build(k),
                );
            }
        }
    }

    if in_tour {
        let refresh_btn = row().w_full().justify_center().child(
            Button::new(if state.loading {
                "Checking…"
            } else {
                "Check again"
            })
            .variant(ButtonVariant::GhostMuted)
            .control_size(ControlSize::Small)
            .disabled(busy_all)
            .on_press(State::load_import_status)
            .build(k)
            .key("tour-refresh-import"),
        );
        out = out.child(refresh_btn);
    }

    out
}

#[cfg(windows)]
fn environment(page: &SettingsPage, other: bool) -> String {
    let distro = if other {
        page.import.distribution.as_deref()
    } else {
        crate::wsl::distribution()
    };
    distro.map_or_else(|| "Windows".into(), |name| format!("WSL ({name})"))
}

fn harness_row(
    item: &HarnessImport,
    page: &SettingsPage,
    busy_all: bool,
    in_tour: bool,
    k: &Kit,
) -> El {
    let harness = item.harness;
    let other = item.other;
    let is_importing = page.import.importing == Some((harness, other));
    #[cfg(windows)]
    let label = if page.import.peer.is_some() {
        format!("{} · {}", harness.label(), environment(page, other))
    } else {
        harness.label().to_owned()
    };
    #[cfg(not(windows))]
    let label = harness.label().to_owned();
    let key = if other {
        format!("{}-other", harness.key())
    } else {
        harness.key().to_owned()
    };
    let detail = harness_detail(item);

    let control = if is_importing {
        row()
            .gap(8.0)
            .center_y()
            .child(busy(14.0, k))
            .child(text("Importing…").font(k.ty.ui).color(k.c.text_muted))
    } else if item.unsynced > 0 {
        let action = format!("Import {}", item.unsynced);
        let variant = if in_tour {
            ButtonVariant::Neutral
        } else {
            ButtonVariant::Outline
        };
        Button::new(action)
            .variant(variant)
            .disabled(busy_all)
            .on_press(move |s: &mut State| s.import_chats(harness, other))
            .build(k)
            .label(format!("Import {} chats from {}", item.unsynced, label))
            .key(format!("import-{key}"))
    } else if item.imported > 0 {
        row()
            .gap(6.0)
            .center_y()
            .child(icon(&icons::CHECK, 14.0).color(k.c.success.fg))
            .child(text("Synced").font(k.ty.ui).color(k.c.text_muted))
    } else if item.detected {
        text("No chats").font(k.ty.text_small).color(k.c.text_faint)
    } else {
        text("Not found")
            .font(k.ty.text_small)
            .color(k.c.text_faint)
    };

    setting_row(k, &label, Some(&detail), control).key(format!("import-row-{key}"))
}

fn harness_detail(item: &HarnessImport) -> String {
    if item.total == 0 {
        let reason = item
            .history_error
            .as_deref()
            .unwrap_or("No supported chats found.");
        if item.history_dir.is_empty() {
            return reason.to_owned();
        }
        return format!("{reason} {}", item.history_dir);
    }
    if item.unsynced == 0 {
        return format!("All {} imported.", plural_chats(item.imported));
    }
    if item.imported > 0 {
        return format!(
            "{} ready to import · {} already imported.",
            plural_chats(item.unsynced),
            item.imported
        );
    }
    format!("{} ready to import.", plural_chats(item.unsynced))
}

fn failure_banner(report: &ImportReport, k: &Kit) -> El {
    let mut rows = vec![row().w_full().child(line(
        k,
        format!(
            "{} from {} failed to import.",
            plural_chats(report.failed),
            report.harness.label()
        ),
        k.c.danger.fg,
    ))];
    for err in &report.errors {
        rows.push(row().w_full().child(line(k, err.clone(), k.c.text_muted)));
    }
    inset(k, rows).key("import-report")
}

fn plural_chats(n: usize) -> String {
    plural(n, "chat", "chats")
}
