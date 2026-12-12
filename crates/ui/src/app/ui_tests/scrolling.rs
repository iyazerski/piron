use rune::{Runtime, TextEdit};

use super::{click, runtime, settle};
use crate::app::{ChatPage, Existing, Page, State, Target, Window};
use crate::data::{Message, MessageStatus, Part, Role};

fn send_after_long_reply(ui: &mut Runtime<State>) {
    ui.state.engine_up = true;
    let mut chat = Existing::new("test".into(), None);
    chat.page = Some(vec![Message {
        id: "earlier".into(),
        role: Role::Assistant,
        created_at: 0,
        ended_at: 0,
        status: MessageStatus::Complete,
        parts: vec![Part::Text {
            text: "Earlier reply.\n\n".repeat(40),
        }],
    }]);
    ui.state.page = Page::Chat(Box::new(ChatPage::new(
        0,
        Target::Existing(chat),
        TextEdit::new("Next question"),
    )));
    settle(ui);
    ui.update(|s, tx| s.send(tx));
}

#[test]
fn sent_messages_start_at_the_top_then_follow_the_reply_unless_scrolled_up() {
    for (width, window) in [(420.0, Window::Quick), (1120.0, Window::Main)] {
        let (_rt, mut ui) = runtime(width, window);
        send_after_long_reply(&mut ui);
        settle(&mut ui);
        let elements = ui.elements();
        let viewport = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("transcript"))
            .unwrap();
        let question = elements
            .iter()
            .find(|e| e.text.as_deref() == Some("Next question"))
            .unwrap();
        let top = question.rect[1];
        assert!(
            (top - viewport.rect[1] - 18.0).abs() < 1.0,
            "width={width}, top={top}, viewport={:?}",
            viewport.rect
        );
        let at = ui.state.chat().unwrap().existing().unwrap().pending[0].at;
        let reply = |ui: &mut Runtime<State>, lines: usize| {
            ui.update(|s, tx| s.frame(0, serde_json::json!({
                "chat": {"id":"test", "status":"working", "cwd":"/tmp", "createdAt":"2026-01-01T00:00:00Z"},
                "ids":["earlier", "sent", "reply"],
                "messages":[
                    {"id":"sent", "role":"user", "createdAt":at + 100, "endedAt":at + 100, "status":"complete", "parts":[{"kind":"text", "text":"Next question"}]},
                    {"id":"reply", "role":"assistant", "createdAt":at + 101, "endedAt":at + 101, "status":"streaming", "parts":[{"kind":"text", "text":"Reply line.\n\n".repeat(lines)}]}
                ],
                "queued":[], "turnChanges":[], "olderRemaining":0
            }), tx));
            settle(ui);
            ui.elements()
                .into_iter()
                .find(|e| e.text.as_deref() == Some("Next question"))
                .unwrap()
                .rect[1]
        };
        for lines in [1, 6] {
            let question = reply(&mut ui, lines);
            assert!(
                (question - top).abs() < 1.0,
                "a reply that fits holds the prompt: width={width}, lines={lines}, question={question}"
            );
        }
        assert!(reply(&mut ui, 40) < top - 100.0, "width={width}");
        assert_eq!(
            ui.scroll_at_bottom("transcript"),
            Some(true),
            "width={width}"
        );
        let [x, y, w, h] = viewport.rect;
        ui.wheel(x + w / 2.0, y + h / 2.0, 300.0);
        settle(&mut ui);
        let read = reply(&mut ui, 40);
        assert!(
            (reply(&mut ui, 60) - read).abs() < 1.0,
            "growth doesn't move a chat scrolled up: width={width}"
        );
        let elements = ui.elements();
        let jump = elements
            .iter()
            .find(|e| e.label.as_deref() == Some("Scroll to bottom"))
            .unwrap();
        click(&mut ui, jump);
        reply(&mut ui, 80);
        assert_eq!(
            ui.scroll_at_bottom("transcript"),
            Some(true),
            "width={width}"
        );
        ui.update(|s, tx| {
            s.chat_mut().unwrap().composer = TextEdit::new("Another question");
            s.send(tx);
        });
        settle(&mut ui);
        let elements = ui.elements();
        let question = elements
            .iter()
            .find(|e| e.text.as_deref() == Some("Another question"))
            .unwrap();
        assert!(
            (question.rect[1] - top).abs() < 1.0,
            "the next send must reset the anchor"
        );
    }
}

