use rune::{El, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit};

use super::{divided_rows, error_line, inset, line, loading, retry_load, section, setting_row};
use crate::app::{SettingsPage, State};
use crate::data::{Harness, HarnessImport, ImportReport};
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

    let mut out = col().w_full().gap(20.0);

    if let Some(error) = &state.error {
        out = out.child(error_line(k, error));
    }

    if let Some(report) = &state.last_report {
        out = out.child(report_banner(report, k));
    }

    let rows: Vec<El> = harnesses
        .iter()
        .map(|item| harness_row(item, state.importing, busy_all, in_tour, k))
        .collect();

    let body = if in_tour {
        divided_rows(k, rows)
    } else {
        let intro = text(
            "Bring existing chats from Claude Code or Codex into pi's session folder. Already-imported chats are skipped automatically.",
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

    out = out.child(body);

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

fn harness_row(
    item: &HarnessImport,
    importing: Option<Harness>,
    busy_all: bool,
    in_tour: bool,
    k: &Kit,
) -> El {
    let harness = item.harness;
    let is_importing = importing == Some(harness);
    let detail = harness_detail(item);

    let control = if is_importing {
        row()
            .gap(8.0)
            .center_y()
            .child(busy(14.0, k))
            .child(text("Importing…").font(k.ty.ui).color(k.c.text_muted))
    } else if item.unsynced > 0 {
        let label = format!("Import {}", item.unsynced);
        let variant = if in_tour {
            ButtonVariant::Contrast
        } else {
            ButtonVariant::Outline
        };
        Button::new(label)
            .variant(variant)
            .disabled(busy_all)
            .on_press(move |s: &mut State| s.import_chats(harness))
            .build(k)
            .label(format!(
                "Import {} chats from {}",
                item.unsynced,
                harness.label()
            ))
            .key(format!("import-{}", harness.key()))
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

    setting_row(k, harness.label(), Some(&detail), control)
        .key(format!("import-row-{}", harness.key()))
}

fn harness_detail(item: &HarnessImport) -> String {
    if !item.detected {
        return "Not detected on this machine.".to_owned();
    }
    if item.total == 0 {
        return "Detected · No chats found.".to_owned();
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

fn report_banner(report: &ImportReport, k: &Kit) -> El {
    let mut rows = Vec::new();
    let summary = if report.imported > 0 {
        format!(
            "Imported {} from {}.",
            plural_chats(report.imported),
            report.harness.label()
        )
    } else if report.failed > 0 {
        format!("Couldn't import chats from {}.", report.harness.label())
    } else {
        format!("No new chats to import from {}.", report.harness.label())
    };
    let color = if report.failed > 0 && report.imported == 0 {
        k.c.danger.fg
    } else {
        k.c.text_base
    };
    rows.push(row().w_full().child(line(k, summary, color)));
    if report.failed > 0 {
        rows.push(row().w_full().child(line(
            k,
            format!("{} failed to convert.", plural_chats(report.failed)),
            k.c.danger.fg,
        )));
        for err in &report.errors {
            rows.push(row().w_full().child(line(k, err.clone(), k.c.text_muted)));
        }
    }
    inset(k, rows).key("import-report")
}

fn plural_chats(n: usize) -> String {
    if n == 1 {
        "1 chat".to_owned()
    } else {
        format!("{n} chats")
    }
}
