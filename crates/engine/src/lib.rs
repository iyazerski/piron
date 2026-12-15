pub const VERSION: &str = match option_env!("PIRON_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

pub mod agent_tools;
pub mod attachments;
pub mod engine;
pub mod feed;
pub mod index;
pub mod login;
pub mod pull_requests;
pub mod quota;
pub mod relay;
pub mod runtime;
pub mod seal;
pub mod server;
pub mod settings;
pub mod title;
pub mod tools;
pub mod watch;
