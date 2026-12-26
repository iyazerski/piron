use std::path::Path;
use std::ptr::{null, null_mut};

use anyhow::{Context, Result};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::Deserialize;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};

use super::Saved;

#[derive(Deserialize)]
#[serde(untagged)]
enum File {
    Protected(String),
    Legacy(Saved),
}

pub(super) fn load(path: &Path) -> Result<Option<Saved>> {
    let Some(file) = piron_json_file::load(path)? else {
        return Ok(None);
    };
    match file {
        File::Protected(encoded) => {
            let bytes =
                transform(STANDARD.decode(encoded)?, false).context("unlocking the phone link")?;
            Ok(Some(serde_json::from_slice(&bytes)?))
        }
        File::Legacy(saved) => {
            // Replace the plaintext atomically only after DPAPI succeeds.
            save(path, &saved)?;
            Ok(Some(saved))
        }
    }
}

pub(super) fn save(path: &Path, saved: &Saved) -> Result<()> {
    // Protect the relay address together with its credentials.
    let bytes = transform(serde_json::to_vec(saved)?, true).context("protecting the phone link")?;
    piron_json_file::save_compact(path, &STANDARD.encode(bytes))
}

fn transform(mut bytes: Vec<u8>, protect: bool) -> Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into()?,
        pbData: bytes.as_mut_ptr(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: the input lives through the call. Both APIs allocate the result
    // with LocalAlloc; copy it before freeing it. No prompts or machine scope.
    unsafe {
        let ok = if protect {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let mut result = vec![0; output.cbData as usize];
        if !result.is_empty() {
            std::ptr::copy_nonoverlapping(output.pbData, result.as_mut_ptr(), result.len());
        }
        LocalFree(output.pbData.cast());
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use crate::link::{SecretStore, Store};

    #[test]
    fn migrates_existing_links_and_preserves_unreadable_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store {
            dir: dir.path().to_owned(),
            secrets: SecretStore::File,
        };
        let path = dir.path().join("relay.json");
        let old = serde_json::json!({
            "relay": "https://relay.test",
            "secrets": { "token": "machine-token", "phones": ["phone-one"] }
        });
        piron_json_file::save_compact(&path, &old).unwrap();
        let link = store.load().unwrap().unwrap();
        assert_eq!(link.token, "machine-token");
        let migrated = std::fs::read_to_string(&path).unwrap();
        assert!(!migrated.contains("machine-token") && !migrated.contains("phone-one"));
        let mut link = store.load().unwrap().unwrap();
        assert_eq!(link.phones, ["phone-one"]);
        link.phones.push("phone-two".into());
        store.save(&link).unwrap();
        let restored = store.load().unwrap().unwrap();
        assert_eq!(restored.phones, ["phone-one", "phone-two"]);
        assert_eq!(restored.relay, "https://relay.test");
        std::fs::write(&path, r#""AAAA""#).unwrap();
        assert!(store.load().is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), r#""AAAA""#);
    }
}
