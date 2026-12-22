use std::io::{BufWriter, ErrorKind, Write};
use std::path::Path;

use anyhow::{Context, Result};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tempfile::NamedTempFile;

/// Replace lone JSON surrogate escapes in place; JSON.stringify emits them but serde rejects them.
pub fn fix_surrogates(buf: &mut [u8]) {
    let hex = |buf: &[u8], at: usize| -> Option<u16> {
        let digits = std::str::from_utf8(buf.get(at..at + 4)?).ok()?;
        u16::from_str_radix(digits, 16).ok()
    };
    let escape = |buf: &[u8], at: usize| -> Option<u16> {
        (buf.get(at..at + 2)? == b"\\u").then(|| hex(buf, at + 2))?
    };
    let mut i = 0;
    while i < buf.len()
        && let Some(offset) = memchr::memchr(b'\\', &buf[i..])
    {
        i += offset;
        let Some(unit) = escape(buf, i) else {
            // Another escape, like `\\`, whose second byte mustn't start one.
            i += 2;
            continue;
        };
        let paired = (0xD800..0xDC00).contains(&unit)
            && escape(buf, i + 6).is_some_and(|low| (0xDC00..0xE000).contains(&low));
        if paired {
            i += 12;
        } else {
            if (0xD800..0xE000).contains(&unit) {
                buf[i + 2..i + 6].copy_from_slice(b"fffd");
            }
            i += 6;
        }
    }
}

pub fn load<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .with_context(|| format!("parsing {}", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

/// Atomically replace the file with mode 0600; callers may store secrets.
/// A link stays a link: the file it points to is replaced.
pub fn save<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    save_with(path, |writer| {
        Ok(serde_json::to_writer_pretty(writer, value)?)
    })
}

pub fn save_compact<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    save_with(path, |writer| Ok(serde_json::to_writer(writer, value)?))
}

pub fn save_bytes(path: &Path, bytes: &[u8]) -> Result<()> {
    save_with(path, |writer| Ok(writer.write_all(bytes)?))
}

fn save_with(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<NamedTempFile>) -> Result<()>,
) -> Result<()> {
    let target = path.canonicalize();
    let path = target.as_deref().unwrap_or(path);
    let dir = path.parent().context("missing parent directory")?;
    let tmp = NamedTempFile::new_in(dir)
        .with_context(|| format!("creating a file in {}", dir.display()))?;
    let mut writer = BufWriter::with_capacity(64 << 10, tmp);
    write(&mut writer)?;
    let tmp = writer.into_inner().map_err(|e| e.into_error())?;
    tmp.as_file().sync_all()?;
    // Close before replacing the destination on Windows.
    tmp.into_temp_path()
        .persist(path)
        .map_err(std::io::Error::from)
        .with_context(|| format!("writing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_save_keeps_the_previous_file_and_cleans_up() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("state.json");
        save(&path, &["first"])?;
        save_compact(&path, &["second"])?;

        // A tuple cannot be a JSON object key.
        let invalid = std::collections::BTreeMap::from([((1, 2), true)]);
        assert!(save(&path, &invalid).is_err());
        assert_eq!(std::fs::read_to_string(&path)?, r#"["second"]"#);
        assert_eq!(dir.path().read_dir()?.count(), 1);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn replacing_a_linked_public_file_keeps_the_link_and_secrets_private() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir()?;
        let path = dir.path().join("key");
        std::fs::write(&path, b"public")?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644))?;
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&path, &link)?;
        save_bytes(&link, b"secret")?;
        assert!(link.symlink_metadata()?.is_symlink());
        assert_eq!(std::fs::read(&path)?, b"secret");
        assert_eq!(path.metadata()?.permissions().mode() & 0o777, 0o600);
        Ok(())
    }

    #[test]
    fn fix_surrogates_replaces_lone_surrogates_and_handles_trailing_backslash() {
        let mut buf = br#"{"a":"\\ud83d","b":"\ud83d\ude00","c":"\ud83d","d":"\"#.to_vec();
        fix_surrogates(&mut buf);
        assert_eq!(
            std::str::from_utf8(&buf).unwrap(),
            r#"{"a":"\\ud83d","b":"\ud83d\ude00","c":"\ufffd","d":"\"#
        );
    }
}
