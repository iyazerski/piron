use std::ops::Range;
use std::sync::LazyLock;

use rune::color::hex;
use rune::{
    Color, Cycle, DotCycle, DotCycleDot, El, ScrollSpec, Span, Spring, SpringPair, TextStyle,
    Transition, col, el, icon, rich, row, text, tok,
};
use rune_kit::{
    Button, ControlSize, IconButton, IconButtonVariant, Kit, ScrollBar, ScrollBarStyle,
};

use super::icons;
use crate::app::State;
use crate::data::Project;
use crate::labels::tone_index;
use crate::markup::Shade;

const TONES: [&str; 8] = [
    "#94a3b8", "#93c5fd", "#c4b5fd", "#fda4af", "#fcd34d", "#6ee7b7", "#5eead4", "#fdba74",
];

const HEAD_TITLES_HEIGHT: f32 = 39.0;

const RISE: f32 = 12.0;

/// Rises into place and fades in, then only fades out, so leaving content doesn't drift.
pub fn rise() -> Transition {
    Transition::asymmetric(
        Transition::offset(0.0, RISE).combined(Transition::opacity()),
        Transition::opacity(),
    )
}

/// Fades in but leaves at once, so a page and the one it replaces don't show through each other.
pub fn swap() -> Transition {
    Transition::opacity().springs(SpringPair::new(tok::motion::SETTLE, Spring::NONE))
}

/// Keys a whole page so Rune swaps it rather than springing its unkeyed parts from the last
/// page's layout.
pub fn page(el: El, key: impl rune::IntoMemoKey) -> El {
    el.key(key).transition(swap())
}

/// Hides `el` until its first layout, then rises it in, for content that mounts out of sight
/// in the commit that scrolls to it: Rune lands such an entrance before the scroll brings it
/// in. `show` marks it shown and returns whether it wasn't already.
pub fn rise_into_view(el: El, shown: bool, show: impl Fn(&mut State) -> bool + 'static) -> El {
    if shown {
        return el;
    }
    el.opacity(0.0)
        .offset(0.0, RISE)
        .on_layout_tx(move |s: &mut State, _, tx| {
            if show(s) {
                // A layout report isn't input, so Rune would land the change at once.
                tx.animated();
            } else {
                tx.live_only();
            }
        })
}

pub fn input_box(k: &Kit) -> El {
    col()
        .w_full()
        .radius(16.0)
        .fill(k.c.text_base.alpha(0.035))
        .border(1.0, k.c.border_base)
}

pub fn markdown_spans(k: &Kit, shades: &[(Range<usize>, Shade)]) -> Vec<Span> {
    shades
        .iter()
        .map(|(range, shade)| {
            let span = Span::new(range.start, range.end);
            match shade {
                Shade::Heading | Shade::Strong => span.weight(600.0),
                Shade::Marker | Shade::Target => span.color(k.c.text_faint),
                Shade::Link => span.color(k.c.text_accent),
                Shade::WebUrl => span.color(k.c.text_accent).underline(k.c.text_accent),
                Shade::Code => span.mono().color(super::theme::inline_code(k)),
                Shade::Emphasis => span.italic(),
                Shade::Skill => span.color(k.c.text_accent).weight(600.0),
            }
        })
        .collect()
}

pub fn head(key: &'static str) -> El {
    row()
        .key(key)
        .w_full()
        .px(8.0)
        .pt(8.0)
        .pb(6.0)
        .gap(6.0)
        .center_y()
        .window_drag()
}

pub fn head_titles() -> El {
    col()
        .grow(1.0)
        .min_w(0.0)
        .h(HEAD_TITLES_HEIGHT)
        .justify_center()
}

pub fn hide_button(k: &Kit) -> El {
    IconButton::new(&icons::CLOSE)
        .variant(IconButtonVariant::GhostMuted)
        .label("Hide")
        .help("Hide (Esc)")
        .on_press(State::hide)
        .build(k)
}

static TONE_COLORS: LazyLock<[Color; 8]> =
    LazyLock::new(|| TONES.map(|t| hex(t).unwrap_or_else(|| panic!("bad tone {t}"))));

pub struct Tones {
    pub working: Color,
    pub input: Color,
    pub failed: Color,
    pub done: Color,
}

pub fn tones(k: &Kit) -> Tones {
    Tones {
        working: k.c.text_muted,
        input: k.c.warning.icon,
        failed: k.c.danger.icon,
        done: k.c.success.icon,
    }
}

pub fn tile(project: Option<&Project>, size: f32) -> El {
    let index = project.map_or(6, |p| {
        tone_index(if p.path.is_empty() { &p.name } else { &p.path })
    });
    let tone = TONE_COLORS[index];
    let name = project.map_or("Home", |p| p.name.trim());
    let letter = name
        .chars()
        .next()
        .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect());
    el().size(size, size)
        .radius(size * 0.28)
        .fill(tone.alpha(0.18))
        .center()
        .child(
            text(letter)
                .font(TextStyle::new(size * 0.62, 600.0))
                .color(tone),
        )
}

pub fn dot(color: Color) -> El {
    el().size(7.0, 7.0).radius(3.5).fill(color)
}

pub fn update_dot(k: &Kit) -> El {
    dot(k.c.bg_accent).key("update-dot").a11y_hidden()
}

