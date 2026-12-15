mod client;
mod link;
#[cfg(target_os = "macos")]
mod network;
mod phones;
pub mod seal;
mod transport;

use anyhow::Result;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::broadcast;

pub use client::{Client, Status};
pub use link::SecretStore;
pub use phones::Frames;

/// The engine authorizes each tool, builds the chat feed and decides which alerts to send.
pub trait Handler: Clone + Send + Sync + 'static {
    type Alert: Clone + Send + 'static;

    fn call(&self, tool: &str, args: Value) -> impl Future<Output = Result<Value>> + Send;
    fn watch(self, chat: String, frames: Frames) -> impl Future<Output = ()> + Send;
    fn alerts(&self) -> broadcast::Receiver<Self::Alert>;
    fn notice(&self, alert: Self::Alert) -> impl Future<Output = Option<Notice>> + Send;
}

#[derive(Serialize)]
pub struct Notice {
    pub kind: NoticeKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job: Option<String>,
    pub chat: String,
    pub title: String,
    pub body: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NoticeKind {
    Job,
    Finished,
    Input,
    Failed,
    Interrupted,
}
