use rune::{Runtime, TextEdit};
use serde_json::json;

use super::{
    by_key, by_text, click, click_key, click_label, click_text, has_text, message_ui, runtime,
    settle, single_message_ui,
};
use crate::app::{
    ChangeTarget, Changes, ChatPage, DiffPage, Existing, Page, Section, State, Target, Window,
};
use crate::data::{Message, MessageStatus, Part, Role, ToolState};

fn stream(ui: &mut Runtime<State>, parts: serde_json::Value) {
    ui.state.engine_up = true;
    ui.update(|s, tx| s.frame(0, json!({
        "chat": {"id":"test", "status":"working", "cwd":"/tmp", "createdAt":"2026-01-01T00:00:00Z"},
        "ids":["message", "reply"],
        "messages":[{"id":"reply", "role":"assistant", "createdAt":2, "endedAt":2, "status":"streaming", "parts":parts}],
        "queued":[], "turnChanges":[], "olderRemaining":0
    }), tx));
    ui.frame(0.0);
}

fn min_alpha_in(ui: &mut Runtime<State>, rect: [f32; 4]) -> Option<f32> {
    let [x0, y0, w, h] = rect;
    ui.paint_buffers_mut()
        .instances
        .iter()
        .filter(|i| {
            i.params[1] > 0.0
                && i.rect[0] >= x0 - 1.0
                && i.rect[1] >= y0 - 1.0
                && i.rect[0] + i.rect[2] <= x0 + w + 1.0
                && i.rect[1] + i.rect[3] <= y0 + h + 1.0
        })
        .map(|i| i.fill[3])
        .reduce(f32::min)
}

#[test]
fn streamed_paragraphs_reveal_in_reading_order() {
    let (_rt, mut ui) = single_message_ui(Role::User, "Check");
    stream(&mut ui, json!([{"kind":"text","text":"Checking"}]));
    settle(&mut ui);

    let first = format!("Checking{}", " more".repeat(36));
    let second = "Second paragraph starts here.";
    let third = "Third paragraph.";
    let reply = format!("{first}\n\n{second}");
    stream(&mut ui, json!([{"kind":"text","text":reply}]));
    ui.frame(0.04);
    assert!(
        by_text(&ui.elements(), second).is_none(),
        "second paragraph must wait until the first finishes fading"
    );
    let first_rect = by_text(&ui.elements(), &first).unwrap().rect;

    // Another chunk arriving during the burst must queue behind both earlier paragraphs.
    stream(
        &mut ui,
        json!([{"kind":"text","text":format!("{reply}\n\n{third}")}]),
    );
    let mut saw_second = false;
    let mut saw_third = false;
    for _ in 0..45 {
        ui.frame(1.0 / 30.0);
        let elems = ui.elements();
        if let Some(el) = by_text(&elems, second) {
            if !saw_second {
                let first_min = min_alpha_in(&mut ui, first_rect).unwrap_or(0.0);
                assert!(
                    first_min >= 0.99,
                    "first paragraph must be opaque before second appears (min alpha {first_min})"
                );
                saw_second = true;
            }
            if by_text(&elems, third).is_some() && !saw_third {
                let second_min = min_alpha_in(&mut ui, el.rect).unwrap_or(0.0);
                assert!(
                    second_min >= 0.99,
                    "second paragraph must be opaque before third appears (min alpha {second_min})"
                );
                saw_third = true;
            }
        } else {
            assert!(
                by_text(&elems, third).is_none(),
                "third paragraph must not appear before the second"
            );
        }
    }
    assert!(saw_second && saw_third);
    assert!(!ui.animating());
}

#[test]
fn later_chunks_never_shorten_an_active_fade() {
    let (_rt, mut ui) = single_message_ui(Role::User, "Check");
    stream(&mut ui, json!([{"kind":"text","text":"Checking"}]));
    settle(&mut ui);

    let first = format!("Checking{}", " more".repeat(30));
    stream(&mut ui, json!([{"kind":"text","text":first}]));
    let first_fade = ui.state.chat().unwrap().existing().unwrap().reveal.fade;
    assert!(first_fade >= 0.32, "expected burst fade, got {first_fade}");

    // Advance partway into the active fade, then append a single word to the same paragraph.
    for _ in 0..6 {
        ui.frame(1.0 / 30.0);
    }
    stream(
        &mut ui,
        json!([{"kind":"text","text":format!("{first} tail")}]),
    );
    let second_fade = ui.state.chat().unwrap().existing().unwrap().reveal.fade;
    assert!(
        second_fade >= first_fade,
        "fade shortened from {first_fade} to {second_fade} while earlier words were still fading"
    );
}

