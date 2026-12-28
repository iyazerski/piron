use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Bump for incompatible changes to messages or tool answers; the relay rejects mismatched clients.
pub const PROTOCOL: u32 = 7;

// Leave time to deliver the engine response before the relay and then the phone give up.
pub const ENGINE_CALL_TIMEOUT: Duration = Duration::from_secs(25);
pub const RELAY_CALL_TIMEOUT: Duration = ENGINE_CALL_TIMEOUT.saturating_add(Duration::from_secs(5));

// Protocol 7 peers use these exact wire values, including older phone builds.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CallError {
    Offline,
    Disconnected,
    Timeout,
    Busy,
}

impl CallError {
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Offline => "this Mac is offline",
            Self::Disconnected => "this Mac went offline",
            Self::Timeout => "this Mac didn't answer in time",
            Self::Busy => "this Mac is busy; try again",
        }
    }

    pub fn from_wire(value: &str) -> Option<Self> {
        [Self::Offline, Self::Disconnected, Self::Timeout, Self::Busy]
            .into_iter()
            .find(|kind| kind.wire() == value)
    }
}

/// Frame and message budget on both sides of the engine connection.
pub const MAX_WS_MESSAGE: usize = 24 << 20;
/// Cap WebSocket writes so a half-open link can't stall past the silence deadline.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(15);

pub const CONNECT_PATH: &str = "/connect";

/// How often a connected Mac pings the relay. Both sides drop a link that
/// stays quiet for a few pings, since a network change can leave it open but dead.
pub const PING_EVERY: Duration = Duration::from_secs(15);

pub const PAIR_PATH: &str = "/pair";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairStart {
    pub protocol: u32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Paired {
    #[serde(rename_all = "camelCase")]
    Code { code: String, expires_in: u64 },
    /// A phone claimed the code. A Mac new to the relay gets its token,
    /// which [`CONNECT_PATH`] takes.
    Linked { token: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sealed {
    pub phone: String,
    pub data: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Down {
    Call {
        id: u64,
        sealed: Sealed,
    },
    /// Follow a chat for the phone: push its feed's frames as [`Up::Frame`]s
    /// with this `id` until [`Down::Unwatch`] or the connection ends.
    Watch {
        id: u64,
        sealed: Sealed,
    },
    Unwatch {
        id: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Up {
    Hello {
        protocol: u32,
        version: String,
    },
    Reply {
        id: u64,
        result: Result<String, String>,
    },
    /// A frame of the chat followed for [`Down::Watch`] `id`, sealed for the
    /// phone, or why the Mac can't follow it. An error is the last frame.
    Frame {
        id: u64,
        frame: Result<String, String>,
    },
    Notify {
        notices: Vec<Sealed>,
    },
    Forget,
    // Engines on the same protocol may send optional events the relay no longer uses.
    #[serde(other, skip_serializing)]
    Unknown,
}
