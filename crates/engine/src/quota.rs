//! Subscription quota that Piron's quota extension reports for the chat's provider.

use serde::Deserialize;

pub use piron_api::QuotaWindow as Window;

pub const STATUS_KEY: &str = "piron-quota";

#[derive(Debug, Deserialize)]
pub struct Report {
    pub provider: String,
    pub windows: Vec<Window>,
}

/// A window whose reset has passed counts as unused until the next report.
pub fn current(windows: &[Window], now_ms: i64) -> Vec<Window> {
    windows
        .iter()
        .cloned()
        .map(|mut window| {
            if window.resets_at.is_some_and(|at| at <= now_ms) {
                window.used = 0.0;
                window.spent = window.spent.map(|_| 0.0);
                window.resets_at = None;
            }
            window
        })
        .collect()
}
