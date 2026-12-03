//! The model list a picker shows: one structured entry per model instead of the flat mix of
//! aliases and ids the harness probe returns.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::harness::ModelCatalog;

/// Where a model in the list came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelSource {
    /// The harness (or an endpoint) reported it.
    Detected,
    /// Named in a configuration file but not reported by the harness.
    Configured,
    /// Entered by the person.
    Typed,
}

/// One model in a picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelEntry {
    /// The exact id to pass to the harness.
    pub id: String,
    /// A friendly name, e.g. `Sonnet 5.5`.
    pub display_name: String,
    /// `haiku`, `sonnet`, `opus`, `fable` or `other`.
    pub family: String,
    /// The harness that runs it, e.g. `claude`.
    pub harness: String,
    pub source: ModelSource,
    /// Whether the harness itself reported the model.
    pub found: bool,
}

const FAMILIES: [&str; 4] = ["haiku", "sonnet", "opus", "fable"];

fn family_rank(family: &str) -> usize {
    FAMILIES
        .iter()
        .position(|f| *f == family)
        .unwrap_or(FAMILIES.len())
}

/// Splits `claude-sonnet-5-5[1m]` into the family, the version numbers and the context suffix.
fn parse_claude_id(id: &str) -> Option<(String, Vec<u32>, bool)> {
    let lower = id.trim().to_ascii_lowercase();
    let (base, long) = match lower.strip_suffix("[1m]") {
        Some(b) => (b.to_string(), true),
        None => (lower, false),
    };
    let family = FAMILIES
        .iter()
        .find(|f| base.split('-').any(|p| p == **f))?;
    let mut version = Vec::new();
    for part in base.split('-') {
        // A build date such as 20250514 is not a version.
        if part.len() <= 3 {
            if let Ok(n) = part.parse::<u32>() {
                version.push(n);
            }
        }
    }
    Some((family.to_string(), version, long))
}