#[test]
fn large_reply_bursts_catch_up_then_resume_fading() {
    let (_rt, mut ui) = single_message_ui(Role::User, "Check");
    stream(&mut ui, json!([{"kind":"text","text":"Checking"}]));
    settle(&mut ui);
    let burst = format!("Checking{}\n\nDone.", " more".repeat(120));
    stream(&mut ui, json!([{"kind":"text","text":burst}]));
    assert!(!ui.animating(), "a large backlog should land at once");

    stream(
        &mut ui,
        json!([{"kind":"text","text":format!("{burst} Next step.")}]),
    );
    assert!(ui.animating());
}

#[test]
fn streamed_words_and_tools_fade_in_without_moving_existing_content() {
    let (_rt, mut ui) = single_message_ui(Role::User, "Check");
    stream(&mut ui, json!([{"kind":"text","text":"Checking"}]));
    settle(&mut ui);
    let prose = json!({"kind":"text","text":"Checking files"});
    stream(&mut ui, json!([prose]));
    assert!(ui.animating(), "appended words should fade in");
    settle(&mut ui);
    assert!(!ui.animating(), "the fade should stop once caught up");

    let tool = |id: &str, state: &str| json!({"kind":"tool","id":id,"name":"read","subject":id,"state":state,"calls":[]});
    let first = tool("one.rs", "done");
    stream(&mut ui, json!([prose, first]));
    settle(&mut ui);
    let first_rect = by_text(&ui.elements(), "one.rs").unwrap().rect;
    stream(&mut ui, json!([prose, first, tool("two.rs", "running")]));
    ui.frame(0.04);
    let entering = ui.elements();
    let second = by_text(&entering, "two.rs").unwrap();
    assert!(second.opacity > 0.0 && second.opacity < 1.0);
    assert_eq!(by_text(&entering, "one.rs").unwrap().rect, first_rect);
    settle(&mut ui);
    assert!(by_text(&ui.elements(), "two.rs").unwrap().rect[1] < second.rect[1]);

    stream(&mut ui, json!([prose, first, tool("two.rs", "done")]));
    ui.frame(0.04);
    let changing = ui.elements();
    let running = by_key(&changing, "running").unwrap();
    assert!(running.exiting && running.opacity > 0.0 && running.opacity < 1.0);
    assert!(
        changing
            .iter()
            .any(|e| e.key.as_deref() == Some("result") && e.opacity > 0.0 && e.opacity < 1.0)
    );
    assert_eq!(by_text(&changing, "two.rs").unwrap().opacity, 1.0);
}