#[test]
fn sent_prompts_rise_into_place_and_keep_their_bubble_once_written() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    send_after_long_reply(&mut ui);
    let prompt = |ui: &Runtime<State>| {
        ui.elements()
            .into_iter()
            .find(|e| e.key.as_deref().is_some_and(|k| k.starts_with("prompt-")))
            .map(|e| (e.rect[1], e.opacity))
            .unwrap()
    };
    let mut path = Vec::new();
    for _ in 0..6 {
        ui.frame(1.0 / 120.0);
        path.push(prompt(&ui));
    }
    let at = ui.state.chat().unwrap().existing().unwrap().pending[0].at;
    ui.update(|s, tx| s.frame(0, serde_json::json!({
        "chat": {"id":"test", "status":"working", "cwd":"/tmp", "createdAt":"2026-01-01T00:00:00Z"},
        "ids":["earlier", "sent"],
        "messages":[
            {"id":"sent", "role":"user", "createdAt":at + 100, "endedAt":at + 100, "status":"complete", "parts":[{"kind":"text", "text":"Next question"}]}
        ],
        "queued":[], "turnChanges":[], "olderRemaining":0
    }), tx));
    for _ in 0..30 {
        ui.frame(1.0 / 120.0);
        path.push(prompt(&ui));
    }
    settle(&mut ui);
    let (top, opacity) = prompt(&ui);
    assert_eq!(opacity, 1.0);
    assert!(
        path.windows(2)
            .all(|w| w[1].0 <= w[0].0 && w[1].1 >= w[0].1),
        "it scrolls up smoothly without jumping back, pi's copy included: {path:?}"
    );
    assert!(
        path[0].0 > top + 200.0 && path[6].0 > top + 100.0,
        "sending scrolls smoothly from the bottom instead of jumping straight to the top: top={top}, path={:?}",
        &path[..8]
    );
    assert!(
        path[35].0 < top + 40.0,
        "the scroll glide finishes promptly, not slowly: top={top}, at_300ms={}",
        path[35].0
    );

    ui.update(|s, tx| {
        s.chat_mut().unwrap().composer = TextEdit::new("Follow-up question");
        s.send(tx);
    });
    let mut second = Vec::new();
    for _ in 0..12 {
        ui.frame(1.0 / 120.0);
        second.push(prompt(&ui).0);
    }
    settle(&mut ui);
    let second_top = prompt(&ui).0;
    assert!(
        second.windows(2).all(|w| w[1] <= w[0]),
        "second send glides up smoothly without jumping back: {second:?}"
    );
    assert!(
        second[0] > second_top + 40.0 && second[11] < second[0] - 20.0,
        "second send visibly scrolls up: top={second_top}, path={second:?}"
    );
}

