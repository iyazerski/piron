use std::path::{Path, PathBuf};

use anyhow::Result;
pub use piron_api::{GuiMode, Notify, SendBehavior, Settings};

pub fn path(state_dir: &Path) -> PathBuf {
    state_dir.join("settings.json")
}

pub fn load(state_dir: &Path) -> Result<Settings> {
    Ok(piron_json_file::load(&path(state_dir))?.unwrap_or_default())
}

pub fn save(state_dir: &Path, settings: &Settings) -> Result<()> {
    piron_json_file::save(&path(state_dir), settings)
}
