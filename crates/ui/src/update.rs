//! Update operations block on system curl and filesystem work; run them off the UI thread.

#[cfg(target_os = "macos")]
mod bundle;
#[cfg(any(windows, test))]
mod signed;
#[cfg(windows)]
mod windows;

use std::fmt::Write as _;
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde::de::DeserializeOwned;

#[cfg(target_os = "macos")]
pub use bundle::{install, relaunch};
#[cfg(windows)]
pub use windows::{install, relaunch};

const REPO: &str = "iyazerski/piron";

pub fn available() -> Result<Option<String>> {
    #[derive(Deserialize)]
    struct Release {
        tag_name: String,
    }
    let release: Release = latest(
        "application/vnd.github+json",
        &format!("https://api.github.com/repos/{REPO}/releases/latest"),
    )?;
    let latest = release.tag_name.trim_start_matches('v');
    Ok(newer(latest, crate::VERSION)?.then(|| latest.to_owned()))
}

/// The release `pi update` would install, from where pi itself looks.
pub fn pi_available(current: &str) -> Result<Option<String>> {
    #[derive(Deserialize)]
    struct Release {
        version: String,
    }
    let release: Release = latest("application/json", "https://pi.dev/api/latest-version")?;
    let latest = release.version.trim();
    Ok(newer(latest, current)?.then(|| latest.to_owned()))
}

fn latest<T: DeserializeOwned>(accept: &str, url: &str) -> Result<T> {
    let body = curl(&[
        "-H",
        &format!("Accept: {accept}"),
        // Overrides curl()'s download limit: quitting waits for a stuck check.
        "--max-time",
        "30",
        url,
    ])?;
    serde_json::from_slice(&body).with_context(|| format!("reading {url}"))
}

pub fn release_page(version: &str) -> String {
    format!("https://github.com/{REPO}/releases/tag/v{version}")
}

/// A bug report with the issue form's version fields filled in.
pub fn bug_report_page(pi: Option<&str>) -> String {
    let mut url = format!(
        "https://github.com/{REPO}/issues/new?template=bug_report.yml&version={}",
        query(crate::VERSION)
    );
    if let Some(pi) = pi {
        let _ = write!(url, "&pi={}", query(pi));
    }
    if let Some(macos) = macos_version() {
        let _ = write!(url, "&macos={}", query(&macos));
    }
    url
}

fn query(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'_' | b'~' => {
                out.push(char::from(b));
            }
            _ => {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

fn macos_version() -> Option<String> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let plist = std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist").ok()?;
    let (_, rest) = plist.split_once("<key>ProductVersion</key>")?;
    let (_, rest) = rest.split_once("<string>")?;
    Some(rest.split_once("</string>")?.0.trim().to_owned())
}

pub(crate) fn newer(candidate: &str, current: &str) -> Result<bool> {
    let parse =
        |v: &str| semver::Version::parse(v).with_context(|| format!("unexpected version {v}"));
    Ok(parse(candidate)? > parse(current)?)
}

#[cfg(any(target_os = "macos", windows))]
fn release_base(version: &str) -> Result<String> {
    anyhow::ensure!(
        newer(version, crate::VERSION)?,
        "the requested update isn't newer than this app"
    );
    Ok(format!(
        "https://github.com/{REPO}/releases/download/v{version}"
    ))
}

fn curl(args: &[&str]) -> Result<Vec<u8>> {
    #[cfg(target_os = "macos")]
    let mut command = Command::new("/usr/bin/curl");
    // Windows has shipped curl since Windows 10 1803.
    #[cfg(not(target_os = "macos"))]
    let mut command = Command::new("curl");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(
        &mut command,
        windows_sys::Win32::System::Threading::CREATE_NO_WINDOW,
    );
    let output = command
        .args(["-fsSL", "--max-time", "300", "-A", "Piron"])
        .args(args)
        .output()
        .context("running curl")?;
    if !output.status.success() {
        bail!(
            "downloading {} failed: {}",
            args.last().unwrap_or(&""),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output.stdout)
}
