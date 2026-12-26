use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use chrono::{DateTime, Utc};
use rustc_hash::FxHashSet;
use serde::{Deserialize, Serialize};

use super::data::Chat;

#[cfg(windows)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Environment {
    #[default]
    Windows,
    Wsl,
}

const SHORTCUT: &str = "ctrl+alt+space";

#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    seen: BTreeMap<String, Option<DateTime<Utc>>>,
    #[serde(skip)]
    seen_rev: u64,
    pub collapsed: BTreeSet<String>,
    pub new_chat: NewChat,
    pub open_project_with: Option<String>,
    pub shortcut: Option<String>,
    pub main_frame: Option<Frame>,
    pub show_details: bool,
    pub accent: Accent,
    pub text_size: TextSize,
    pub release_checked: Option<DateTime<Utc>>,
    pub available_release: Option<String>,
    pub dismissed_release: Option<String>,
    pub last_version: Option<String>,
    pub onboarding_done: Option<bool>,
    #[cfg(windows)]
    pub environment: Option<Environment>,
    #[cfg(windows)]
    pub managed_wsl: Option<String>,
    #[cfg(windows)]
    pub wsl_distribution: Option<String>,
}

/// A window's place, in physical pixels, as Rune reads and takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frame {
    pub position: (i32, i32),
    pub size: (u32, u32),
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            seen: BTreeMap::new(),
            seen_rev: 0,
            collapsed: BTreeSet::new(),
            new_chat: NewChat::default(),
            open_project_with: None,
            shortcut: Some(SHORTCUT.to_owned()),
            main_frame: None,
            show_details: true,
            accent: Accent::default(),
            text_size: TextSize::default(),
            release_checked: None,
            available_release: None,
            dismissed_release: None,
            last_version: None,
            onboarding_done: None,
            #[cfg(windows)]
            environment: None,
            #[cfg(windows)]
            managed_wsl: None,
            #[cfg(windows)]
            wsl_distribution: None,
        }
    }
}

/// A page zoom for both windows: text, icons and spacing scale together.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextSize {
    Smaller,
    #[default]
    Default,
    Larger,
    Largest,
}

impl TextSize {
    pub const ALL: [Self; 4] = [Self::Smaller, Self::Default, Self::Larger, Self::Largest];

    pub fn name(self) -> &'static str {
        match self {
            Self::Smaller => "Smaller",
            Self::Default => "Default",
            Self::Larger => "Larger",
            Self::Largest => "Largest",
        }
    }

    pub fn zoom(self) -> f32 {
        match self {
            Self::Smaller => 0.9,
            Self::Default => 1.0,
            Self::Larger => 1.15,
            Self::Largest => 1.3,
        }
    }

    pub fn step(self, step: isize) -> Self {
        let at = Self::ALL.iter().position(|&s| s == self).unwrap_or(1);
        Self::ALL[at.saturating_add_signed(step).min(Self::ALL.len() - 1)]
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    #[default]
    Blue,
    Purple,
    Pink,
    Orange,
    Green,
    Gray,
}

