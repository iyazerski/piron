use qrcode::QrCode;
use qrcode::render::svg;
use rune::{Image, TextEdit};
use serde_json::{Value, json};

use super::{QR_SIZE, State};
use crate::data::{Pairing, PhoneLink};

impl State {
    pub fn load_phone(&mut self) {
        self.phone_call(
            "get_phone_link",
            json!({}),
            "Couldn't load the phone's link",
        );
    }

    pub fn link_phone(&mut self) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        let relay = page
            .phone
            .link()
            .is_none()
            .then(|| page.phone.relay.text.trim().to_owned());
        self.phone_call(
            "link_phone",
            json!({ "relay": relay }),
            "Couldn't link a phone",
        );
    }

    pub fn stop_linking_phone(&mut self) {
        self.phone_call("stop_linking_phone", json!({}), "Couldn't stop linking");
    }

    pub fn confirm_unlink(&mut self, phone: Option<String>) {
        if let Some(page) = self.settings_page_mut() {
            page.phone.confirm_unlink = phone;
        }
    }

    pub fn unlink_phone(&mut self, phone: &str) {
        self.confirm_unlink(None);
        self.phone_call(
            "unlink_phone",
            json!({"phone": phone}),
            "Couldn't unlink the phone",
        );
    }

    fn phone_call(&mut self, tool: &'static str, args: Value, failed: &'static str) {
        self.api.call(
            tool,
            args,
            move |s, result: Result<PhoneLink, String>, _| {
                match result {
                    Ok(state) => s.show_phone(state),
                    Err(e) if tool == "get_phone_link" => {
                        if let Some(page) = s.settings_page_mut() {
                            page.phone.error = Some(e);
                        }
                    }
                    Err(e) => s.fail(failed, e),
                }
                s.sync_tick();
            },
        );
    }

    fn show_phone(&mut self, state: PhoneLink) {
        let Some(page) = self.settings_page() else {
            return;
        };
        let shown = page.phone.qr.as_ref().map(|(url, _)| url.as_str());
        let fresh = match &state.pairing {
            Some(Pairing::Waiting { url }) if shown != Some(url) => self
                .images
                .as_ref()
                .and_then(|images| qr_code(images, url))
                .map(|qr| (url.clone(), qr)),
            _ => None,
        };
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        if page.phone.state.is_none() {
            page.phone.relay = TextEdit::new(state.relay.clone());
        }
        let was_waiting = matches!(page.phone.pairing(), Some(Pairing::Waiting { .. }));
        let linked = state.pairing == Some(Pairing::Linked);
        if fresh.is_some() || !matches!(state.pairing, Some(Pairing::Waiting { .. })) {
            page.phone.qr = fresh;
        }
        page.phone.state = Some(state);
        page.phone.error = None;
        if linked {
            if was_waiting {
                self.notify("Phone linked");
            }
            self.stop_linking_phone();
        }
    }
}

fn qr_code(images: &rune::ImageCache, url: &str) -> Option<Image> {
    let code = QrCode::new(url.as_bytes())
        .inspect_err(|e| eprintln!("making the QR code: {e}"))
        .ok()?;
    let svg = code
        .render::<svg::Color>()
        .dark_color(svg::Color("#000000"))
        .light_color(svg::Color("#ffffff"))
        .build();
    Some(images.svg(svg.into_bytes(), QR_SIZE, 2.0))
}
