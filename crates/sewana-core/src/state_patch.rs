//! Applying `STATE_DELTA` / `ACTIVITY_DELTA` JSON Patches (RFC 6902).

use serde_json::Value;

/// Why a patch could not be applied. The target is left unchanged.
#[derive(Debug, thiserror::Error)]
pub enum PatchError {
    #[error("malformed JSON Patch: {0}")]
    Malformed(#[from] serde_json::Error),
    #[error("JSON Patch failed: {0}")]
    Apply(#[from] json_patch::PatchError),
}

/// Apply `operations` to `target` atomically: on error `target` is untouched.
pub fn apply_patch(target: &mut Value, operations: &[Value]) -> Result<(), PatchError> {
    let patch: json_patch::Patch = serde_json::from_value(Value::Array(operations.to_vec()))?;
    // json_patch::patch already rolls back on failure; work on a copy anyway so a
    // panic-free partial state is impossible whatever the crate version does.
    let mut next = target.clone();
    json_patch::patch(&mut next, &patch)?;
    *target = next;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn applies_add_replace_remove() {
        let mut state = json!({"items": ["eggs"], "count": 1});
        apply_patch(
            &mut state,
            &[
                json!({"op": "add", "path": "/items/-", "value": "milk"}),
                json!({"op": "replace", "path": "/count", "value": 2}),
                json!({"op": "remove", "path": "/items/0"}),
            ],
        )
        .expect("valid patch");
        assert_eq!(state, json!({"items": ["milk"], "count": 2}));
    }

    #[test]
    fn failed_patch_leaves_state_untouched() {
        let mut state = json!({"a": 1});
        let err = apply_patch(
            &mut state,
            &[
                json!({"op": "replace", "path": "/a", "value": 2}),
                json!({"op": "remove", "path": "/missing"}),
            ],
        );
        assert!(err.is_err());
        assert_eq!(state, json!({"a": 1}));
    }

    #[test]
    fn malformed_patch_is_an_error() {
        let mut state = json!({});
        assert!(matches!(
            apply_patch(&mut state, &[json!({"op": "explode"})]),
            Err(PatchError::Malformed(_))
        ));
    }
}
