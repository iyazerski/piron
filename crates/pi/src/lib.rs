pub mod import;
pub mod instructions;
mod jsonl;
pub mod live;
pub mod mcp;
pub mod models;
pub mod packages;
mod print;
pub mod providers;
mod rpc;
pub mod session;
pub mod setup;
pub mod sign_in;
pub mod skills;
mod text;
pub mod transcript;

pub use print::generate;
pub use rpc::{Composer, Delivery, Event, Input, Options, Pi, Reply, Session, UiMethod};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Image {
    pub mime_type: String,
    pub data: String,
}

/// Include tool, compaction, branch-summary and explicit usage entries, not just assistant answers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Spent {
    pub tokens: u64,
    pub cost: f64,
}

// Always replace inherited settings, including for probes and title generation.
const EXTENSION_CONFIG: &str = "PIRON_EXTENSION_CONFIG";