fn title_case(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// A friendly name for a model id (`claude-sonnet-5-5` is `Sonnet 5.5`; an alias is the family).
pub fn display_name(harness: &str, id: &str) -> String {
    if harness == "claude" {
        if let Some((family, version, long)) = parse_claude_id(id) {
            let mut name = title_case(&family);
            if !version.is_empty() {
                let v: Vec<String> = version.iter().map(u32::to_string).collect();
                name = format!("{name} {}", v.join("."));
            }
            if long {
                name.push_str(" (1M)");
            }
            return name;
        }
    }
    id.trim().to_string()
}

fn entry_family(harness: &str, id: &str) -> String {
    if harness == "claude" {
        if let Some((family, _, _)) = parse_claude_id(id) {
            return family;
        }
        return "other".into();
    }
    let lower = id.to_ascii_lowercase();
    FAMILIES
        .iter()
        .find(|f| lower.contains(**f))
        .map(|f| f.to_string())
        .unwrap_or_else(|| "other".into())
}

/// Builds the sorted, de-duplicated list. For Claude a short alias is dropped when a full id of
/// the same family is known and the alias points at it (or names only the family); `typed` are
/// the ids the person entered by hand.
pub fn build_model_entries(
    harness: &str,
    catalog: &ModelCatalog,
    typed: &[String],
) -> Vec<ModelEntry> {
    let harness = harness.trim().to_ascii_lowercase();
    let discovered: HashSet<&str> = catalog
        .discovered_models
        .iter()
        .map(String::as_str)
        .collect();
    let typed_set: HashSet<&str> = typed.iter().map(|t| t.trim()).collect();
    let mut ids: Vec<String> = Vec::new();
    for id in catalog
        .effective_models
        .iter()
        .chain(typed.iter())
    {
        let id = id.trim();
        if !id.is_empty() && !ids.iter().any(|i| i == id) {
            ids.push(id.to_string());
        }
    }
    if harness == "claude" {
        let full: Vec<String> = ids
            .iter()
            .filter(|i| i.starts_with("claude-"))
            .cloned()
            .collect();
        let aliases: &HashMap<String, String> = &catalog.aliases;
        let covered = |id: &str| -> bool {
            if id.starts_with("claude-") {
                return false;
            }
            if let Some(target) = aliases.get(id) {
                if full.iter().any(|f| f == target) {
                    return true;
                }
            }
            FAMILIES.contains(&id) && full.iter().any(|f| entry_family(&harness, f) == id)
        };
        ids.retain(|id| !covered(id));
    }
    let mut entries: Vec<ModelEntry> = ids
        .into_iter()
        .map(|id| {
            let found = discovered.contains(id.as_str());
            let source = if found {
                ModelSource::Detected
            } else if typed_set.contains(id.as_str()) {
                ModelSource::Typed
            } else {
                ModelSource::Configured
            };
            ModelEntry {
                display_name: display_name(&harness, &id),
                family: entry_family(&harness, &id),
                harness: harness.clone(),
                id,
                source,
                found,
            }
        })
        .collect();
    sort_model_entries(&mut entries);
    entries
}

/// Harness, then family order (haiku, sonnet, opus, fable, other), then version descending.
pub fn sort_model_entries(entries: &mut [ModelEntry]) {
    let versions: BTreeMap<String, Vec<u32>> = entries
        .iter()
        .map(|e| {
            let v = parse_claude_id(&e.id).map(|p| p.1).unwrap_or_default();
            (e.id.clone(), v)
        })
        .collect();
    entries.sort_by(|a, b| {
        a.harness
            .cmp(&b.harness)
            .then(family_rank(&a.family).cmp(&family_rank(&b.family)))
            .then_with(|| versions[&b.id].cmp(&versions[&a.id]))
            .then_with(|| a.id.cmp(&b.id))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog(discovered: &[&str], effective: &[&str], aliases: &[(&str, &str)]) -> ModelCatalog {
        ModelCatalog {
            harness: "claude".into(),
            discovered_models: discovered.iter().map(|s| s.to_string()).collect(),
            effective_models: effective.iter().map(|s| s.to_string()).collect(),
            aliases: aliases
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
            allowed: vec![],
            denied: vec![],
            endpoints: vec![],
            verified: false,
            from_cache: false,
            updated_at_epoch_secs: 0,
            warnings: vec![],
        }
    }

    #[test]
    fn friendly_names() {
        assert_eq!(display_name("claude", "claude-sonnet-5-5"), "Sonnet 5.5");
        assert_eq!(display_name("claude", "claude-opus-4-20250514"), "Opus 4");
        assert_eq!(display_name("claude", "sonnet"), "Sonnet");
        assert_eq!(
            display_name("claude", "claude-sonnet-5-5[1m]"),
            "Sonnet 5.5 (1M)"
        );
        assert_eq!(display_name("opencode", "x/y"), "x/y");
    }

    #[test]
    fn claude_aliases_are_not_listed_twice_and_order_is_stable() {
        let all = [
            "haiku",
            "sonnet",
            "opus",
            "fable",
            "claude-opus-5-5",
            "claude-sonnet-5-5",
            "claude-sonnet-4-5",
            "claude-haiku-5-5",
            "custom-thing",
        ];
        let cat = catalog(&all, &all, &[("fast", "claude-haiku-5-5")]);
        let out = build_model_entries("claude", &cat, &[]);
        let ids: Vec<&str> = out.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "claude-haiku-5-5",
                "claude-sonnet-5-5",
                "claude-sonnet-4-5",
                "claude-opus-5-5",
                // no full Fable id is known, so the alias stays
                "fable",
                "custom-thing",
            ]
        );
        assert!(out.iter().all(|e| e.harness == "claude" && e.found));
        assert_eq!(out[1].display_name, "Sonnet 5.5");
    }

    #[test]
    fn models_the_policy_removed_are_not_offered() {
        let cat = catalog(
            &["claude-sonnet-5-5", "claude-haiku-5-5"],
            &["claude-sonnet-5-5"],
            &[],
        );
        let out = build_model_entries("claude", &cat, &[]);
        let ids: Vec<&str> = out.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, vec!["claude-sonnet-5-5"]);
    }

    #[test]
    fn sources_and_found() {
        let cat = catalog(
            &["claude-sonnet-5-5"],
            &["claude-sonnet-5-5", "claude-opus-5-5"],
            &[],
        );
        let out = build_model_entries("claude", &cat, &["my-model".into()]);
        let by = |id: &str| out.iter().find(|e| e.id == id).unwrap().clone();
        assert_eq!(by("claude-sonnet-5-5").source, ModelSource::Detected);
        assert_eq!(by("claude-opus-5-5").source, ModelSource::Configured);
        assert!(!by("claude-opus-5-5").found);
        assert_eq!(by("my-model").source, ModelSource::Typed);
        assert_eq!(by("my-model").family, "other");
    }
}