pub fn busy(size: f32, k: &Kit) -> El {
    // Rune shares the pulse clock. Sample GPU dots often enough to track Core Animation.
    const PULSE: Cycle = Cycle {
        period: 1.2,
        phase: 0.0,
        stops: &[
            (0.0, 0.2),
            (0.1, 0.28),
            (0.4, 0.92),
            (0.5, 1.0),
            (0.6, 0.92),
            (0.9, 0.28),
            (1.0, 0.2),
        ],
        still: 0.8,
        fps: 30.0,
    };
    el().role("progressbar")
        .label(rune::labels::label(rune::Label::Loading))
        .size(size, size)
        .transition(Transition::none())
        .pixel_snap(false)
        .dot_cycle(DotCycle {
            view: 10.0,
            color: k.c.std_text,
            fps: PULSE.fps,
            essential: false,
            dots: &[DotCycleDot {
                x: 2.0,
                y: 2.0,
                size: 6.0,
                radius: 3.0,
                still: PULSE.still,
                cycle: Some(PULSE),
            }],
        })
}

pub fn diff_stats(k: &Kit, additions: u64, deletions: u64) -> El {
    let stats = format!("+{additions} −{deletions}");
    let split = stats.find(' ').expect("space between diff counts");
    let end = stats.len();
    rich(
        stats,
        vec![
            Span::new(0, split).color(k.c.success.fg),
            Span::new(split + 1, end).color(k.c.danger.fg),
        ],
    )
    .font(TextStyle {
        size: 11.0,
        ..k.ty.mono
    })
}

pub fn faint(k: &Kit, s: impl rune::IntoTextStr) -> El {
    text(s)
        .font(k.ty.text_small)
        .color(k.c.text_muted)
        .truncate()
}

pub fn engine_note(s: &State, k: &Kit) -> Option<El> {
    if s.engine_up || s.engine_starting {
        return None;
    }
    let note = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .padding(10.0)
        .radius(10.0)
        .fill(k.c.warning.bg)
        .child(icon(&icons::ALERT, 14.0).color(k.c.warning.icon))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(if s.engine_timed_out {
                        "Engine connection timed out"
                    } else {
                        crate::client::DOWN
                    })
                    .font(k.ty.ui)
                    .color(k.c.text_base)
                    .truncate(),
                )
                .child(
                    text(engine_hint())
                        .font(k.ty.text_xsmall)
                        .color(k.c.text_muted)
                        .wrap(),
                ),
        )
        .child(
            Button::new("Retry")
                .control_size(ControlSize::Small)
                .on_press(|s: &mut State| s.api.kickstart_engine())
                .build(k),
        );
    Some(note)
}

pub fn engine_starting_overlay(
    s: &State,
    k: &Kit,
    reduced_transparency: bool,
    radius: f32,
) -> Option<El> {
    if !s.engine_starting {
        return None;
    }
    let pill = k.elevate(
        row()
            .gap(10.0)
            .px(16.0)
            .py(10.0)
            .radius(12.0)
            .center_y()
            .fill(k.c.layer_01.alpha(0.92))
            .border(1.0, k.c.border_muted)
            .child(busy(16.0, k))
            .child(
                text("Starting Piron's engine…")
                    .font(k.ty.ui_medium)
                    .color(k.c.text_base),
            ),
        &k.elevation.floating,
    );
    let mut veil = col()
        .key("engine-starting")
        .role("status")
        .label("Starting Piron's engine…")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        .window_drag()
        .modal_trap()
        .fill(
            k.c.bg_base
                .alpha(if reduced_transparency { 0.88 } else { 0.55 }),
        )
        .transition(Transition::opacity())
        .token_motion(k.motion.overlay)
        .child(pill);
    if !reduced_transparency {
        veil = veil.backdrop_blur(14.0);
    }
    if radius > 0.0 {
        veil = veil.radius(radius);
    }
    Some(veil)
}

fn engine_hint() -> String {
    #[cfg(target_os = "macos")]
    {
        "Its log is in ~/Library/Logs/Piron".into()
    }
    #[cfg(target_os = "linux")]
    {
        "Its log is in ~/.local/state/piron".into()
    }
    #[cfg(windows)]
    {
        if let Some(name) = crate::wsl::distribution() {
            format!("Open {name} in WSL, then click Retry.")
        } else {
            r"Check %LOCALAPPDATA%\Piron\app.log".into()
        }
    }
}

const SCROLL_TRACK_W: f32 = 12.0;
const SCROLL_THUMB_W: f32 = 5.0;
const SCROLL_INSET: f32 = 4.0;
const SCROLL_MIN_THUMB: f32 = 24.0;

pub fn visible_scroll_bar(k: &Kit, scroll_key: String, max_h: f32, content: El) -> El {
    let style = ScrollBarStyle::native(k.c.border_strong, k.c.text_muted)
        .webkit_parts(
            SCROLL_TRACK_W,
            (SCROLL_TRACK_W - SCROLL_THUMB_W) / 2.0,
            SCROLL_INSET,
        )
        .inside()
        .always_visible()
        .min_thumb(SCROLL_MIN_THUMB);
    content
        .key(scroll_key)
        .w_full()
        .pr(style.strip())
        .max_h(max_h)
        .scroll(ScrollSpec::default())
        .scroll_bar_styled(style)
}