#[test]
fn reasoning_rows_expand_and_collapse_smoothly_without_jumping_the_icon() {
    let thought_text = (1..=10)
        .map(|i| format!("Reasoning line {i} explaining the step in detail."))
        .collect::<Vec<_>>()
        .join("\n");
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.state.engine_up = true;
    let mut chat = Existing::new("test".into(), None);
    chat.open_groups.insert("reply#worked".into(), true);
    chat.open_groups.insert("reply#0".into(), true);
    chat.open_groups.insert("solo#worked".into(), true);
    chat.page = Some(vec![
        Message {
            id: "earlier".into(),
            role: Role::Assistant,
            created_at: 0,
            ended_at: 0,
            status: MessageStatus::Complete,
            parts: vec![Part::Text {
                text: "Earlier context.\n\n".repeat(30),
            }],
        },
        Message {
            id: "reply".into(),
            role: Role::Assistant,
            created_at: 1,
            ended_at: 2,
            status: MessageStatus::Complete,
            parts: vec![
                Part::Tool {
                    id: "t1".into(),
                    name: "read".into(),
                    subject: Some("a.rs".into()),
                    error: None,
                    state: ToolState::Done,
                    calls: Vec::new(),
                },
                Part::Thinking {
                    text: thought_text.clone(),
                },
                Part::Tool {
                    id: "t2".into(),
                    name: "edit".into(),
                    subject: Some("b.rs".into()),
                    error: None,
                    state: ToolState::Done,
                    calls: Vec::new(),
                },
                Part::Text {
                    text: "Done updating the files.".into(),
                },
            ],
        },
        Message {
            id: "solo".into(),
            role: Role::Assistant,
            created_at: 3,
            ended_at: 4,
            status: MessageStatus::Complete,
            parts: vec![
                Part::Thinking { text: thought_text },
                Part::Text {
                    text: "Standalone answer.".into(),
                },
            ],
        },
    ]);
    ui.state.page = Page::Chat(Box::new(ChatPage::new(
        0,
        Target::Existing(chat),
        TextEdit::default(),
    )));
    settle(&mut ui);

    let find_key = |ui: &Runtime<State>, key: &str| {
        ui.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing element {key}"))
    };
    let thought = find_key(&ui, "thought-reply#0:1");
    let closed_h = thought.rect[3];
    let head_y = thought.rect[1];
    let head = ui
        .elements()
        .into_iter()
        .find(|e| e.path.starts_with(&thought.path) && e.key.as_deref() == Some("head"))
        .unwrap();
    let head_path = format!("{}/head", thought.path);
    let head_sizes: Vec<(String, f32, f32)> = ui
        .elements()
        .into_iter()
        .filter(|e| e.path.starts_with(&head_path))
        .map(|e| (e.path, e.rect[2], e.rect[3]))
        .collect();
    assert!(
        head_sizes
            .iter()
            .any(|(_, w, h)| (*w - 14.0).abs() < 0.5 && (*h - 14.0).abs() < 0.5),
        "thought icon present in head: {head_sizes:?}"
    );
    let click_at = |ui: &mut Runtime<State>, rect: [f32; 4]| {
        let (x, y) = (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
        ui.pointer_down(x, y);
        ui.pointer_up(x, y);
    };
    let sample = |ui: &mut Runtime<State>,
                  key: &str,
                  expected_head: Option<&[(String, f32, f32)]>| {
        let mut frames = Vec::new();
        for _ in 0..36 {
            ui.frame(1.0 / 120.0);
            let els = ui.elements();
            let row = els.iter().find(|e| e.key.as_deref() == Some(key)).unwrap();
            let body_opacity = els
                .iter()
                .find(|e| e.path.starts_with(&row.path) && e.key.as_deref() == Some("body"))
                .map(|e| e.opacity);
            if let Some(expected) = expected_head {
                for (path, w, h) in expected {
                    let el = els
                        .iter()
                        .find(|e| e.path == *path && !e.exiting)
                        .unwrap_or_else(|| panic!("missing head element {path}"));
                    assert!(
                        (el.rect[2] - *w).abs() < 0.5 && (el.rect[3] - *h).abs() < 0.5,
                        "head element {path} resized unexpectedly: expected ({w}, {h}), got {:?}",
                        el.rect
                    );
                }
            }
            frames.push((row.rect[1], row.rect[3], body_opacity));
        }
        frames
    };

    click_at(&mut ui, head.rect);
    let expand = sample(&mut ui, "thought-reply#0:1", Some(&head_sizes));
    settle(&mut ui);
    let open_h = find_key(&ui, "thought-reply#0:1").rect[3];
    assert!(
        open_h > closed_h + 100.0,
        "thought expanded: {closed_h} -> {open_h}"
    );
    assert!(
        expand[0].1 < closed_h + (open_h - closed_h) * 0.25,
        "expand animates smoothly instead of jumping open: closed={closed_h}, open={open_h}, frames={:?}",
        &expand[..5]
    );
    assert!(
        expand.windows(2).all(|w| w[1].1 >= w[0].1 - 0.1),
        "expand height increases monotonically: {expand:?}"
    );
    assert!(
        expand[35].1 > closed_h + (open_h - closed_h) * 0.85,
        "expand completes promptly: closed={closed_h}, open={open_h}, at_300ms={}",
        expand[35].1
    );
    assert!(
        expand.iter().all(|f| (f.0 - head_y).abs() < 1.5),
        "header stays under the cursor while expanding: head_y={head_y}, frames={expand:?}"
    );

    let head = ui
        .elements()
        .into_iter()
        .find(|e| e.path.starts_with(&thought.path) && e.key.as_deref() == Some("head"))
        .unwrap();
    click_at(&mut ui, head.rect);
    let collapse = sample(&mut ui, "thought-reply#0:1", Some(&head_sizes));
    settle(&mut ui);
    assert!(
        (find_key(&ui, "thought-reply#0:1").rect[3] - closed_h).abs() < 0.5,
        "thought returned to closed height"
    );
    assert!(
        collapse[0].1 > open_h - (open_h - closed_h) * 0.25,
        "collapse animates smoothly instead of jumping shut: closed={closed_h}, open={open_h}, frames={:?}",
        &collapse[..5]
    );
    assert!(
        collapse.windows(2).all(|w| w[1].1 <= w[0].1 + 0.1),
        "collapse height decreases monotonically: {collapse:?}"
    );
    for (i, (e, c)) in expand.iter().zip(&collapse).enumerate() {
        let mirror_h = closed_h + open_h - e.1;
        assert!(
            (c.1 - mirror_h).abs() < 2.0,
            "frame {i}: collapse height {} should mirror expand {} (expected {mirror_h})",
            c.1,
            e.1
        );
        if let (Some(eo), Some(co)) = (e.2, c.2) {
            assert!(
                (eo + co - 1.0).abs() < 0.06,
                "frame {i}: collapse opacity {co} should mirror expand opacity {eo}"
            );
        }
    }

    let solo = find_key(&ui, "thinking-solo#0");
    let solo_closed = solo.rect[3];
    let solo_head = ui
        .elements()
        .into_iter()
        .find(|e| e.path.starts_with(&solo.path) && e.key.as_deref() == Some("head"))
        .unwrap();
    click_at(&mut ui, solo_head.rect);
    let solo_expand = sample(&mut ui, "thinking-solo#0", None);
    settle(&mut ui);
    let solo_open = find_key(&ui, "thinking-solo#0").rect[3];
    assert!(solo_open > solo_closed + 100.0);
    let solo_head = ui
        .elements()
        .into_iter()
        .find(|e| e.path.starts_with(&solo.path) && e.key.as_deref() == Some("head"))
        .unwrap();
    click_at(&mut ui, solo_head.rect);
    let solo_collapse = sample(&mut ui, "thinking-solo#0", None);
    settle(&mut ui);
    assert!((find_key(&ui, "thinking-solo#0").rect[3] - solo_closed).abs() < 0.5);
    for (i, (e, c)) in solo_expand.iter().zip(&solo_collapse).enumerate() {
        let mirror_h = solo_closed + solo_open - e.1;
        assert!(
            (c.1 - mirror_h).abs() < 2.0,
            "solo frame {i}: collapse height {} should mirror expand {} (expected {mirror_h})",
            c.1,
            e.1
        );
    }
}

#[test]
fn clicking_a_tool_call_shows_the_whole_command() {
    let command = "cd /repo && \\\n  cargo test --workspace --all-features -- --nocapture";
    let (_rt, mut ui) = message_ui(
        Role::Assistant,
        Part::Tool {
            id: "t1".into(),
            name: "bash".into(),
            subject: Some(command.into()),
            error: None,
            state: ToolState::Done,
            calls: Vec::new(),
        },
    );
    click_text(&mut ui, "Ran 1 command");
    assert!(!has_text(&ui.elements(), command));
    let toggle = |ui: &mut Runtime<State>| {
        let els = ui.elements();
        let row = by_key(&els, "tool-message#0#tool#t1").unwrap();
        let head = els
            .iter()
            .find(|e| e.path.starts_with(&row.path) && e.key.as_deref() == Some("head"))
            .unwrap();
        click(ui, head);
    };
    toggle(&mut ui);
    assert!(has_text(&ui.elements(), command));
    toggle(&mut ui);
    assert!(!has_text(&ui.elements(), command));
}

#[test]
fn codemode_previews_the_input_and_expands_to_the_script_and_error() {
    let code = "const data = load(\"results\");\nreturn data.length";
    let error = "TypeError: data is undefined";
    let (_rt, mut ui) = message_ui(
        Role::Assistant,
        Part::Tool {
            id: "script".into(),
            name: "codemode".into(),
            subject: Some(code.into()),
            error: Some(error.into()),
            state: ToolState::Failed,
            calls: Vec::new(),
        },
    );
    click_text(&mut ui, "Ran 1 script");
    assert!(has_text(&ui.elements(), &code.replace('\n', " ")));
    assert!(!has_text(&ui.elements(), error));
    click_text(&mut ui, "Codemode");
    assert!(has_text(&ui.elements(), code));
    assert!(has_text(&ui.elements(), error));
    click_text(&mut ui, "Codemode");
    assert!(!has_text(&ui.elements(), code));
}

#[test]
fn codemode_keeps_helper_code_out_of_headers_and_shows_nested_jobs() {
    let code = r#"define("verify", async () => tools.background_job({action:"start",title:"Test",command:"cargo test",timeout_seconds:300}))"#;
    let (_rt, mut ui) = message_ui(
        Role::Assistant,
        Part::Tool {
            id: "definition".into(),
            name: "codemode".into(),
            subject: Some(code.into()),
            error: None,
            state: ToolState::Done,
            calls: Vec::new(),
        },
    );
    click_text(&mut ui, "Ran 1 script");
    assert!(!has_text(&ui.elements(), code));
    click_text(&mut ui, "Codemode");
    assert!(has_text(&ui.elements(), code));

    let (_rt, mut ui) = message_ui(
        Role::Assistant,
        Part::Tool {
            id: "check".into(),
            name: "codemode".into(),
            subject: None,
            error: None,
            state: ToolState::Done,
            calls: vec![crate::data::NestedCall {
                id: "inner".into(),
                name: "background_job".into(),
                subject: Some("cargo test".into()),
                state: ToolState::Done,
                error: None,
            }],
        },
    );
    click_text(&mut ui, "1 background job action");
    assert!(has_text(&ui.elements(), "Codemode"));
    assert!(has_text(&ui.elements(), "Background"));
    assert!(has_text(&ui.elements(), "· cargo test"));
    click_text(&mut ui, "Codemode");
    assert!(!has_text(&ui.elements(), "· cargo test"));
}

#[test]
fn partial_tool_output_stays_marked_until_the_final_result_arrives() {
    let (_rt, mut ui) = message_ui(
        Role::Assistant,
        Part::Tool {
            id: "outer".into(),
            name: "agent".into(),
            subject: None,
            error: None,
            state: ToolState::Done,
            calls: vec![crate::data::NestedCall {
                id: "inner".into(),
                name: "bash".into(),
                subject: Some("cargo test".into()),
                state: ToolState::Done,
                error: None,
            }],
        },
    );
    click_text(&mut ui, "Ran 1 command");
    for running in [true, false] {
        ui.update(|s, _| {
            let chat = s.chat_mut().unwrap().existing_mut().unwrap();
            chat.tool_outputs.insert(
                "outer".into(),
                Some(Ok(crate::data::ToolOutput {
                    args: serde_json::Value::Null,
                    text: "test output".into(),
                    truncated: false,
                    running,
                })),
            );
        });
        settle(&mut ui);
        let elements = ui.elements();
        assert!(has_text(&elements, "test output"));
        assert_eq!(
            has_text(&elements, "Live snapshot. Close and reopen to refresh."),
            running
        );
    }
}

#[test]
fn failed_turns_point_bad_keys_to_models() {
    let error = |error: &str| Part::Error {
        error: error.into(),
        attempts: 1,
    };
    let (_rt, ui) = message_ui(Role::Assistant, error("503 no available server"));
    let elements = ui.elements();
    assert!(
        elements
            .iter()
            .any(|e| e.text.as_deref() == Some("Send a message to try again."))
    );
    assert!(
        !elements
            .iter()
            .any(|e| e.label.as_deref() == Some("Open Models"))
    );

    let (_rt, mut ui) = message_ui(
        Role::Assistant,
        error("OpenAI API error (401): Incorrect API key provided: sk-proj-****-123."),
    );
    let elements = ui.elements();
    assert!(
        elements
            .iter()
            .any(|e| e.text.as_deref() == Some("Check the API key or sign in again."))
    );
    let open = elements
        .iter()
        .find(|e| e.label.as_deref() == Some("Open Models"))
        .unwrap();
    click(&mut ui, open);
    assert_eq!(
        ui.state.settings_page().map(|p| p.section),
        Some(Section::Models)
    );
}

#[test]
fn changed_files_jump_to_a_folded_diff_in_patch_order() {
    for (width, window) in [(1120.0, Window::Main), (340.0, Window::Quick)] {
        let (_rt, mut ui) = runtime(width, window);
        ui.state.engine_up = true;
        let mut chat = Existing::new("test".into(), None);
        let patch = format!(
            "diff --git a/README b/README\n@@ -0,0 +1,80 @@\n{}diff --git a/src/lib.rs b/src/lib.rs\n@@ -1,2 +1,1 @@\n-old\n-obsolete\n+target_line\n",
            "+context\n".repeat(80)
        );
        let mut page = DiffPage::new(&patch, false);
        page.diff.set_collapsed(1, true);
        chat.changes = Some(Changes::Ready(Box::new(page)));
        ui.state.page = Page::Chat(Box::new(ChatPage::new(
            0,
            Target::Existing(chat),
            TextEdit::default(),
        )));
        settle(&mut ui);

        if window == Window::Quick {
            click_label(&mut ui, "Show changed files");
        }
        let elements = ui.elements();
        assert!(has_text(&elements, "+1") && has_text(&elements, "−2"));
        assert!(!has_text(&elements, "−0"));
        click_text(&mut ui, "src");
        assert!(!has_text(&ui.elements(), "lib.rs"));
        assert!(!has_text(&ui.elements(), "−2"));
        click_text(&mut ui, "src");
        click_text(&mut ui, "lib.rs");
        let elements = ui.elements();
        let [x, y, w, h] = by_key(&elements, "turn-diff").unwrap().rect;
        let [tx, ty, _, th] = by_text(&elements, "target_line").unwrap().rect;
        assert!(
            tx >= x && tx < x + w && ty >= y && ty + th <= y + h,
            "target outside diff: {tx} {ty} {th}, {x} {y} {w} {h}"
        );
        click_label(&mut ui, "Hide changed files");
        assert!(by_key(&ui.elements(), "changes-tree").is_none());
    }
}

#[test]
fn chat_changes_shows_refresh_button_and_keeps_diff_visible_while_refreshing() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.state.engine_up = true;
    let mut chat = Existing::new("test".into(), None);
    let patch = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1,2 @@\n one\n+two\n";
    chat.changes = Some(Changes::Ready(Box::new(DiffPage::new(patch, false))));
    chat.changes_of = ChangeTarget::Chat;
    ui.state.page = Page::Chat(Box::new(ChatPage::new(
        0,
        Target::Existing(chat),
        TextEdit::default(),
    )));
    settle(&mut ui);

    let refresh = ui
        .elements()
        .into_iter()
        .find(|e| e.label.as_deref() == Some("Refresh changes"))
        .expect("refresh button visible on chat changes");
    click(&mut ui, &refresh);
    settle(&mut ui);

    let chat = ui.state.chat().unwrap().existing().unwrap();
    assert!(chat.changes_loading, "refresh marks changes as loading");
    assert!(
        matches!(chat.changes, Some(Changes::Ready(_))),
        "refresh keeps the current diff visible while reloading"
    );

    ui.update(|s, _| {
        let chat = s.chat_mut().unwrap().existing_mut().unwrap();
        chat.changes_of = ChangeTarget::Turn("1".into());
        chat.changes_loading = false;
    });
    settle(&mut ui);
    assert!(
        ui.elements()
            .into_iter()
            .all(|e| e.label.as_deref() != Some("Refresh changes")),
        "finished turn changes hide the refresh button"
    );
}

