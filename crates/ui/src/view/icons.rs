use std::sync::LazyLock;

use rune::Icon;
pub use rune_theme_opencode::icons::OUTLINE_BRAIN as THOUGHT;
pub use rune_theme_opencode::icons::OUTLINE_EXPAND as EXPAND;
pub use rune_theme_opencode::icons::SETTINGS_GEAR as SETTINGS;
pub use rune_theme_opencode::icons::{APPEARANCE, EXTENSIONS, MODELS, SLIDERS};
pub use rune_theme_opencode::icons::{EDIT as NEW_CHAT, FOLDER};

const fn icon(name: &'static str, view: f32, body: &'static str) -> Icon {
    Icon { name, view, body }
}

pub static FOLDER_OPEN: Icon = icon(
    "folder-open",
    16.0,
    r#"<path d="M1.33337 13.3333V2H6.66671L8.66671 4H13.3334V6.66667M1.33337 13.3333L3.33337 6.66667H15.3334L13.3334 13.3333H1.33337Z" stroke="currentColor" stroke-miterlimit="10" stroke-linecap="square" stroke-linejoin="round" fill="none"/>"#,
);

pub static PHONE: Icon = icon(
    "phone",
    16.0,
    r#"<g fill="none" stroke="currentColor" stroke-linejoin="round"><rect x="4" y="1.5" width="8" height="13" rx="1.5"/><path d="M7 12.5H9" stroke-linecap="round"/></g>"#,
);

pub static ACCOUNT: Icon = icon(
    "account",
    16.0,
    r#"<g fill="none" stroke="currentColor" stroke-linecap="round"><circle cx="8" cy="5.5" r="2.75"/><path d="M2.5 14C3 11.25 5.25 9.75 8 9.75S13 11.25 13.5 14"/></g>"#,
);

/// The app icon, embedded directly from `site/icon.svg`.
pub static PIRON: Icon = Icon::svg("piron", include_str!("../../../../site/icon.svg"));

pub static INFO: Icon = icon(
    "info",
    24.0,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5"><circle cx="12" cy="12" r="10"/><path stroke-linecap="round" d="M12 17v-6"/><path stroke-linecap="round" d="M12 7.5h.01"/></g>"#,
);

pub static POP_OUT: Icon = icon(
    "pop-out",
    24.0,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M11 4H8a4 4 0 0 0-4 4v8a4 4 0 0 0 4 4h8a4 4 0 0 0 4-4v-3"/><path d="M14 4h6v6M20 4l-8 8"/></g>"#,
);