impl Accent {
    pub const ALL: [Self; 6] = [
        Self::Blue,
        Self::Purple,
        Self::Pink,
        Self::Orange,
        Self::Green,
        Self::Gray,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Blue => "Blue",
            Self::Purple => "Purple",
            Self::Pink => "Pink",
            Self::Orange => "Orange",
            Self::Green => "Green",
            Self::Gray => "Gray",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NewChat {
    pub project: ProjectPick,
    pub model: Option<String>,
    pub reasoning: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectPick {
    #[default]
    Recent,
    NoProject,
    Project(String),
}

impl From<Option<String>> for ProjectPick {
    fn from(project: Option<String>) -> Self {
        project.map_or(Self::NoProject, Self::Project)
    }
}

impl Prefs {
    pub fn load(path: &Path) -> (Self, bool) {
        match piron_json_file::load::<Prefs>(path) {
            Ok(Some(prefs)) => (prefs, true),
            Ok(None) => (Self::default(), false),
            Err(e) => {
                eprintln!("{e:#}");
                (Self::default(), false)
            }
        }
    }

    #[cfg(windows)]
    pub fn migrate_environment(&mut self, existed: bool, native_index: bool) -> bool {
        if !existed || self.environment.is_some() {
            return false;
        }
        // Older versions ran only in WSL, except for native preview builds.
        if native_index {
            self.environment = Some(Environment::Windows);
        } else if self.managed_wsl.is_some()
            || self.wsl_distribution.is_some()
            || !self.needs_onboarding()
        {
            self.environment = Some(Environment::Wsl);
        }
        self.environment.is_some()
    }

    pub fn note_launch_version(&mut self, current: &str, existed: bool) -> bool {
        self.available_release
            .take_if(|v| cfg!(windows) || !crate::update::newer(v, current).unwrap_or(false));

        match self.last_version.as_deref() {
            Some(previous) => {
                if crate::update::newer(current, previous).unwrap_or(false) {
                    self.last_version = Some(current.to_owned());
                    true
                } else {
                    false
                }
            }
            None => {
                self.last_version = Some(current.to_owned());
                // Existing prefs from before `last_version` existed: treat a release build
                // newer than the workspace version as an update.
                existed && crate::update::newer(current, env!("CARGO_PKG_VERSION")).unwrap_or(false)
            }
        }
    }

    pub fn note_onboarding_default(&mut self, existed: bool) -> bool {
        if self.onboarding_done.is_some() {
            return false;
        }
        // Save false on first launch so an interrupted setup isn't mistaken for a legacy install.
        self.onboarding_done = Some(existed);
        true
    }

    pub fn needs_onboarding(&self) -> bool {
        self.onboarding_done != Some(true)
    }

    pub fn seen_rev(&self) -> u64 {
        self.seen_rev
    }

    #[must_use]
    pub fn prime(&mut self, chats: &[Chat]) -> bool {
        let mut changed = false;
        for c in chats {
            if !self.seen.contains_key(&c.id) {
                self.seen.insert(c.id.clone(), c.last_message_at);
                changed = true;
            }
        }
        if changed {
            self.seen_rev = self.seen_rev.wrapping_add(1);
        }
        changed
    }

    #[must_use]
    pub fn prune_seen(&mut self, chats: &[Chat]) -> bool {
        let live: FxHashSet<&str> = chats.iter().map(|c| c.id.as_str()).collect();
        let before = self.seen.len();
        self.seen.retain(|id, _| live.contains(id.as_str()));
        if self.seen.len() != before {
            self.seen_rev = self.seen_rev.wrapping_add(1);
            true
        } else {
            false
        }
    }

    #[must_use]
    pub fn mark_seen(&mut self, chat: &Chat) -> bool {
        let Some(at) = chat.last_message_at else {
            return false;
        };
        if self.seen.get(&chat.id) == Some(&Some(at)) {
            return false;
        }
        self.seen.insert(chat.id.clone(), Some(at));
        self.seen_rev = self.seen_rev.wrapping_add(1);
        true
    }

    pub fn unseen(&self, chat: &Chat) -> bool {
        matches!(
            (self.seen.get(&chat.id), chat.last_message_at),
            (Some(Some(seen)), Some(at)) if at > *seen
        )
    }

    pub fn toggle_collapsed(&mut self, key: &str) {
        if !self.collapsed.remove(key) {
            self.collapsed.insert(key.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Prefs;

    #[cfg(windows)]
    #[test]
    fn preserve_existing_windows_environments_without_assuming_a_fresh_install_uses_wsl() {
        use super::Environment::{Windows, Wsl};
        let mut fresh = Prefs::default();
        fresh.note_onboarding_default(false);
        assert!(!fresh.migrate_environment(true, false));
        assert_eq!(fresh.environment, None);

        let mut old: Prefs = serde_json::from_str(r#"{"managed_wsl":"Ubuntu"}"#).unwrap();
        assert!(old.migrate_environment(true, false));
        assert_eq!(old.environment, Some(Wsl));
        old.environment = Some(Windows);
        let mut saved: Prefs = serde_json::from_value(serde_json::to_value(old).unwrap()).unwrap();
        assert!(!saved.migrate_environment(true, false));
        assert_eq!(saved.environment, Some(Windows));
        assert_eq!(saved.managed_wsl.as_deref(), Some("Ubuntu"));

        let mut preview = Prefs::default();
        assert!(preview.migrate_environment(true, true));
        assert_eq!(preview.environment, Some(Windows));
    }

    #[test]
    fn note_launch_version_announces_only_upgrades() {
        let mut fresh = Prefs::default();
        assert!(!fresh.note_launch_version("0.2.19", false));
        assert_eq!(fresh.last_version.as_deref(), Some("0.2.19"));
        fresh.available_release = Some("0.2.20".into());
        assert!(!fresh.note_launch_version("0.2.19", true));
        assert_eq!(
            fresh.available_release.as_deref(),
            (!cfg!(windows)).then_some("0.2.20")
        );
        assert!(fresh.note_launch_version("0.2.20", true));
        assert!(fresh.available_release.is_none());
        assert_eq!(fresh.last_version.as_deref(), Some("0.2.20"));
        assert!(!fresh.note_launch_version("0.2.0", true));
        assert_eq!(fresh.last_version.as_deref(), Some("0.2.20"));

        let mut legacy = Prefs::default();
        assert!(legacy.note_launch_version("0.2.19", true));
        assert_eq!(legacy.last_version.as_deref(), Some("0.2.19"));
    }

    #[test]
    fn onboarding_survives_relaunch_until_finished_or_skipped() {
        let mut fresh = Prefs::default();
        assert!(fresh.note_onboarding_default(false));
        assert!(fresh.needs_onboarding());

        let saved = serde_json::to_vec(&fresh).unwrap();
        let mut reopened: Prefs = serde_json::from_slice(&saved).unwrap();
        assert!(!reopened.note_onboarding_default(true));
        assert!(reopened.needs_onboarding());

        let mut legacy: Prefs = serde_json::from_str("{}").unwrap();
        assert!(legacy.note_onboarding_default(true));
        assert!(!legacy.needs_onboarding());
    }
}