#[test]
fn diff_comments_add_edit_persist_and_send_together() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.state.engine_up = true;
    let mut chat = Existing::new("test".into(), None);
    let patch = concat!(
        "diff --git a/src/a.rs b/src/a.rs\n",
        "--- a/src/a.rs\n",
        "+++ b/src/a.rs\n",
        "@@ -1,3 +1,3 @@\n",
        " unchanged_line\n",
        "-old_value\n",
        "+new_value\n",
        " tail_line\n",
    );
    chat.changes = Some(Changes::Ready(Box::new(DiffPage::new(patch, false))));
    chat.changes_of = ChangeTarget::Turn("1".into());
    ui.state.page = Page::Chat(Box::new(ChatPage::new(
        0,
        Target::Existing(chat),
        TextEdit::default(),
    )));
    settle(&mut ui);

    // Click the + button on the added line and verify typing j/k stays in the comment editor.
    let add_on_line = |ui: &mut Runtime<State>, snippet: &str, body: &str| {
        let elements = ui.elements();
        let line_el = by_text(&elements, snippet).unwrap_or_else(|| panic!("missing {snippet}"));
        let [lx, ly, _, lh] = line_el.rect;
        ui.pointer_move(lx + 4.0, ly + lh / 2.0);
        settle(ui);
        let plus = ui
            .elements()
            .into_iter()
            .filter(|e| e.key.as_deref() == Some("plus"))
            .min_by_key(|e| ((e.rect[1] - ly).abs() * 100.0) as i32)
            .expect("hover + button");
        click(ui, &plus);
        assert!(by_key(&ui.elements(), "review-comment-editor").is_some());
        ui.paste(body);
        settle(ui);
        ui.key(rune::Key::Enter.into());
        settle(ui);
    };

    // Opening then pressing Escape cancels only the draft, not the diff view.
    let line_rect = by_text(&ui.elements(), "new_value").unwrap().rect;
    ui.pointer_move(line_rect[0] + 4.0, line_rect[1] + line_rect[3] / 2.0);
    settle(&mut ui);
    let plus = ui
        .elements()
        .into_iter()
        .filter(|e| e.key.as_deref() == Some("plus"))
        .min_by_key(|e| ((e.rect[1] - line_rect[1]).abs() * 100.0) as i32)
        .unwrap();
    click(&mut ui, &plus);
    ui.paste("junk draft");
    settle(&mut ui);
    let j = rune::KeyEvent {
        key: rune::Key::Text("j".into()),
        mods: rune::Mods::default(),
    };
    ui.update(|s, tx| assert!(!crate::view::on_key(s, &j, tx)));
    let esc = rune::KeyEvent {
        key: rune::Key::Escape,
        mods: rune::Mods::default(),
    };
    ui.update(|s, tx| assert!(crate::view::on_key(s, &esc, tx)));
    settle(&mut ui);
    assert!(by_key(&ui.elements(), "review-comment-editor").is_none());
    assert!(by_key(&ui.elements(), "turn-diff").is_some());
    assert!(ui.state.chat().unwrap().review_comments.is_empty());

    // Leave comments on an unchanged context line, a removed line, and an added line.
    add_on_line(&mut ui, "unchanged_line", "Check jk context");
    add_on_line(&mut ui, "old_value", "Why remove this?");
    add_on_line(&mut ui, "new_value", "Prefer a constant");
    assert_eq!(ui.state.chat().unwrap().review_comments.len(), 3);
    assert!(has_text(&ui.elements(), "3 comments"));

    // Edit one comment inline and delete one.
    let edit_id = ui.state.chat().unwrap().review_comments[2].id;
    let delete_id = ui.state.chat().unwrap().review_comments[1].id;
    ui.update(|s, _| s.edit_review_comment(edit_id));
    settle(&mut ui);
    ui.paste(" here");
    settle(&mut ui);
    ui.key(rune::Key::Enter.into());
    settle(&mut ui);
    assert_eq!(
        ui.state.chat().unwrap().review_comments[2].body,
        "Prefer a constant here"
    );
    ui.update(|s, _| s.delete_review_comment(delete_id));
    settle(&mut ui);
    assert_eq!(ui.state.chat().unwrap().review_comments.len(), 2);

    // Switching to chat diff reattaches comments whose path and line text match.
    let other_patch = concat!(
        "diff --git a/src/a.rs b/src/a.rs\n",
        "--- a/src/a.rs\n",
        "+++ b/src/a.rs\n",
        "@@ -1,2 +1,2 @@\n",
        " unchanged_line\n",
        "+something_else\n",
    );
    ui.update(|s, _| {
        let chat = s.chat_mut().unwrap().existing_mut().unwrap();
        chat.changes_of = ChangeTarget::Chat;
        chat.changes = Some(Changes::Ready(Box::new(DiffPage::new(other_patch, false))));
        s.sync_diff_annotations();
    });
    settle(&mut ui);
    assert_eq!(ui.state.diff_page().diff.annotations().len(), 1);
    assert_eq!(ui.state.chat().unwrap().review_comments.len(), 2);

    // Return to chat via the header count button; comments remain grouped in the composer.
    click_key(&mut ui, "review-comments-count");
    assert!(by_key(&ui.elements(), "review-comments-tray").is_some());
    assert!(has_text(&ui.elements(), "2 review comments"));

    // Switching chats and coming back preserves queued review comments.
    ui.update(|s, _| s.open_chat("other".into()));
    settle(&mut ui);
    assert!(ui.state.chat().unwrap().review_comments.is_empty());
    ui.update(|s, _| s.open_chat("test".into()));
    settle(&mut ui);
    assert_eq!(ui.state.chat().unwrap().review_comments.len(), 2);

    // Extra composer text and comments go out together as one message.
    ui.update(|s, tx| {
        s.chat_mut().unwrap().composer = TextEdit::new("Please address both.");
        s.send(tx);
    });
    settle(&mut ui);
    let page = ui.state.chat().unwrap();
    assert!(page.review_comments.is_empty());
    let sent = &page.existing().unwrap().pending[0].text;
    assert!(sent.contains("src/a.rs:1"));
    assert!(sent.contains("Check jk context"));
    assert!(sent.contains("src/a.rs:2"));
    assert!(sent.contains("Prefer a constant here"));
    assert!(sent.ends_with("Please address both."));
}

