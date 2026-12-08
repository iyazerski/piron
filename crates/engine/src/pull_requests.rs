//! PR states come from the GitHub CLI, so private repos and GitHub Enterprise work with the
//! user's own sign-in. Bitbucket has no common CLI, so its PRs show no state.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use futures_util::{StreamExt, stream};
use serde::{Deserialize, Serialize};
use tokio::process::Command;
use url::Url;

use crate::transcript::PullRequest;

/// Details refresh every 15 seconds while a chat works, and on every chat change.
const OPEN_FOR: Duration = Duration::from_secs(60);
/// Covers a missing or signed-out `gh` and network errors, without retrying on every refresh.
const UNKNOWN_FOR: Duration = Duration::from_secs(5 * 60);
const TIMEOUT: Duration = Duration::from_secs(10);
const AT_ONCE: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PrState {
    Open,
    Draft,
    Merged,
    Closed,
}

#[derive(Debug)]
pub(crate) struct States {
    gh: PathBuf,
    known: Mutex<HashMap<String, (Option<PrState>, Instant)>>,
}

impl States {
    pub fn new(gh: PathBuf) -> Self {
        Self {
            gh,
            known: Mutex::default(),
        }
    }

    pub async fn fill(&self, prs: &mut [PullRequest]) {
        let due: Vec<String> = {
            let known = self.known.lock().expect("lock poisoned");
            let due: Vec<String> = prs
                .iter()
                .filter(|pr| on_github(&pr.url))
                .filter(|pr| match known.get(&pr.url) {
                    Some((Some(PrState::Merged), _)) => false,
                    Some((Some(_), at)) => at.elapsed() >= OPEN_FOR,
                    Some((None, at)) => at.elapsed() >= UNKNOWN_FOR,
                    None => true,
                })
                .map(|pr| pr.url.clone())
                .collect();
            if due.is_empty() {
                for pr in prs {
                    pr.state = known.get(&pr.url).and_then(|(state, _)| *state);
                }
                return;
            }
            due
        };
        let fetched: Vec<_> = stream::iter(due)
            .map(|url| async move {
                let state = self.fetch(&url).await;
                (url, state)
            })
            .buffer_unordered(AT_ONCE)
            .collect()
            .await;
        let mut known = self.known.lock().expect("lock poisoned");
        let now = Instant::now();
        for (url, state) in fetched {
            known.insert(url, (state, now));
        }
        for pr in prs {
            pr.state = known.get(&pr.url).and_then(|(state, _)| *state);
        }
    }

    async fn fetch(&self, url: &str) -> Option<PrState> {
        #[derive(Deserialize)]
        #[serde(rename_all = "UPPERCASE")]
        enum State {
            Open,
            Closed,
            Merged,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct View {
            state: State,
            is_draft: bool,
        }
        let output = Command::new(&self.gh)
            .args(["pr", "view", url, "--json", "state,isDraft"])
            .env("GH_PROMPT_DISABLED", "1")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output();
        let output = tokio::time::timeout(TIMEOUT, output).await.ok()?.ok()?;
        if !output.status.success() {
            return None;
        }
        let view: View = serde_json::from_slice(&output.stdout).ok()?;
        Some(match view.state {
            State::Merged => PrState::Merged,
            State::Closed => PrState::Closed,
            State::Open if view.is_draft => PrState::Draft,
            State::Open => PrState::Open,
        })
    }
}

/// GitHub and GitHub Enterprise use `/pull/`, Bitbucket `/pull-requests/`.
fn on_github(url: &str) -> bool {
    Url::parse(url)
        .ok()
        .and_then(|url| url.path_segments()?.nth(2).map(|segment| segment == "pull"))
        .unwrap_or(false)
}
