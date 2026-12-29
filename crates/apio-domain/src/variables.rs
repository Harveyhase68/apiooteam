use crate::model::{SecretRef, Variable};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use ts_rs::TS;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum VariableScope {
    Project,
    Collection,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct VariableOccurrence {
    pub name: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedVariable {
    pub id: Uuid,
    pub name: String,
    pub scope: VariableScope,
    pub overrides_project: bool,
    pub is_secret: bool,
    pub value: Option<String>,
    pub secret_ref: Option<SecretRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariableResolutionResult {
    pub rendered: String,
    pub unresolved: Vec<String>,
    pub used_secret_values: Vec<String>,
}

/// Extracts all unescaped `{{variable_name}}` occurrences with byte spans.
/// Escaped `\{{variable_name}}` sequences are skipped so literal double-braces remain usable.
pub fn extract_variable_occurrences(input: &str) -> Vec<VariableOccurrence> {
    let bytes = input.as_bytes();
    let mut results = Vec::new();
    let mut i = 0;

    while i + 3 < bytes.len() {
        if bytes[i] == b'\\' && i + 2 < bytes.len() && bytes[i + 1] == b'{' && bytes[i + 2] == b'{' {
            i += 3;
            continue;
        }

        if bytes[i] == b'{' && bytes[i + 1] == b'{' {
            if let Some(rel_end) = input[i + 2..].find("}}") {
                let name_raw = &input[i + 2..i + 2 + rel_end];
                let trimmed = name_raw.trim();
                if !trimmed.is_empty() && !trimmed.contains('{') && !trimmed.contains('}') {
                    let end = i + 2 + rel_end + 2;
                    results.push(VariableOccurrence {
                        name: trimmed.to_string(),
                        start: i,
                        end,
                    });
                    i = end;
                    continue;
                }
            }
        }
        i += 1;
    }

    results
}

/// Builds the effective variable lookup table where enabled Collection variables override Project variables.
pub fn build_effective_variables(
    project_vars: &[Variable],
    collection_vars: &[Variable],
) -> HashMap<String, ResolvedVariable> {
    let mut map = HashMap::new();

    for var in project_vars.iter().filter(|v| v.enabled) {
        map.insert(
            var.name.clone(),
            ResolvedVariable {
                id: var.id,
                name: var.name.clone(),
                scope: VariableScope::Project,
                overrides_project: false,
                is_secret: var.is_secret,
                value: var.value.clone(),
                secret_ref: var.secret_ref.clone(),
            },
        );
    }

    for var in collection_vars.iter().filter(|v| v.enabled) {
        let overrides_project = map.contains_key(&var.name);
        map.insert(
            var.name.clone(),
            ResolvedVariable {
                id: var.id,
                name: var.name.clone(),
                scope: VariableScope::Collection,
                overrides_project,
                is_secret: var.is_secret,
                value: var.value.clone(),
                secret_ref: var.secret_ref.clone(),
            },
        );
    }

    map
}

/// Resolves `{{variable_name}}` placeholders at execution time without mutating stored request data.
///
/// `secret_lookup` resolves `SecretRef` values from the OS keyring on demand.
pub fn resolve_template<F>(
    input: &str,
    project_vars: &[Variable],
    collection_vars: &[Variable],
    mut secret_lookup: F,
) -> VariableResolutionResult
where
    F: FnMut(&SecretRef) -> Option<String>,
{
    let effective = build_effective_variables(project_vars, collection_vars);
    let occurrences = extract_variable_occurrences(input);

    let mut rendered = String::with_capacity(input.len());
    let mut unresolved_seen = HashSet::new();
    let mut unresolved = Vec::new();
    let mut used_secret_values = Vec::new();

    let mut cursor = 0;
    for occ in occurrences {
        rendered.push_str(&unescape_braces(&input[cursor..occ.start]));

        if let Some(var) = effective.get(&occ.name) {
            let resolved_value = if var.is_secret {
                var.secret_ref
                    .as_ref()
                    .and_then(&mut secret_lookup)
                    .inspect(|val| {
                        if !val.is_empty() {
                            used_secret_values.push(val.clone());
                        }
                    })
            } else {
                var.value.clone()
            };

            if let Some(val) = resolved_value {
                rendered.push_str(&val);
            } else {
                rendered.push_str(&input[occ.start..occ.end]);
                if unresolved_seen.insert(occ.name.clone()) {
                    unresolved.push(occ.name);
                }
            }
        } else {
            rendered.push_str(&input[occ.start..occ.end]);
            if unresolved_seen.insert(occ.name.clone()) {
                unresolved.push(occ.name);
            }
        }

        cursor = occ.end;
    }

    rendered.push_str(&unescape_braces(&input[cursor..]));

    VariableResolutionResult {
        rendered,
        unresolved,
        used_secret_values,
    }
}

fn unescape_braces(segment: &str) -> String {
    segment.replace(r"\{{", "{{")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SecretScope;

    #[test]
    fn collection_variables_override_project_variables() {
        let project_vars = vec![
            Variable::new_plain("base_url", "https://prod.example.com"),
            Variable::new_plain("version", "v1"),
        ];
        let collection_vars = vec![Variable::new_plain("base_url", "https://staging.example.com")];

        let res = resolve_template(
            "{{base_url}}/{{version}}/users?token={{missing}}",
            &project_vars,
            &collection_vars,
            |_| None,
        );

        assert_eq!(
            res.rendered,
            "https://staging.example.com/v1/users?token={{missing}}"
        );
        assert_eq!(res.unresolved, vec!["missing"]);
    }

    #[test]
    fn secret_variables_resolve_via_lookup_and_track_for_redaction() {
        let secret_ref = SecretRef::new(SecretScope::ProjectVariable, "var:proj:1");
        let project_vars = vec![Variable::new_secret("api_key", secret_ref.clone())];

        let res = resolve_template(
            "Bearer {{api_key}} and literal \\{{not_a_var}}",
            &project_vars,
            &[],
            |sr| {
                if sr == &secret_ref {
                    Some("super-secret-token".to_string())
                } else {
                    None
                }
            },
        );

        assert_eq!(res.rendered, "Bearer super-secret-token and literal {{not_a_var}}");
        assert!(res.unresolved.is_empty());
        assert_eq!(res.used_secret_values, vec!["super-secret-token"]);
    }

    #[test]
    fn disabled_variables_are_ignored() {
        let mut proj = Variable::new_plain("host", "https://a.test");
        let mut coll = Variable::new_plain("host", "https://b.test");
        coll.enabled = false;

        let res = resolve_template("{{host}}/ping", &[proj.clone()], &[coll], |_| None);
        assert_eq!(res.rendered, "https://a.test/ping");

        proj.enabled = false;
        let res2 = resolve_template("{{host}}/ping", &[proj], &[], |_| None);
        assert_eq!(res2.rendered, "{{host}}/ping");
        assert_eq!(res2.unresolved, vec!["host"]);
    }
}
