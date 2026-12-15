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
#[cfg_attr(target_os = "macos", path = "notify/libsystem.rs")]
#[cfg_attr(not(target_os = "macos"), path = "notify/none.rs")]
mod notify;
#[cfg_attr(target_os = "macos", path = "power/iokit.rs")]
#[cfg_attr(not(target_os = "macos"), path = "power/none.rs")]
pub mod power;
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
