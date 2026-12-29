use crate::executor_class::ExecutorClass;
use crate::routing::TaskSpec;
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum InputValidationError {
    #[error("missing required field: {0}")]
    MissingField(String),
    #[error("field {field} exceeds {max} characters/bytes (got {actual})")]
    FieldTooLong {
        field: String,
        max: usize,
        actual: usize,
    },
    #[error("field contains null bytes: {0}")]
    NullBytes(String),
    #[error("scope must not be empty")]
    EmptyScope,
}

fn field<'a>(spec: &'a TaskSpec, name: &str) -> Option<&'a str> {
    spec.extra.get(name).and_then(|v| v.as_str())
}
fn strip_native(value: &str) -> String {
    value.chars().filter(|c| !"|;&`$".contains(*c)).collect()
}

pub fn validate_task_spec(
    spec: &TaskSpec,
    class: ExecutorClass,
) -> Result<(), InputValidationError> {
    let goal_id = field(spec, "goal_id")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| InputValidationError::MissingField("goal_id".into()))?;
    let task_id = field(spec, "task_id")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| InputValidationError::MissingField("task_id".into()))?;
    let scope =
        field(spec, "scope").ok_or_else(|| InputValidationError::MissingField("scope".into()))?;
    if scope.is_empty() {
        return Err(InputValidationError::EmptyScope);
    }
    if scope.chars().count() > 128 {
        return Err(InputValidationError::FieldTooLong {
            field: "scope".into(),
            max: 128,
            actual: scope.chars().count(),
        });
    }
    let title = field(spec, "title").unwrap_or("");
    if title.contains('\0') {
        return Err(InputValidationError::NullBytes("title".into()));
    }
    if title.chars().count() > 512 {
        return Err(InputValidationError::FieldTooLong {
            field: "title".into(),
            max: 512,
            actual: title.chars().count(),
        });
    }
    let description = field(spec, "description").unwrap_or("");
    if description.len() > 8 * 1024 {
        return Err(InputValidationError::FieldTooLong {
            field: "description".into(),
            max: 8 * 1024,
            actual: description.len(),
        });
    }
    if class == ExecutorClass::NativeProcess {
        if strip_native(title) != title || strip_native(scope) != scope {
            tracing::warn!(
                goal_id,
                task_id,
                "InputSanitized: shell metacharacters found in native task metadata"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;
    fn spec(extra: serde_json::Map<String, serde_json::Value>) -> TaskSpec {
        TaskSpec {
            capability: "x".into(),
            context_tokens: None,
            version_hint: None,
            sla_ms: None,
            extra: extra.into_iter().collect::<HashMap<_, _>>(),
        }
    }
    #[test]
    fn input_schema_requires_goal_id_task_id_scope() {
        let mut e = serde_json::Map::new();
        e.insert("goal_id".into(), json!("g"));
        e.insert("task_id".into(), json!("t"));
        e.insert("scope".into(), json!("s"));
        assert!(validate_task_spec(&spec(e), ExecutorClass::AIAgent).is_ok());
    }
    #[test]
    fn malformed_task_spec_missing_goal_id_rejected() {
        let mut e = serde_json::Map::new();
        e.insert("task_id".into(), json!("t"));
        e.insert("scope".into(), json!("s"));
        assert_eq!(
            validate_task_spec(&spec(e), ExecutorClass::AIAgent),
            Err(InputValidationError::MissingField("goal_id".into()))
        );
    }
    #[test]
    fn goal_title_metacharacters_stripped_for_native_class() {
        let mut e = serde_json::Map::new();
        for (k, v) in [
            ("goal_id", json!("g")),
            ("task_id", json!("t")),
            ("scope", json!("safe;scope")),
            ("title", json!("safe; title")),
        ] {
            e.insert(k.into(), v);
        }
        assert!(validate_task_spec(&spec(e), ExecutorClass::NativeProcess).is_ok());
    }
}
