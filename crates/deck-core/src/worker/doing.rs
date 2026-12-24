//! Was ein Arbeiter gerade tut, in ein paar Wörtern: Werkzeug und Dateiname, nie Befehle,
//! Suchtexte oder anderer Verlaufstext (die Zustandsdatei bleibt lange liegen).

use serde_json::Value;

use crate::field::text;

/// Aus einer `assistant`-Zeile; die eines Unteragenten zählt nicht. `None` = kein Werkzeug darin.
pub fn doing(line: &Value) -> Option<String> {
    if text(line.get("parent_tool_use_id")).is_some() {
        return None;
    }
    let content = line.get("message")?.get("content")?.as_array()?;
    let call = content.iter().rev().find(|c| text(c.get("type")) == Some("tool_use"))?;
    Some(phrase(text(call.get("name"))?, call.get("input").unwrap_or(&Value::Null)))
}

fn phrase(tool: &str, input: &Value) -> String {
    let file = || {
        let path = text(input.get("file_path")).or_else(|| text(input.get("notebook_path")))?;
        path.rsplit(['/', '\\']).next().filter(|n| !n.is_empty())
    };
    let with_file = |verb: &str| file().map_or_else(|| format!("{verb} eine Datei"), |f| format!("{verb} {f}"));
    match tool {
        "Read" => with_file("liest"),
        "Edit" | "Write" | "NotebookEdit" => with_file("schreibt"),
        "Grep" | "Glob" => "sucht im Code".into(),
        "Bash" | "PowerShell" => "führt einen Befehl aus".into(),
        "Agent" | "Task" => "startet einen Subagent".into(),
        "WebSearch" | "WebFetch" => "sucht im Web".into(),
        other => format!("nutzt {}", other.rsplit("__").next().unwrap_or(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(tool: &str, input: Value) -> Value {
        json!({"type": "assistant", "parent_tool_use_id": null, "message": {"content": [{"type": "text", "text": "geheim"}, {"type": "tool_use", "name": tool, "input": input}]}})
    }

    #[test]
    fn a_file_tool_names_the_file_without_its_folder() {
        assert_eq!(doing(&line("Edit", json!({"file_path": r"C:\geheim\audio.rs"}))).as_deref(), Some("schreibt audio.rs"));
        assert_eq!(doing(&line("Read", json!({"file_path": "/a/b/lib.rs"}))).as_deref(), Some("liest lib.rs"));
    }

    #[test]
    fn a_command_or_search_never_shows_its_text() {
        for (tool, input) in [("Bash", json!({"command": "geheim", "description": "geheim"})), ("Grep", json!({"pattern": "geheim"})), ("WebSearch", json!({"query": "geheim"}))] {
            assert!(!doing(&line(tool, input)).unwrap().contains("geheim"), "{tool}");
        }
        assert_eq!(doing(&line("mcp__jira__getIssue", json!({}))).as_deref(), Some("nutzt getIssue"));
    }

    #[test]
    fn text_alone_and_the_work_of_a_subagent_say_nothing() {
        assert_eq!(doing(&json!({"message": {"content": [{"type": "text", "text": "hallo"}]}})), None);
        let mut sub = line("Read", json!({"file_path": "x.rs"}));
        sub["parent_tool_use_id"] = json!("toolu_1");
        assert_eq!(doing(&sub), None);
    }
}