pub static BACK: Icon = icon(
    "back",
    24.0,
    r#"<path d="M14.75 17.5 9.25 12 14.75 6.5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static REFRESH: Icon = icon(
    "refresh",
    24.0,
    r#"<path d="M20 12a8 8 0 1 1-2.34-5.66L19.8 8.5M19.8 4.25V8.5h-4.25" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static COPY: Icon = icon(
    "copy",
    24.0,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5"><path d="M6.6 11.4c0-2.263 0-3.394.703-4.097C8.006 6.6 9.137 6.6 11.4 6.6h4.8c2.263 0 3.394 0 4.097.703c.703.703.703 1.834.703 4.097v4.8c0 2.263 0 3.394-.703 4.097c-.703.703-1.834.703-4.097.703h-4.8c-2.263 0-3.394 0-4.097-.703C6.6 19.594 6.6 18.463 6.6 16.2z"/><path d="M17.396 6.6c-.005-1.774-.05-2.707-.657-3.314C16.036 2.583 14.905 2.583 12.642 2.583h-3.6c-2.263 0-3.394 0-4.097.703c-.703.703-.703 1.834-.703 4.097v3.6c0 2.263 0 3.394.703 4.097c.433.433.996.587 1.655.635"/></g>"#,
);
pub static CODE: Icon = icon(
    "code",
    24.0,
    r#"<path d="m7 7-5 5 5 5m10-10 5 5-5 5m-4-13-2 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static WORD_WRAP: Icon = icon(
    "word-wrap",
    24.0,
    r#"<path d="M3 6h18M3 11h14a4 4 0 0 1 0 8h-5m3-3-3 3 3 3M3 16h4" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static CHEV_DOWN: Icon = icon(
    "chev-down",
    24.0,
    r#"<path d="M17.5 9.25 12 14.75 6.5 9.25" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static CHEV_RIGHT: Icon = icon(
    "chev-right",
    24.0,
    r#"<path d="M9.25 6.5 14.75 12 9.25 17.5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static DIFF: Icon = icon(
    "diff",
    24.0,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M14.5 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V7.5z"/><path d="M14 3v5h5M12 10.5v5M9.5 13h5M9.5 18h5"/></g>"#,
);
pub static PLUS: Icon = icon(
    "plus",
    24.0,
    r#"<path d="M12 5v14M5 12h14" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static MORE: Icon = icon(
    "more",
    24.0,
    r#"<circle cx="3.75" cy="12" r="1.6" fill="currentColor"/><circle cx="12" cy="12" r="1.6" fill="currentColor"/><circle cx="20.25" cy="12" r="1.6" fill="currentColor"/>"#,
);
pub static SEND: Icon = icon(
    "send",
    24.0,
    r#"<path d="M12 20V4m0 0l6 6m-6-6l-6 6" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.75"/>"#,
);
pub static STOP: Icon = icon(
    "stop",
    10.0,
    r#"<rect x="1" y="1" width="8" height="8" rx="2" fill="currentColor"/>"#,
);
pub static SEARCH: Icon = icon(
    "search",
    24.0,
    r#"<circle cx="11.5" cy="11.5" r="9.5" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="M18.5 18.5L22 22" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
);
pub static CHECK: Icon = icon(
    "check",
    16.0,
    r#"<path d="M3.5 8.5l3 3 6-7" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static TERMINAL: Icon = icon(
    "terminal",
    16.0,
    r#"<rect x="1.75" y="2.25" width="12.5" height="11.5" rx="3.25" fill="none" stroke="currentColor" stroke-width="1.25"/><path d="M4.75 6.1 6.65 8l-1.9 1.9" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"/><path d="M8.4 10.4h2.85" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round"/>"#,
);
pub static READ: Icon = icon(
    "read",
    24.0,
    r#"<rect x="3" y="2" width="18" height="20" rx="5" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="M8 10h8m-8 4h5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
);
pub static EDIT: Icon = icon(
    "edit",
    24.0,
    r#"<path d="M14.36 4.08l.93-.93a3.93 3.93 0 0 1 5.56 5.56l-.93.93M14.36 4.08l-8.52 8.52c-.58.58-.87.87-1.11 1.19a6.6 6.6 0 0 0-.75 1.21c-.17.36-.3.75-.56 1.53l-1.1 3.28 3.28-1.1c.78-.26 1.17-.39 1.53-.56a6.6 6.6 0 0 0 1.21-.75c.32-.25.61-.53 1.19-1.11l8.52-8.52" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/>"#,
);
pub static FETCH: Icon = icon(
    "fetch",
    24.0,
    r#"<circle cx="12" cy="12" r="10" fill="none" stroke="currentColor" stroke-width="1.5"/><ellipse cx="12" cy="12" rx="4" ry="10" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="M2 12h20" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
);
pub static GITHUB: Icon = icon(
    "github",
    16.0,
    r#"<path fill="currentColor" d="M8 0a8 8 0 0 0-2.53 15.59c.4.07.55-.17.55-.38v-1.49c-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82a7.42 7.42 0 0 1 4 0c1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48v2.2c0 .21.15.46.55.38A8.01 8.01 0 0 0 8 0Z"/>"#,
);
pub static BITBUCKET: Icon = icon(
    "bitbucket",
    24.0,
    r#"<path fill="currentColor" fill-rule="evenodd" clip-rule="evenodd" d="M2.65 3C2.29 3 2 3.3 2 3.66c0 .04 0 .08.01.12l2.73 16.58c.07.42.43.73.86.74h13.09c.32 0 .6-.23.65-.55L22 3.78a.66.66 0 0 0-.54-.77.6.6 0 0 0-.11-.01H2.65zm11.46 11.98H9.94l-1.13-5.9h6.41l-1.11 5.9z"/>"#,
);
// GitHub's Octicons (MIT), so PR states look as they do on GitHub.
pub static PR_OPEN: Icon = icon(
    "pr-open",
    16.0,
    r#"<path fill="currentColor" d="M1.5 3.25a2.25 2.25 0 1 1 3 2.122v5.256a2.251 2.251 0 1 1-1.5 0V5.372A2.25 2.25 0 0 1 1.5 3.25Zm5.677-.177L9.573.677A.25.25 0 0 1 10 .854V2.5h1A2.5 2.5 0 0 1 13.5 5v5.628a2.251 2.251 0 1 1-1.5 0V5a1 1 0 0 0-1-1h-1v1.646a.25.25 0 0 1-.427.177L7.177 3.427a.25.25 0 0 1 0-.354ZM3.75 2.5a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm0 9.5a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm8.25.75a.75.75 0 1 0 1.5 0 .75.75 0 0 0-1.5 0Z"/>"#,
);
pub static PR_DRAFT: Icon = icon(
    "pr-draft",
    16.0,
    r#"<path fill="currentColor" d="M3.25 1A2.25 2.25 0 0 1 4 5.372v5.256a2.251 2.251 0 1 1-1.5 0V5.372A2.251 2.251 0 0 1 3.25 1Zm9.5 14a2.25 2.25 0 1 1 0-4.5 2.25 2.25 0 0 1 0 4.5ZM2.5 3.25a.75.75 0 1 0 1.5 0 .75.75 0 0 0-1.5 0ZM3.25 12a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm9.5 0a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5ZM14 7.5a1.25 1.25 0 1 1-2.5 0 1.25 1.25 0 0 1 2.5 0Zm0-4.25a1.25 1.25 0 1 1-2.5 0 1.25 1.25 0 0 1 2.5 0Z"/>"#,
);
pub static PR_MERGED: Icon = icon(
    "pr-merged",
    16.0,
    r#"<path fill="currentColor" d="M5.45 5.154A4.25 4.25 0 0 0 9.25 7.5h1.378a2.251 2.251 0 1 1 0 1.5H9.25A5.734 5.734 0 0 1 5 7.123v3.505a2.25 2.25 0 1 1-1.5 0V5.372a2.25 2.25 0 1 1 1.95-.218ZM4.25 13.5a.75.75 0 1 0 0-1.5.75.75 0 0 0 0 1.5Zm8.5-4.5a.75.75 0 1 0 0-1.5.75.75 0 0 0 0 1.5ZM5 3.25a.75.75 0 1 0 0 .005V3.25Z"/>"#,
);
pub static PR_CLOSED: Icon = icon(
    "pr-closed",
    16.0,
    r#"<path fill="currentColor" d="M3.25 1A2.25 2.25 0 0 1 4 5.372v5.256a2.251 2.251 0 1 1-1.5 0V5.372A2.251 2.251 0 0 1 3.25 1Zm9.5 5.5a.75.75 0 0 1 .75.75v3.378a2.251 2.251 0 1 1-1.5 0V7.25a.75.75 0 0 1 .75-.75Zm-2.03-5.273a.75.75 0 0 1 1.06 0l.97.97.97-.97a.748.748 0 0 1 1.265.332.75.75 0 0 1-.205.729l-.97.97.97.97a.751.751 0 0 1-.018 1.042.751.751 0 0 1-1.042.018l-.97-.97-.97.97a.749.749 0 0 1-1.275-.326.749.749 0 0 1 .215-.734l.97-.97-.97-.97a.75.75 0 0 1 0-1.06ZM2.5 3.25a.75.75 0 1 0 1.5 0 .75.75 0 0 0-1.5 0ZM3.25 12a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm9.5 0a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Z"/>"#,
);
pub static TODO: Icon = icon(
    "todo",
    24.0,
    r#"<path d="M2 5.5L3.214 7L7.5 3M2 12.5L3.214 14L7.5 10M2 19.5L3.214 21L7.5 17" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/><path d="M22 19H12m10-7H12m10-7H12" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
);
pub static TOOL: Icon = icon(
    "tool",
    24.0,
    r#"<rect x="2.5" y="2.5" width="8" height="8" rx="2.5" fill="none" stroke="currentColor" stroke-width="1.5"/><rect x="13.5" y="2.5" width="8" height="8" rx="2.5" fill="none" stroke="currentColor" stroke-width="1.5"/><rect x="2.5" y="13.5" width="8" height="8" rx="2.5" fill="none" stroke="currentColor" stroke-width="1.5"/><rect x="13.5" y="13.5" width="8" height="8" rx="2.5" fill="none" stroke="currentColor" stroke-width="1.5"/>"#,
);
pub static BOT: Icon = icon(
    "bot",
    24.0,
    r#"<rect x="4.75" y="7.75" width="14.5" height="11.5" rx="2.75" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="M12 7.5V5.25M9.25 12.25V14M14.75 12.25V14M2 12.5V15M22 12.5V15" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/><circle cx="12" cy="3.75" r="1.25" fill="currentColor"/>"#,
);
pub static DELETE: Icon = icon(
    "trash",
    24.0,
    r#"<path fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" d="M20.5 6h-17M18.833 8.5l-.46 6.9c-.177 2.654-.265 3.981-1.13 4.79s-2.196.81-4.856.81h-.774c-2.66 0-3.991 0-4.856-.81s-.953-2.136-1.13-4.79l-.46-6.9M9.5 11l.5 5M14.5 11l-.5 5"/><path fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" d="M6.5 6h.11a2 2 0 0 0 1.83-1.32l.034-.103l.097-.291c.083-.249.125-.373.18-.479a1.5 1.5 0 0 1 1.094-.788C9.962 3 10.093 3 10.355 3h3.29c.262 0 .393 0 .51.019a1.5 1.5 0 0 1 1.094.788c.055.106.097.23.18.479l.097.291A2 2 0 0 0 17.5 6"/>"#,
);
pub static SKILL: Icon = icon(
    "skill",
    24.0,
    r#"<path d="M3.84 7.92a2.88 2.88 0 0 1 4.08-4.08l12.23 12.23a2.88 2.88 0 0 1-4.08 4.08Z" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="M6 10L10 6" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
);
pub static MCP: Icon = icon(
    "mcp",
    24.0,
    r#"<path d="M12 22v-5M9 8V3M15 8V3M6 8h12v3a6 6 0 0 1-12 0V8z" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static ALERT: Icon = icon(
    "alert",
    24.0,
    r#"<path d="M5.312 10.762C8.23 5.587 9.689 3 12 3s3.77 2.587 6.688 7.762l.364.644c2.425 4.3 3.638 6.45 2.542 8.022S17.786 21 12.364 21h-.728c-5.422 0-8.134 0-9.23-1.572s.117-3.722 2.542-8.022z" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="M12 8v5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/><circle cx="12" cy="16" r="1" fill="currentColor"/>"#,
);
pub static BRANCH: Icon = icon(
    "branch",
    24.0,
    r#"<path d="M6 8.5v7M6 12h10a2 2 0 0 0 2-2V8.5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/><circle cx="6" cy="6.25" r="2.25" fill="none" stroke="currentColor" stroke-width="1.75"/><circle cx="6" cy="17.75" r="2.25" fill="none" stroke="currentColor" stroke-width="1.75"/><circle cx="18" cy="6.25" r="2.25" fill="none" stroke="currentColor" stroke-width="1.75"/>"#,
);