#[test]
fn undo_changes_opens_confirmation_and_disables_while_working() {
    let (_rt, mut ui) = runtime(1120.0, Window::Main);
    ui.state.engine_up = true;
    let mut chat = Existing::new("test".into(), None);
    let patch = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1,2 @@\n one\n+two\n";
    chat.changes = Some(Changes::Ready(Box::new(DiffPage::new(patch, false))));
    chat.changes_of = ChangeTarget::Turn("1".into());
    ui.state.page = Page::Chat(Box::new(ChatPage::new(
        0,
        Target::Existing(chat),
        TextEdit::default(),
    )));
    settle(&mut ui);

    click_key(&mut ui, "undo-changes");
    assert!(has_text(&ui.elements(), "Undo this turn's changes?"));
    assert!(by_key(&ui.elements(), "confirm-undo-changes").is_some());
    click_text(&mut ui, "Cancel");
    assert!(ui.state.chat_dialog.is_none());
    assert!(by_key(&ui.elements(), "turn-diff").is_some());

    // Chat changes show chat-scoped confirmation copy.
    ui.update(|s, _| {
        s.chat_mut().unwrap().existing_mut().unwrap().changes_of = ChangeTarget::Chat;
    });
    settle(&mut ui);
    click_key(&mut ui, "undo-changes");
    assert!(has_text(&ui.elements(), "Undo this chat's changes?"));
    click_text(&mut ui, "Cancel");
    assert!(ui.state.chat_dialog.is_none());

    // Disable undo while the chat is actively working.
    ui.update(|s, _| {
        let existing = s.chat_mut().unwrap().existing_mut().unwrap();
        existing.chat = Some(crate::data::Chat {
            id: "test".into(),
            title: None,
            status: crate::data::Status::Working,
            model: None,
            reasoning: None,
            project: None,
            cwd: "/tmp".into(),
            open_elsewhere: false,
            last_message_at: None,
            created_at: chrono::Utc::now(),
            last_message_preview: None,
            first_prompt: None,
        });
    });
    settle(&mut ui);
    click_key(&mut ui, "undo-changes");
    assert!(ui.state.chat_dialog.is_none());
}
