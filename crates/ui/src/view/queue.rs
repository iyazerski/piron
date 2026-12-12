use rune::{Color, El, Tx, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit};

use super::icons;
use crate::app::{ChatPage, State};

/// Insetting the tray past the composer's 16 pt corner radius lets its open bottom sit on the
/// composer's straight top border.
const INSET: f32 = 18.0;

pub fn view(page: &ChatPage, k: &Kit) -> Option<El> {
    let chat = page.existing()?;
    if chat.queued.is_empty() {
        return None;
    }
    let mut header = row()
        .w_full()
        .h(24.0)
        .px(6.0)
        .gap(6.0)
        .center_y()
        .child(icon(&icons::CLOCK, 12.0).color(k.c.icon_faint))
        .child(
            text(format!("{} queued", chat.queued.len()))
                .font(k.ty.small)
                .color(k.c.text_muted),
        )
        .child(rune::spacer());
    if !page.is_working() {
        header = header.child(
            Button::new("Send next")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(State::resume_queue)
                .build(k),
        );
    }
    let accent = k.c.text_accent;
    let hover = k.c.layer_01;
    let mut list = col().w_full();
    for (i, message) in chat.queued.iter().enumerate() {
        let edit_id = message.id.clone();
        let delete_id = edit_id.clone();
        let steer_id = edit_id.clone();
        let mut line = row()
            .w_full()
            .min_h(28.0)
            .pl(6.0)
            .pr(2.0)
            .gap(8.0)
            .center_y()
            .child(
                row().w(12.0).justify_end().child(
                    text((i + 1).to_string())
                        .font(k.ty.small)
                        .color(k.c.text_faint),
                ),
            )
            .child(
                text(message.text.as_str())
                    .font(k.ty.small)
                    .color(k.c.text_muted)
                    .group_color(k.c.text_base)
                    .truncate()
                    .min_w(0.0)
                    .grow(1.0),
            );
        if message.images > 0 {
            line = line.child(
                row()
                    .gap(3.0)
                    .center_y()
                    .label(format!("{} image(s)", message.images))
                    .child(icon(&icons::IMAGE, 12.0).color(k.c.icon_faint))
                    .child(
                        text(message.images.to_string())
                            .font(k.ty.small)
                            .color(k.c.text_faint),
                    ),
            );
        }
        // Pinned over the text end so the hidden actions don't cut long messages short. The
        // opaque fill matches the hovered row and hides the text under it.
        line = line.child(
            row()
                .pin(None, Some(0.0), Some(0.0), Some(0.0))
                .group_opacity(0.0, 1.0)
                .child(rune::el().w(16.0).h_full().linear_gradient(
                    std::f32::consts::FRAC_PI_2,
                    [(0.0, hover.alpha(0.0)), (1.0, hover)],
                ))
                .child(
                    row()
                        .h_full()
                        .pr(2.0)
                        .gap(2.0)
                        .center_y()
                        .corners([0.0, 7.0, 7.0, 0.0])
                        .fill(hover)
                        .child(
                            Button::new("Steer")
                                .variant(ButtonVariant::Ghost)
                                .control_size(ControlSize::Small)
                                .label_with(move |font, _| text("Steer").font(font).color(accent))
                                .help("Send now to the agent")
                                .on_press(move |s: &mut State| s.steer_queued(&steer_id))
                                .build(k),
                        )
                        .child(
                            IconButton::new(&icons::EDIT)
                                .variant(IconButtonVariant::GhostMuted)
                                .label("Edit queued message")
                                .on_press(move |s: &mut State, tx: &mut Tx| {
                                    s.edit_queued(&edit_id, tx)
                                })
                                .build(k),
                        )
                        .child(
                            IconButton::new(&icons::DELETE)
                                .variant(IconButtonVariant::GhostDanger)
                                .label("Delete queued message")
                                .on_press(move |s: &mut State| s.delete_queued(&delete_id))
                                .build(k),
                        ),
                ),
        );
        let mut entry = col()
            .w_full()
            .radius(7.0)
            .fill(Color::TRANSPARENT)
            .group_fill(hover)
            .child(line);
        if let Some(error) = &message.error {
            entry = entry.child(
                text(error.as_str())
                    .font(k.ty.small)
                    .color(k.c.danger.fg)
                    .wrap()
                    .pl(26.0)
                    .pr(8.0)
                    .pb(6.0),
            );
        }
        list = list.child(
            col()
                .w_full()
                .hover_group()
                .child(entry)
                .key(format!("queue-{}", message.id)),
        );
    }
    Some(
        col().key("waiting-messages").w_full().px(INSET).child(
            col()
                .w_full()
                .px(4.0)
                .pt(4.0)
                .pb(4.0)
                .corners([12.0, 12.0, 0.0, 0.0])
                .fill(k.c.text_base.alpha(0.025))
                .border_sides([1.0, 1.0, 0.0, 1.0], k.c.border_base)
                .child(header)
                .child(list.max_h(160.0).scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })),
        ),
    )
}
