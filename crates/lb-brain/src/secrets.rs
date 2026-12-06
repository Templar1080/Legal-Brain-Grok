//! Where API keys live when they are not supposed to be in the shell.
//!
//! Three places are consulted, in this order:
//!
//! 1. **the environment** (`GROQ_API_KEY`, `LB_LLM_API_KEY`, …) — highest
//!    priority, so a container can override whatever the image was built with;
//! 2. **a secrets file inside the project** — `secrets/keys.json` by default,
//!    or `LB_SECRETS_FILE`; the file is listed in `.gitignore` and read at
//!    startup with its permissions checked;
//! 3. **keys compiled into the binary** — `data/keys.local.json` is embedded at
//!    build time by `build.rs` when it exists. It is the same git-ignored file,
//!    so a private build can ship keys without a shell script, and a public
//!    repository never contains them.
//!
//! A key is never written to a log, a record, an API response or an error
//! message: callers ask for `lookup(name)` and get `Option<String>`.
//!
//! Honest limits: anything compiled into a binary can be extracted from it by
//! somebody who has the binary, and a key in a file is only as protected as the
//! file's permissions. This module makes keys *possible* to keep in the project
//! without putting them in version control; it does not make a stolen binary
//! safe.

use lb_json::Json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

// Written by build.rs: `pub static EMBEDDED_SECRETS: &str = "<json or empty>";`
include!(concat!(env!("OUT_DIR"), "/embedded_secrets.rs"));

/// The loaded secrets file (path, keys, and whether its permissions are lax).
struct Loaded {
    path: Option<PathBuf>,
    keys: BTreeMap<String, String>,
    /// True when the file is readable by other users on this machine.
    world_readable: bool,
    /// Where the keys came from: `env`, `file`, `embedded` or `none`.
    source: &'static str,
}

fn parse_secrets(text: &str) -> BTreeMap<String, String> {
    let mut keys = BTreeMap::new();
    let Ok(value) = Json::parse(text) else {
        return keys;
    };
    // Two shapes are accepted so a hand-written file is hard to get wrong:
    //   {"free": {"groq-cloud": "gsk_…"}, "llm": {"api_key": "…"}}
    //   {"GROQ_API_KEY": "gsk_…", "LB_LLM_API_KEY": "…"}
    if let Some(Json::Obj(pairs)) = value.get("free") {
        for (slug, key) in pairs {
            if let Some(secret) = key.as_str() {
                if !secret.trim().is_empty() {
                    keys.insert(format!("free:{slug}"), secret.trim().to_string());
                }
            }
        }
    }
    if let Some(Json::Obj(pairs)) = value.get("llm") {
        for (name, key) in pairs {
            if let Some(secret) = key.as_str() {
                if !secret.trim().is_empty() {
                    keys.insert(format!("llm:{name}"), secret.trim().to_string());
                }
            }
        }
    }
    if let Json::Obj(pairs) = &value {
        for (name, key) in pairs {
            if name == "free" || name == "llm" || name == "comment" {
                continue;
            }
            if let Some(secret) = key.as_str() {
                if !secret.trim().is_empty() {
                    keys.insert(name.clone(), secret.trim().to_string());
                }
            }
        }
    }
    keys
}

fn candidate_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(explicit) = std::env::var("LB_SECRETS_FILE") {
        let explicit = explicit.trim().to_string();
        if !explicit.is_empty() {
            paths.push(PathBuf::from(explicit));
            return paths;
        }
    }
    paths.push(PathBuf::from("secrets/keys.json"));
    paths.push(PathBuf::from("secrets.json"));
    if let Ok(dir) = std::env::var("LB_DATA_DIR") {
        let dir = dir.trim();
        if !dir.is_empty() {
            paths.push(Path::new(dir).join("secrets.json"));
        }
    }
    paths
}

#[cfg(unix)]
fn is_world_readable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|meta| meta.permissions().mode() & 0o077 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_world_readable(_path: &Path) -> bool {
    false
}

fn load() -> Loaded {
    for path in candidate_paths() {
        if let Ok(text) = std::fs::read_to_string(&path) {
            let keys = parse_secrets(&text);
            if !keys.is_empty() {
                return Loaded {
                    world_readable: is_world_readable(&path),
                    path: Some(path),
                    keys,
                    source: "file",
                };
            }
        }
    }
    let embedded = parse_secrets(EMBEDDED_SECRETS);
    if !embedded.is_empty() {
        return Loaded {
            path: None,
            keys: embedded,
            world_readable: false,
            source: "embedded",
        };
    }
    Loaded { path: None, keys: BTreeMap::new(), world_readable: false, source: "none" }
}

fn loaded() -> &'static Loaded {
    static LOADED: OnceLock<Loaded> = OnceLock::new();
    LOADED.get_or_init(load)
}

