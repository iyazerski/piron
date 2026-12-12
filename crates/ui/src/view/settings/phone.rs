use rune::{El, SurfaceFit, Tx, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, Kit, SegmentedControl, TextInput};

use super::{
    ActionLink, CONTROL, divided_rows, entity_row, error_line, loading, section, setting_row,
    wide_row,
};
use crate::app::{QR_SIZE, SettingsPage, State};
use crate::data::{LinkStatus, Notify, Pairing, RelayLink};
use crate::view::icons;
use crate::view::widgets::{busy, dot};

pub(super) fn phone(page: &SettingsPage, k: &Kit) -> El {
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
            out = out.child(match &page.phone.error {
                Some(why) => error_line(k, why),
                None => loading(k),
            });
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
                .on_press(move |_: &mut State, tx: &mut Tx| tx.copy(&link))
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