#[test]
fn switching_windows_keeps_reading_position_when_scrolled_up() {
    let long_reply = |extra: usize| {
        let mut text = String::from("Opening paragraph of the reply.\n\n");
        for i in 1..=(40 + extra) {
            text.push_str(&format!("Reply paragraph {i}.\n\n"));
        }
        text
    };
    for (width, window) in [(420.0, Window::Quick), (1120.0, Window::Main)] {
        let (_rt, mut ui) = runtime(width, window);
        ui.state.engine_up = true;
        let mut chat = Existing::new("test".into(), None);
        chat.before = vec![Message {
            id: "old".into(),
            role: Role::Assistant,
            created_at: 0,
            ended_at: 0,
            status: MessageStatus::Complete,
            parts: vec![Part::Text {
                text: "Earlier loaded message.\n\n".repeat(10),
            }],
        }];
        chat.page = Some(vec![Message {
            id: "reply".into(),
            role: Role::Assistant,
            created_at: 1,
            ended_at: 1,
            status: MessageStatus::Complete,
            parts: vec![Part::Text {
                text: long_reply(0),
            }],
        }]);
        ui.state.page = Page::Chat(Box::new(ChatPage::new(
            0,
            Target::Existing(chat),
            TextEdit::default(),
        )));
        settle(&mut ui);
        assert_eq!(
            ui.scroll_at_bottom("transcript"),
            Some(true),
            "width={width}: opens at bottom"
        );

        let viewport = ui
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("transcript"))
            .unwrap();
        let [x, y, w, h] = viewport.rect;
        for _ in 0..8 {
            ui.wheel(x + w / 2.0, y + h / 2.0, 220.0);
            ui.frame(1.0 / 60.0);
        }
        settle(&mut ui);
        assert_eq!(
            ui.scroll_at_bottom("transcript"),
            Some(false),
            "width={width}: scrolled up"
        );
        let opening_y = |ui: &Runtime<State>| {
            ui.elements()
                .into_iter()
                .find(|e| e.text.as_deref() == Some("Opening paragraph of the reply."))
                .expect("opening paragraph present")
                .rect[1]
        };
        let before_switch = opening_y(&ui);

        ui.window_focus(false);
        ui.set_live_visible(false);
        ui.update(|s, _| s.visibility_changed(false));
        ui.frame(1.0 / 60.0);

        ui.set_live_visible(true);
        ui.update(|s, _| s.visibility_changed(true));
        ui.window_focus(true);
        settle(&mut ui);

        assert_eq!(
            ui.scroll_at_bottom("transcript"),
            Some(false),
            "width={width}: uncover must not jump back to the bottom"
        );
        assert!(
            (opening_y(&ui) - before_switch).abs() < 1.0,
            "width={width}: uncover shifted reading position from {before_switch} to {}",
            opening_y(&ui)
        );

        ui.update(|s, tx| {
            s.frame(
                0,
                serde_json::json!({
                    "reset": true,
                    "chat": {"id": "test", "status": "idle", "cwd": "/tmp", "createdAt": "2026-01-01T00:00:00Z"},
                    "ids": ["reply"],
                    "messages": [{
                        "id": "reply",
                        "role": "assistant",
                        "createdAt": 1,
                        "endedAt": 2,
                        "status": "complete",
                        "parts": [{"kind": "text", "text": long_reply(5)}]
                    }],
                    "queued": [],
                    "turnChanges": [],
                    "olderRemaining": 1
                }),
                tx,
            )
        });
        settle(&mut ui);

        assert_eq!(
            ui.state.chat().unwrap().existing().unwrap().before.len(),
            1,
            "width={width}: earlier loaded messages stay loaded across re-subscribe"
        );
        assert_eq!(
            ui.scroll_at_bottom("transcript"),
            Some(false),
            "width={width}: reset frame must not jump to the bottom"
        );
        assert!(
            (opening_y(&ui) - before_switch).abs() < 1.0,
            "width={width}: reset frame shifted reading position from {before_switch} to {}",
            opening_y(&ui)
        );

        if window == Window::Quick {
            let jump = ui
                .elements()
                .into_iter()
                .find(|e| e.label.as_deref() == Some("Scroll to bottom"))
                .expect("jump button visible while scrolled up");
            click(&mut ui, &jump);
        } else {
            for _ in 0..12 {
                ui.wheel(x + w / 2.0, y + h / 2.0, -300.0);
                ui.frame(1.0 / 60.0);
            }
            settle(&mut ui);
        }
        assert_eq!(ui.scroll_at_bottom("transcript"), Some(true));

        ui.set_live_visible(false);
        ui.set_live_visible(true);
        ui.update(|s, tx| {
            s.frame(
                0,
                serde_json::json!({
                    "reset": false,
                    "chat": {"id": "test", "status": "working", "cwd": "/tmp", "createdAt": "2026-01-01T00:00:00Z"},
                    "ids": ["reply"],
                    "messages": [{
                        "id": "reply",
                        "role": "assistant",
                        "createdAt": 1,
                        "endedAt": 3,
                        "status": "streaming",
                        "parts": [{"kind": "text", "text": long_reply(20)}]
                    }],
                    "queued": [],
                    "turnChanges": [],
                    "olderRemaining": 1
                }),
                tx,
            )
        });
        settle(&mut ui);
        assert_eq!(
            ui.scroll_at_bottom("transcript"),
            Some(true),
            "width={width}: at-bottom chat keeps following the reply after switching back"
        );
    }
}