pub static MIC: Icon = icon(
    "mic",
    24.0,
    r#"<rect x="8.75" y="2.75" width="6.5" height="11.5" rx="3.25" fill="none" stroke="currentColor" stroke-width="1.75"/><path d="M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5v3.75" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round"/>"#,
);
pub static CLOCK: Icon = icon(
    "clock",
    24.0,
    r#"<circle cx="12" cy="12" r="9" fill="none" stroke="currentColor" stroke-width="1.75"/><path d="M12 7.5V12l3 2" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static IMAGE: Icon = icon(
    "image",
    24.0,
    r#"<rect x="3" y="4" width="18" height="16" rx="4" fill="none" stroke="currentColor" stroke-width="1.75"/><circle cx="9" cy="10" r="1.75" fill="none" stroke="currentColor" stroke-width="1.75"/><path d="m20.5 16-4.5-4.5-9 8.5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static CLOSE: Icon = icon(
    "close",
    24.0,
    r#"<path d="M17 7 7 17M7 7l10 10" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>"#,
);
pub static RING: Icon = icon(
    "ring",
    16.0,
    r#"<circle cx="8" cy="8" r="6" fill="none" stroke="currentColor" stroke-width="2"/>"#,
);

/// Rune uses static SVGs; cache one arc for each whole percent.
static ARCS: LazyLock<Vec<Icon>> = LazyLock::new(|| (0..=100).map(arc).collect());

