//! Small helpers for showing text and data as markdown.

use serde_json::Value;

/// A fenced code block; the fence grows past any backticks inside `code`.
pub fn fenced(lang: &str, code: &str) -> String {
    let mut fence = "```".to_string();
    while code.contains(&fence) {
        fence.push('`');
    }
    format!("{fence}{lang}\n{}\n{fence}", code.trim_end_matches('\n'))
}

pub fn json_block(value: &Value) -> String {
    fenced("json", &serde_json::to_string_pretty(value).unwrap_or_default())
}

/// Language hint for a file path, for code highlighting.
pub fn lang_for_path(path: &str) -> &'static str {
    let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "rs" => "rust",
        "py" => "python",
        "js" | "mjs" | "cjs" => "javascript",
        "ts" | "tsx" => "typescript",
        "json" => "json",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "md" | "markdown" => "markdown",
        "sh" | "bash" => "bash",
        "html" => "html",
        "css" => "css",
        "go" => "go",
        "sql" => "sql",
        _ => "",
    }
}

/// Argument names that best describe a call, most telling first.
const SUMMARY_KEYS: &[&str] =
    &["description", "file_path", "path", "query", "url", "command", "city", "item", "name", "title", "text"];

/// A one-line summary of tool arguments for a card header.
pub fn args_summary(args: &Value, max: usize) -> String {
    let text = match args {
        Value::Object(map) if map.is_empty() => String::new(),
        Value::Object(map) => {
            let named = SUMMARY_KEYS.iter().find_map(|k| map.get(*k).and_then(Value::as_str));
            let only = (map.len() == 1).then(|| map.values().next()).flatten();
            match (named, only) {
                (Some(s), _) => s.to_string(),
                (None, Some(Value::String(s))) => s.clone(),
                (None, Some(Value::Array(items))) => {
                    format!("{} item{}", items.len(), if items.len() == 1 { "" } else { "s" })
                }
                (None, Some(other)) => other.to_string(),
                (None, None) => match map.values().find_map(Value::as_str) {
                    Some(s) => s.to_string(),
                    None => Value::Object(map.clone()).to_string(),
                },
            }
        }
        other => other.to_string(),
    };
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or_default().trim();
    if line.chars().count() > max {
        let cut: String = line.chars().take(max.saturating_sub(1)).collect();
        format!("{cut}…")
    } else {
        line.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fences_grow_past_backticks() {
        assert_eq!(fenced("", "a ``` b"), "````\na ``` b\n````");
    }

    #[test]
    fn summaries_are_short() {
        assert_eq!(args_summary(&json!({"city": "Bangkok"}), 40), "Bangkok");
        assert_eq!(args_summary(&json!({"a": 1, "b": 2}), 7), "{\"a\":1…");
        assert_eq!(args_summary(&json!({"file_path": "/notes.md", "content": "x"}), 40), "/notes.md");
        assert_eq!(args_summary(&json!({"todos": [1, 2]}), 40), "2 items");
        assert_eq!(
            args_summary(&json!({"description": "Find facts", "subagent_type": "g"}), 40),
            "Find facts"
        );
        assert_eq!(args_summary(&json!({}), 10), "");
        assert_eq!(lang_for_path("/src/main.RS"), "rust");
    }
}
