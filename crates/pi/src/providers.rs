use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use url::Url;

use crate::mcp::detect_indent;

pub const APIS: [&str; 4] = [
    "openai-completions",
    "openai-responses",
    "anthropic-messages",
    "google-generative-ai",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomProvider {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub auth_header: bool,
    /// Present when `models.json` sets `apiKey` (e.g. `$ENV_VAR`, `!command`, or a literal key).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    pub endpoints: Vec<Endpoint>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Endpoint {
    pub api: String,
    pub base_url: String,
    pub models: Vec<ModelSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSpec {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveProvider {
    #[serde(default)]
    pub editing: bool,
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub auth_header: bool,
    #[serde(default)]
    pub api_key: Option<String>,
    pub endpoints: Vec<Endpoint>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyAction {
    Keep,
    Store(String),
    ClearStored,
}

pub struct SavedProvider {
    pub previous: Option<Vec<u8>>,
    pub key_action: KeyAction,
}

/// Lists custom API-based providers defined in `models.json` (entries with `models`).
pub fn list(agent_dir: &Path) -> Result<Vec<CustomProvider>> {
    let Some(file) = read_models_json(agent_dir)? else {
        return Ok(Vec::new());
    };
    let Some(providers) = file.root.get("providers").and_then(Value::as_object) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (id, value) in providers {
        let Some(entry) = value.as_object() else {
            continue;
        };
        if let Some(provider) = parse_provider(id, entry) {
            out.push(provider);
        }
    }
    out.sort_by(|a, b| {
        let a_label = a.name.as_deref().unwrap_or(&a.id);
        let b_label = b.name.as_deref().unwrap_or(&b.id);
        a_label
            .bytes()
            .map(|c| c.to_ascii_lowercase())
            .cmp(b_label.bytes().map(|c| c.to_ascii_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(out)
}

/// Validates and writes a custom provider to `models.json`, preserving unknown fields and
/// per-model metadata on edit.
pub fn save(agent_dir: &Path, spec: &SaveProvider) -> Result<SavedProvider> {
    let id = spec.id.trim();
    validate_id(id)?;
    let name = clean_optional(spec.name.as_deref(), "Display name")?;
    let endpoints = validate_endpoints(&spec.endpoints)?;

    let raw_key = spec.api_key.as_deref().map(str::trim).unwrap_or("");
    if raw_key.contains(['\r', '\n']) {
        bail!("API key can't contain line breaks.");
    }
    if !spec.editing && raw_key.is_empty() {
        bail!("Enter an API key (use any placeholder for local servers).");
    }

    let existing_file = read_models_json(agent_dir)?;
    let (mut root, indent, previous) = match existing_file {
        Some(file) => (file.root, file.indent, Some(file.bytes)),
        None => (Map::new(), "  ".to_owned(), None),
    };

    let providers = root
        .entry("providers")
        .or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(providers) = providers else {
        bail!("models.json: expected \"providers\" to be an object");
    };

    if spec.editing {
        if !providers.contains_key(id) {
            bail!("Provider \"{id}\" isn't in models.json.");
        }
    } else if providers.contains_key(id) {
        bail!("Provider \"{id}\" already exists.");
    }

    let mut entry = providers
        .get(id)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    let mut existing_models: HashMap<String, Map<String, Value>> = HashMap::new();
    if let Some(models) = entry.get("models").and_then(Value::as_array) {
        for item in models {
            if let Some(obj) = item.as_object()
                && let Some(model_id) = obj.get("id").and_then(Value::as_str)
            {
                existing_models.insert(model_id.to_owned(), obj.clone());
            }
        }
    }

    match name {
        Some(name) => {
            entry.insert("name".to_owned(), Value::String(name));
        }
        None => {
            entry.remove("name");
        }
    }

    if spec.auth_header {
        entry.insert("authHeader".to_owned(), Value::Bool(true));
    } else {
        entry.remove("authHeader");
    }

    let single = endpoints.len() == 1;
    let mut models_out = Vec::new();
    if single {
        let endpoint = &endpoints[0];
        entry.insert(
            "baseUrl".to_owned(),
            Value::String(endpoint.base_url.clone()),
        );
        entry.insert("api".to_owned(), Value::String(endpoint.api.clone()));
        for model in &endpoint.models {
            let mut obj = existing_models.remove(&model.id).unwrap_or_default();
            obj.insert("id".to_owned(), Value::String(model.id.clone()));
            obj.remove("api");
            obj.remove("baseUrl");
            if let Some(model_name) = &model.name {
                obj.insert("name".to_owned(), Value::String(model_name.clone()));
            }
            models_out.push(Value::Object(obj));
        }
    } else {
        entry.remove("baseUrl");
        entry.remove("api");
        for endpoint in &endpoints {
            for model in &endpoint.models {
                let mut obj = existing_models.remove(&model.id).unwrap_or_default();
                obj.insert("id".to_owned(), Value::String(model.id.clone()));
                obj.insert("api".to_owned(), Value::String(endpoint.api.clone()));
                obj.insert(
                    "baseUrl".to_owned(),
                    Value::String(endpoint.base_url.clone()),
                );
                if let Some(model_name) = &model.name {
                    obj.insert("name".to_owned(), Value::String(model_name.clone()));
                }
                models_out.push(Value::Object(obj));
            }
        }
    }
    entry.insert("models".to_owned(), Value::Array(models_out));

    let key_action = if raw_key.is_empty() {
        KeyAction::Keep
    } else if raw_key.starts_with('$') || raw_key.starts_with('!') {
        entry.insert("apiKey".to_owned(), Value::String(raw_key.to_owned()));
        KeyAction::ClearStored
    } else {
        entry.remove("apiKey");
        KeyAction::Store(raw_key.to_owned())
    };

    providers.insert(id.to_owned(), Value::Object(entry));
    write_models_json(agent_dir, &root, &indent)?;
    Ok(SavedProvider {
        previous,
        key_action,
    })
}

/// Removes a custom provider entry from `models.json`.
pub fn remove(agent_dir: &Path, id: &str) -> Result<()> {
    let Some(mut file) = read_models_json(agent_dir)? else {
        bail!("Provider \"{id}\" isn't in models.json.");
    };
    let Some(providers) = file
        .root
        .get_mut("providers")
        .and_then(Value::as_object_mut)
    else {
        bail!("Provider \"{id}\" isn't in models.json.");
    };
    let Some(existing) = providers.get(id).and_then(Value::as_object) else {
        bail!("Provider \"{id}\" isn't in models.json.");
    };
    if parse_provider(id, existing).is_none() {
        bail!("Provider \"{id}\" isn't a custom provider.");
    }
    providers.remove(id);
    write_models_json(agent_dir, &file.root, &file.indent)
}

/// Restores `models.json` after a failed companion write to `auth.json`.
pub fn restore(agent_dir: &Path, previous: Option<&[u8]>) -> Result<()> {
    let path = agent_dir.join("models.json");
    match previous {
        Some(bytes) => piron_json_file::save_bytes(&path, bytes),
        None => match std::fs::remove_file(&path) {
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
            res => res.with_context(|| format!("removing {}", path.display())),
        },
    }
}

fn parse_provider(id: &str, entry: &Map<String, Value>) -> Option<CustomProvider> {
    let models = entry.get("models")?.as_array()?;
    if models.is_empty() {
        return None;
    }
    let provider_api = entry.get("api").and_then(Value::as_str);
    let provider_base_url = entry.get("baseUrl").and_then(Value::as_str);
    let mut endpoints: Vec<Endpoint> = Vec::new();
    let mut index: HashMap<(String, String), usize> = HashMap::new();

    for item in models {
        let obj = item.as_object()?;
        let model_id = obj.get("id")?.as_str()?.trim();
        if model_id.is_empty() {
            return None;
        }
        let api = obj
            .get("api")
            .and_then(Value::as_str)
            .or(provider_api)?
            .trim();
        let base_url = obj
            .get("baseUrl")
            .and_then(Value::as_str)
            .or(provider_base_url)?
            .trim();
        if api.is_empty() || base_url.is_empty() {
            return None;
        }
        let model_name = obj
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let key = (api.to_owned(), base_url.to_owned());
        let slot = match index.get(&key).copied() {
            Some(slot) => slot,
            None => {
                let slot = endpoints.len();
                index.insert(key.clone(), slot);
                endpoints.push(Endpoint {
                    api: key.0,
                    base_url: key.1,
                    models: Vec::new(),
                });
                slot
            }
        };
        endpoints[slot].models.push(ModelSpec {
            id: model_id.to_owned(),
            name: model_name,
        });
    }

    Some(CustomProvider {
        id: id.to_owned(),
        name: entry
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        auth_header: entry
            .get("authHeader")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        api_key: entry
            .get("apiKey")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        endpoints,
    })
}

fn validate_id(id: &str) -> Result<()> {
    if id.is_empty() {
        bail!("Enter a provider ID.");
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        bail!("Provider ID can only use letters, numbers, `_`, and `-`.");
    }
    Ok(())
}

fn clean_optional(value: Option<&str>, label: &str) -> Result<Option<String>> {
    let Some(trimmed) = value.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if trimmed.contains(['\r', '\n']) {
        bail!("{label} can't contain line breaks.");
    }
    Ok(Some(trimmed.to_owned()))
}

fn validate_endpoints(raw: &[Endpoint]) -> Result<Vec<Endpoint>> {
    if raw.is_empty() {
        bail!("Add at least one endpoint.");
    }
    let mut seen_models = HashSet::new();
    let mut out = Vec::with_capacity(raw.len());
    for endpoint in raw {
        let api = endpoint.api.trim();
        if !APIS.contains(&api) {
            bail!("Unsupported API \"{api}\".");
        }
        let base_url = endpoint.base_url.trim();
        let valid_url = Url::parse(base_url)
            .ok()
            .is_some_and(|u| matches!(u.scheme(), "http" | "https") && u.has_host());
        if !valid_url || base_url.contains(['\r', '\n']) {
            bail!("Enter an http:// or https:// base URL.");
        }
        if endpoint.models.is_empty() {
            bail!("Add at least one model ID for {base_url}.");
        }
        let mut models = Vec::with_capacity(endpoint.models.len());
        for model in &endpoint.models {
            let model_id = model.id.trim();
            if model_id.is_empty() || model_id.chars().any(char::is_whitespace) {
                bail!("Model IDs can't be empty or contain spaces.");
            }
            if !seen_models.insert(model_id.to_owned()) {
                bail!("Duplicate model ID \"{model_id}\".");
            }
            let model_name = clean_optional(model.name.as_deref(), "Model name")?;
            models.push(ModelSpec {
                id: model_id.to_owned(),
                name: model_name,
            });
        }
        out.push(Endpoint {
            api: api.to_owned(),
            base_url: base_url.to_owned(),
            models,
        });
    }
    Ok(out)
}

struct ModelsJson {
    root: Map<String, Value>,
    indent: String,
    bytes: Vec<u8>,
}

fn read_models_json(agent_dir: &Path) -> Result<Option<ModelsJson>> {
    let path = agent_dir.join("models.json");
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err).with_context(|| format!("reading {}", path.display())),
    };
    let text = std::str::from_utf8(&bytes)
        .with_context(|| format!("{} isn't valid UTF-8", path.display()))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let indent = detect_indent(text).unwrap_or("  ").to_owned();
    let parsed: Value =
        serde_json::from_str(text).with_context(|| format!("parsing {}", path.display()))?;
    let Value::Object(root) = parsed else {
        bail!(
            "{}: expected an object with a \"providers\" object",
            path.display()
        );
    };
    Ok(Some(ModelsJson {
        root,
        indent,
        bytes,
    }))
}

fn write_models_json(agent_dir: &Path, root: &Map<String, Value>, indent: &str) -> Result<()> {
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(indent.as_bytes());
    let mut ser = serde_json::Serializer::with_formatter(&mut out, formatter);
    Value::Object(root.clone()).serialize(&mut ser)?;
    out.push(b'\n');
    std::fs::create_dir_all(agent_dir)
        .with_context(|| format!("creating {}", agent_dir.display()))?;
    piron_json_file::save_bytes(&agent_dir.join("models.json"), &out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str) -> ModelSpec {
        ModelSpec {
            id: id.into(),
            name: None,
        }
    }

    #[test]
    fn saves_single_and_multi_endpoint_providers_and_preserves_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("models.json");

        // Single-endpoint provider with literal key delegates key storage to auth.json.
        let saved = save(
            dir.path(),
            &SaveProvider {
                editing: false,
                id: "litellm".into(),
                name: Some("LiteLLM".into()),
                auth_header: false,
                api_key: Some("sk-secret".into()),
                endpoints: vec![Endpoint {
                    api: "openai-completions".into(),
                    base_url: "https://llm.example.com/v1".into(),
                    models: vec![model("gpt-a"), model("claude-b")],
                }],
            },
        )
        .unwrap();
        assert_eq!(saved.key_action, KeyAction::Store("sk-secret".into()));
        let json: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(json["providers"]["litellm"]["api"], "openai-completions");
        assert_eq!(
            json["providers"]["litellm"]["baseUrl"],
            "https://llm.example.com/v1"
        );
        assert!(json["providers"]["litellm"].get("apiKey").is_none());

        // Multi-endpoint provider (Bifrost-style) puts api and baseUrl on each model.
        let saved = save(
            dir.path(),
            &SaveProvider {
                editing: false,
                id: "bifrost".into(),
                name: Some("Bifrost".into()),
                auth_header: true,
                api_key: Some("$BIFROST_KEY".into()),
                endpoints: vec![
                    Endpoint {
                        api: "anthropic-messages".into(),
                        base_url: "https://bifrost.example.com/anthropic".into(),
                        models: vec![model("claude-opus")],
                    },
                    Endpoint {
                        api: "openai-responses".into(),
                        base_url: "https://bifrost.example.com/openai/v1".into(),
                        models: vec![model("gpt-luna")],
                    },
                ],
            },
        )
        .unwrap();
        assert_eq!(saved.key_action, KeyAction::ClearStored);

        let providers = list(dir.path()).unwrap();
        assert_eq!(providers.len(), 2);
        let bifrost = providers.iter().find(|p| p.id == "bifrost").unwrap();
        assert!(bifrost.auth_header);
        assert_eq!(bifrost.api_key.as_deref(), Some("$BIFROST_KEY"));
        assert_eq!(bifrost.endpoints.len(), 2);

        // Preserve extra fields like cost/compat when editing.
        let mut raw: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        raw["providers"]["litellm"]["compat"] = serde_json::json!({"supportsStore": false});
        raw["providers"]["litellm"]["models"][0]["cost"] =
            serde_json::json!({"input": 1, "output": 2, "cacheRead": 0, "cacheWrite": 0});
        std::fs::write(&path, serde_json::to_string_pretty(&raw).unwrap()).unwrap();

        let edited = save(
            dir.path(),
            &SaveProvider {
                editing: true,
                id: "litellm".into(),
                name: Some("LiteLLM Proxy".into()),
                auth_header: false,
                api_key: None,
                endpoints: vec![Endpoint {
                    api: "openai-completions".into(),
                    base_url: "https://llm.example.com/v1".into(),
                    models: vec![model("gpt-a"), model("gemini-c")],
                }],
            },
        )
        .unwrap();
        assert_eq!(edited.key_action, KeyAction::Keep);
        let after: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            after["providers"]["litellm"]["compat"]["supportsStore"],
            false
        );
        assert_eq!(
            after["providers"]["litellm"]["models"][0]["cost"]["input"],
            1
        );
        assert_eq!(
            after["providers"]["litellm"]["models"]
                .as_array()
                .unwrap()
                .len(),
            2
        );

        // Pure built-in override is ignored by list and protected from remove.
        let mut with_override = after;
        with_override["providers"]["anthropic"] =
            serde_json::json!({"baseUrl": "https://proxy.example.com"});
        std::fs::write(&path, serde_json::to_string_pretty(&with_override).unwrap()).unwrap();
        assert_eq!(list(dir.path()).unwrap().len(), 2);
        assert!(remove(dir.path(), "anthropic").is_err());

        remove(dir.path(), "bifrost").unwrap();
        assert_eq!(list(dir.path()).unwrap().len(), 1);
    }

    #[test]
    fn rejects_invalid_specs() {
        let dir = tempfile::tempdir().unwrap();
        let bad = [
            SaveProvider {
                editing: false,
                id: "bad id".into(),
                name: None,
                auth_header: false,
                api_key: Some("k".into()),
                endpoints: vec![Endpoint {
                    api: "openai-completions".into(),
                    base_url: "https://example.com/v1".into(),
                    models: vec![model("m")],
                }],
            },
            SaveProvider {
                editing: false,
                id: "no-key".into(),
                name: None,
                auth_header: false,
                api_key: None,
                endpoints: vec![Endpoint {
                    api: "openai-completions".into(),
                    base_url: "https://example.com/v1".into(),
                    models: vec![model("m")],
                }],
            },
            SaveProvider {
                editing: false,
                id: "bad-url".into(),
                name: None,
                auth_header: false,
                api_key: Some("k".into()),
                endpoints: vec![Endpoint {
                    api: "openai-completions".into(),
                    base_url: "ftp://example.com".into(),
                    models: vec![model("m")],
                }],
            },
            SaveProvider {
                editing: false,
                id: "dup-models".into(),
                name: None,
                auth_header: false,
                api_key: Some("k".into()),
                endpoints: vec![
                    Endpoint {
                        api: "openai-completions".into(),
                        base_url: "https://a.example.com/v1".into(),
                        models: vec![model("same")],
                    },
                    Endpoint {
                        api: "anthropic-messages".into(),
                        base_url: "https://b.example.com/anthropic".into(),
                        models: vec![model("same")],
                    },
                ],
            },
        ];
        for spec in bad {
            assert!(save(dir.path(), &spec).is_err(), "accepted {:?}", spec.id);
        }
    }
}