fn arc(percent: u32) -> Icon {
    let turn = f64::from(percent) / 100.0 * std::f64::consts::TAU;
    let (x, y) = (8.0 + 6.0 * turn.sin(), 8.0 - 6.0 * turn.cos());
    let large = u8::from(percent > 50);
    let shape = match percent {
        0 => String::new(),
        100 => {
            r#"<circle cx="8" cy="8" r="6" fill="none" stroke="currentColor" stroke-width="2"/>"#
                .to_owned()
        }
        _ => format!(
            r#"<path d="M8 2A6 6 0 {large} 1 {x:.3} {y:.3}" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>"#
        ),
    };
    icon(
        Box::leak(format!("ring-{percent}").into_boxed_str()),
        16.0,
        Box::leak(shape.into_boxed_str()),
    )
}

pub fn ring(fraction: f64) -> &'static Icon {
    let percent = (fraction.clamp(0.0, 1.0) * 100.0).round() as usize;
    &ARCS[percent]
}

pub fn mark(model: &str) -> &'static Icon {
    let (provider, name) = model.split_once('/').unwrap_or((model, model));
    let provider = match provider {
        "google-ai-ultra" => "google",
        other => other,
    };
    // A gateway like bifrost has no mark, so the model's family stands in.
    let family = [
        ("claude", "anthropic"),
        ("gpt", "openai"),
        ("gemini", "google"),
        ("grok", "xai"),
    ]
    .into_iter()
    .find_map(|(prefix, maker)| name.starts_with(prefix).then_some(maker));
    let named = rune_theme_opencode::provider_icons::named;
    named(provider)
        .or_else(|| family.and_then(named))
        .unwrap_or(&BOT)
}

pub fn pr_host(url: &str) -> &'static Icon {
    let host = url
        .strip_prefix("https://")
        .and_then(|rest| rest.split('/').next())
        .map(|host| host.split(':').next().unwrap_or(host))
        .unwrap_or_default()
        .to_ascii_lowercase();
    if host == "github.com" || host.ends_with(".github.com") || host.contains("github") {
        &GITHUB
    } else if host == "bitbucket.org"
        || host.ends_with(".bitbucket.org")
        || host.contains("bitbucket")
        || url.contains("/pull-requests/")
    {
        &BITBUCKET
    } else {
        &FETCH
    }
}

pub fn tool(name: &str) -> &'static Icon {
    match name {
        "bash" => &TERMINAL,
        "read" | "ls" => &READ,
        "write" | "edit" => &EDIT,
        "grep" | "find" => &SEARCH,
        _ if name.contains("fetch") || name.contains("web") => &FETCH,
        _ if name.contains("todo") => &TODO,
        _ => &TOOL,
    }
}
