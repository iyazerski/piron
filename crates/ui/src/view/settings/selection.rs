use rune::{Cursor, El, col, el, row, text};
use rune_kit::{Kit, Switch};

use crate::app::State;
use crate::view::widgets;

const MIN_RAIL_WIDTH: f32 = 192.0;
const VISIBLE_ROWS: usize = 8;
const ROW_HEIGHT: f32 = 32.0;

pub(super) fn panel(k: &Kit, key: &str, rows: Option<impl Iterator<Item = El>>, detail: El) -> El {
    let panel = match rows {
        Some(rows) => split(k, key, rows, detail),
        None => detail,
    };
    panel
        .radius(k.radius.lg)
        .border(1.0, k.c.border_muted)
        .border_layout()
}

fn split(k: &Kit, key: &str, rows: impl Iterator<Item = El>, detail: El) -> El {
    let panel_key = format!("{key}-panel");
    let stacked = rune::memo::layout_with(&panel_key, |rect| rect[2] < MIN_RAIL_WIDTH + 290.0)
        .unwrap_or(false);
    // Stretch the rail to the card, not the height of its scrollable list.
    let rail = col().key(format!("{key}-rail")).border_layout().child(
        col()
            .key(format!("{key}-sources"))
            .w_full()
            .padding(7.0)
            .gap(3.0)
            .max_h(if stacked { 170.0 } else { 388.0 })
            .scroll(rune::ScrollSpec::default())
            .children(rows),
    );
    let split = if stacked {
        col()
            .child(
                rail.w_full()
                    .border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_muted),
            )
            .child(detail)
    } else {
        row()
            .items_stretch()
            .child(
                rail.w_frac(0.32)
                    .min_w(MIN_RAIL_WIDTH)
                    .border_sides([0.0, 1.0, 0.0, 0.0], k.c.border_muted),
            )
            .child(detail.grow(1.0).min_w(0.0))
    };
    split.key(panel_key).w_full()
}

pub(super) fn source_button(k: &Kit, mark: El, name: &str, selected: bool, label: String) -> El {
    let (font, color, mark) = if selected {
        (k.ty.ui_medium, k.c.text_base, mark.color(k.c.icon_accent))
    } else {
        (k.ty.ui, k.c.icon_base, mark)
    };
    let mut button = col()
        .w_full()
        .pl(14.0)
        .pr(10.0)
        .py(11.0)
        .gap(5.0)
        .radius(k.radius.md)
        .child(
            row().w_full().center_y().gap(8.0).child(mark).child(
                text(name.to_owned())
                    .font(font)
                    .color(color)
                    .grow(1.0)
                    .truncate(),
            ),
        );
    if selected {
        button = button.child(
            el().key("selection")
                .pin(Some(0.0), Some(10.0), None, Some(10.0))
                .w(3.0)
                .radius(1.5)
                .fill(k.c.bg_accent)
                .a11y_hidden(),
        );
    }
    k.interactive(button)
        .role("button")
        .checked(selected)
        .label(label.clone())
        .help(label)
        .focusable(true)
        .focus_ring(2.0, 2.0, k.c.border_focus)
}

pub(super) fn switch_list(k: &Kit, key: String, rows: impl ExactSizeIterator<Item = El>) -> El {
    let count = rows.len();
    let list = col().w_full().children(rows);
    if count <= VISIBLE_ROWS {
        return list;
    }
    // Leave half a row visible to hint that the list continues.
    let height = (VISIBLE_ROWS as f32 + 0.5) * ROW_HEIGHT;
    widgets::visible_scroll_bar(k, key, height, list)
}

pub(super) fn switch_row(
    k: &Kit,
    name: &str,
    a11y_label: String,
    on: bool,
    disabled: bool,
    toggle: impl Fn(&mut State) + Clone + 'static,
) -> El {
    let mut label = text(name.to_owned())
        .font(if on { k.ty.ui_medium } else { k.ty.ui })
        .color(if on { k.c.text_base } else { k.c.text_muted })
        .grow(1.0)
        .truncate()
        .help(name);
    if !disabled {
        label = label
            .cursor(Cursor::Pointer)
            .on_press(toggle.clone())
            .focusable(false);
    }
    row()
        .w_full()
        .h(ROW_HEIGHT)
        .center_y()
        .gap(8.0)
        .child(label)
        .child(
            Switch::new(on)
                .hide_label()
                .label(a11y_label)
                .disabled(disabled)
                .on_toggle(toggle)
                .build(k),
        )
}
