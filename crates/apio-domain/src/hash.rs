use serde::Serialize;
use serde_json::{Map, Value};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum HashError {
    #[error("failed to serialize value for canonical hashing: {0}")]
    Serialize(#[from] serde_json::Error),
}

/// Recursively sorts JSON object keys so serialization is deterministic across platforms
/// and independent of struct/map insertion ordering.
fn canonicalize_value(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map
                .into_iter()
                .map(|(k, v)| (k, canonicalize_value(v)))
                .collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));

            let mut sorted = Map::with_capacity(entries.len());
            for (k, v) in entries {
                sorted.insert(k, v);
            }
            Value::Object(sorted)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(canonicalize_value).collect()),
        other => other,
    }
}

/// Produces deterministic compact UTF-8 JSON bytes with recursively sorted object keys.
pub fn canonical_json_bytes<T: Serialize>(value: &T) -> Result<Vec<u8>, HashError> {
    let json_value = serde_json::to_value(value)?;
    let canonical = canonicalize_value(json_value);
    Ok(serde_json::to_vec(&canonical)?)
}

/// Computes a prefixed BLAKE3 hex digest (`b3:<hex>`) over the canonical JSON representation.
pub fn compute_content_hash<T: Serialize>(value: &T) -> Result<String, HashError> {
    let bytes = canonical_json_bytes(value)?;
    let hash = blake3::hash(&bytes);
    Ok(format!("b3:{}", hash.to_hex()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn canonical_hash_is_order_independent_for_objects() {
        let a = json!({
            "b": 1,
            "a": { "y": true, "x": "hello" },
            "arr": [2, 1]
        });
        let b = json!({
            "a": { "x": "hello", "y": true },
            "arr": [2, 1],
            "b": 1
        });
        let c = json!({
            "a": { "x": "hello", "y": true },
            "arr": [1, 2],
            "b": 1
        });

        let ha = compute_content_hash(&a).unwrap();
        let hb = compute_content_hash(&b).unwrap();
        let hc = compute_content_hash(&c).unwrap();

        assert!(ha.starts_with("b3:"));
        assert_eq!(ha, hb, "object key order must not affect hash");
        assert_ne!(ha, hc, "array order must affect hash");
    }
}