/// One secret by name: environment first, then the project's secrets file, then
/// whatever was compiled in. `name` is an environment-variable name
/// (`GROQ_API_KEY`) or `free:<slug>` / `llm:<name>` for the file's shorthand.
pub fn lookup(name: &str) -> Option<String> {
    if let Ok(value) = std::env::var(name) {
        let value = value.trim().to_string();
        if !value.is_empty() {
            return Some(value);
        }
    }
    let loaded = loaded();
    if let Some(value) = loaded.keys.get(name) {
        return Some(value.clone());
    }
    // A caller passes the name it would have used in the environment; the file
    // uses the shorter `llm:api_key` / `free:<slug>` spelling. Both reach the
    // same key.
    if name.eq_ignore_ascii_case("LB_LLM_API_KEY") {
        if let Some(value) = loaded.keys.get("llm:api_key") {
            return Some(value.clone());
        }
    }
    // `GROQ_API_KEY` in the environment, `free:groq-cloud` in the file.
    for (key, value) in &loaded.keys {
        if let Some(slug) = key.strip_prefix("free:") {
            if let Some(provider) = crate::freeapi::lookup(slug) {
                let matches_env = provider
                    .key_var()
                    .map(|var| var.eq_ignore_ascii_case(name))
                    .unwrap_or(false);
                let matches_alias = provider
                    .env_aliases
                    .iter()
                    .any(|alias| alias.eq_ignore_ascii_case(name));
                if matches_env || matches_alias {
                    return Some(value.clone());
                }
            }
            let candidate = slug.to_ascii_lowercase().replace('-', "_");
            if name.eq_ignore_ascii_case(&format!("{candidate}_API_KEY")) {
                return Some(value.clone());
            }
        }
    }
    let lower = name.to_ascii_lowercase();
    for (key, value) in &loaded.keys {
        if key.eq_ignore_ascii_case(&lower) {
            return Some(value.clone());
        }
    }
    None
}


/// Look up the key of a free provider by its slug.
pub fn free_key(slug: &str) -> Option<String> {
    lookup(&format!("free:{slug}")).or_else(|| {
        // Fall back to the provider's env variable name, which the catalogue
        // already knows.
        crate::freeapi::lookup(slug)
            .and_then(|provider| provider.key_var())
            .and_then(lookup)
    })
}

/// A description for the banner and the admin view. Never contains a key.
pub fn describe() -> Json {
    let loaded = loaded();
    let filenames: Vec<String> = loaded
        .keys
        .keys()
        .map(|key| {
            if let Some(slug) = key.strip_prefix("free:") {
                slug.to_string()
            } else if let Some(name) = key.strip_prefix("llm:") {
                format!("llm.{name}")
            } else {
                "<env name>".to_string()
            }
        })
        .collect();
    Json::obj([
        ("source", Json::from(loaded.source)),
        (
            "path",
            Json::from(
                loaded
                    .path
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default(),
            ),
        ),
        ("keys", Json::from(loaded.keys.len() as u64)),
        ("world_readable", Json::from(loaded.world_readable)),
        (
            "names",
            Json::Arr(filenames.into_iter().map(Json::from).collect()),
        ),
        (
            "embedded",
            Json::from(!parse_secrets(EMBEDDED_SECRETS).is_empty()),
        ),
    ])
}

/// True when the secrets file exists but other users on the machine can read it.
pub fn permission_warning() -> Option<String> {
    let loaded = loaded();
    if loaded.world_readable {
        loaded
            .path
            .as_ref()
            .map(|path| path.display().to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_with_both_shapes_is_understood() {
        let keys = parse_secrets(
            r#"{"free": {"groq-cloud": "k1"}, "llm": {"api_key": "k2"}, "GROQ_API_KEY": "k3"}"#,
        );
        assert_eq!(keys.get("free:groq-cloud").map(String::as_str), Some("k1"));
        assert_eq!(keys.get("llm:api_key").map(String::as_str), Some("k2"));
        assert_eq!(keys.get("GROQ_API_KEY").map(String::as_str), Some("k3"));
    }

    #[test]
    fn blank_values_are_not_secrets() {
        let keys = parse_secrets(r#"{"free": {"groq-cloud": "   "}, "llm": {}}"#);
        assert!(keys.is_empty());
    }

    #[test]
    fn the_description_never_contains_a_key() {
        let keys = parse_secrets(r#"{"free": {"groq-cloud": "gsk_secret_value"}}"#);
        assert_eq!(keys.len(), 1);
        let described = describe().render();
        assert!(!described.contains("gsk_secret_value"), "{described}");
        assert!(described.contains("source"));
    }

    #[test]
    fn the_environment_wins_over_whatever_was_loaded() {
        // A unique variable name keeps this test independent of the machine.
        let name = format!("LB_TEST_SECRET_{}", lb_crypto::random_token(6));
        assert_eq!(lookup(&name), None);
        std::env::set_var(&name, "from-env");
        assert_eq!(lookup(&name).as_deref(), Some("from-env"));
        std::env::remove_var(&name);
    }
}
