//! Copilot's `events.jsonl`, read into chat pieces.
//!
//! One typed event per line, `{"type": "user.message", "data": {...}}`. The CLI
//! ships the schema of its session events, and the fields read here are the
//! ones it names for the events a chat draws.

use serde::Deserialize;

use crate::chat_transcript::{
    ChatPiece, ChatUsage, LineRead, SkipKind, ToolKind, TranscriptReader, label_from_first_line,
};
use crate::claude_log::{Lenient, Object, parse_object};

/// Reads a Copilot session's event log.
pub struct CopilotTranscriptReader;

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type", default)]
    kind: Lenient<String>,
    #[serde(default)]
    data: Object<Data>,
}

/// Every field any event kind uses; one that is the wrong shape for its kind
/// is simply absent.
#[derive(Default, Deserialize)]
struct Data {
    /// What the person typed. `transformedContent` is the prompt after the CLI
    /// wrapped it in context, and is not read.
    #[serde(default)]
    content: Lenient<String>,
    #[serde(rename = "toolCallId", default)]
    tool_call_id: Lenient<String>,
    #[serde(rename = "toolName", default)]
    tool_name: Lenient<String>,
    #[serde(default)]
    arguments: Object<Arguments>,
    #[serde(default)]
    success: Lenient<bool>,
    /// Set on every event a subagent produces inside a parent's tool call.
    #[serde(rename = "parentToolCallId", default)]
    parent_tool_call_id: Lenient<String>,
    #[serde(rename = "newModel", default)]
    new_model: Lenient<String>,
    #[serde(default)]
    model: Lenient<String>,
    #[serde(rename = "inputTokens", default)]
    input_tokens: Lenient<u64>,
}

#[derive(Default, Deserialize)]
struct Arguments {
    #[serde(default)]
    command: Lenient<String>,
    #[serde(default)]
    path: Lenient<String>,
    #[serde(default)]
    pattern: Lenient<String>,
    #[serde(default)]
    url: Lenient<String>,
    #[serde(default)]
    query: Lenient<String>,
    #[serde(default)]
    description: Lenient<String>,
}

impl TranscriptReader for CopilotTranscriptReader {
    fn read_line(&self, line: &str) -> LineRead {
        let Some(event) = parse_object::<Event>(line.trim()) else {
            return LineRead::Skipped {
                kind: SkipKind::Unreadable,
            };
        };
        let kind = event.kind.0.as_deref();
        if kind.is_some_and(is_bookkeeping) {
            return LineRead::Pieces(Vec::new());
        }
        let data = event.data.0.unwrap_or_default();
        // A subagent's own conversation is its business; the parent reports it
        // through the tool call that started it.
        if data.parent_tool_call_id.0.is_some() {
            return LineRead::Pieces(Vec::new());
        }
        let pieces = match kind {
            Some("user.message") => text_of(&data).map(ChatPiece::Prompt).into_iter().collect(),
            Some("assistant.message") => text_of(&data).map(ChatPiece::Text).into_iter().collect(),
            Some("tool.execution_start") => tool_call(&data).into_iter().collect(),
            Some("tool.execution_complete") => data
                .tool_call_id
                .0
                .map(|id| ChatPiece::ToolResult {
                    id,
                    failed: data.success.0 == Some(false),
                })
                .into_iter()
                .collect(),
            Some("abort") => vec![ChatPiece::Interrupted],
            Some("assistant.usage") => data
                .input_tokens
                .0
                .map(|tokens| {
                    ChatPiece::Usage(ChatUsage {
                        model: data.model.0.clone(),
                        context_tokens: Some(tokens),
                    })
                })
                .into_iter()
                .collect(),
            Some("session.model_change") => data
                .new_model
                .0
                .map(|model| {
                    ChatPiece::Usage(ChatUsage {
                        model: Some(model),
                        context_tokens: None,
                    })
                })
                .into_iter()
                .collect(),
            Some("session.compaction_complete") if data.success.0 != Some(false) => {
                vec![ChatPiece::Compacted]
            }
            Some("session.compaction_complete") => Vec::new(),
            other => {
                return LineRead::Skipped {
                    kind: SkipKind::unknown_type(other),
                };
            }
        };
        LineRead::Pieces(pieces)
    }
}

/// Event families the chat draws nothing for: the session's own housekeeping,
/// streaming fragments of what a whole event says later, dialogs the terminal
/// shows. The few of these that a chat reads are matched before this is asked.
fn is_bookkeeping(kind: &str) -> bool {
    const FAMILIES: [&str; 13] = [
        "session.",
        "assistant.turn_",
        "assistant.message_delta",
        "assistant.reasoning",
        "assistant.streaming_delta",
        "assistant.intent",
        "permission.",
        "hook.",
        "mcp.",
        "subagent.",
        "tool.execution_p",
        "user_input.",
        "system.",
    ];
    let handled = matches!(kind, "session.model_change" | "session.compaction_complete");
    !handled && FAMILIES.iter().any(|family| kind.starts_with(family))
}

fn text_of(data: &Data) -> Option<String> {
    data.content
        .0
        .clone()
        .filter(|text| !text.trim().is_empty())
}

fn tool_call(data: &Data) -> Option<ChatPiece> {
    let name = data.tool_name.0.as_deref().unwrap_or_default();
    // The CLI tells the model what it is about to do through this tool; it is
    // chatter, not work.
    if name == "report_intent" {
        return None;
    }
    let tool = match name {
        "bash" | "read_bash" | "write_bash" | "stop_bash" | "shell" | "powershell" => {
            ToolKind::Shell
        }
        "view" | "read" => ToolKind::Read,
        "create" | "edit" | "str_replace_editor" | "apply_patch" | "write" => ToolKind::Edit,
        "grep" | "glob" | "search" | "find" => ToolKind::Search,
        "web_fetch" | "web_search" => ToolKind::Web,
        "task" | "agent" => ToolKind::Subagent,
        _ => ToolKind::Other,
    };
    fn field(text: &Lenient<String>) -> Option<&str> {
        text.0.as_deref().filter(|text| !text.trim().is_empty())
    }
    let subject = data.arguments.0.as_ref().and_then(|arguments| match tool {
        ToolKind::Shell => field(&arguments.command).or(field(&arguments.description)),
        ToolKind::Read | ToolKind::Edit => field(&arguments.path),
        ToolKind::Search => field(&arguments.pattern).or(field(&arguments.path)),
        ToolKind::Web => field(&arguments.url).or(field(&arguments.query)),
        ToolKind::Subagent | ToolKind::Other => field(&arguments.description),
    });
    Some(ChatPiece::ToolCall {
        id: data.tool_call_id.0.clone(),
        tool,
        label: label_from_first_line(subject.unwrap_or(name)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::COPILOT_CHAT_TRANSCRIPT;

    fn read(line: &str) -> LineRead {
        CopilotTranscriptReader.read_line(line)
    }

    #[test]
    fn the_fixture_reads_into_the_conversation_it_holds() {
        let mut all = Vec::new();
        let mut skipped = Vec::new();
        for line in COPILOT_CHAT_TRANSCRIPT.lines() {
            match read(line) {
                LineRead::Pieces(pieces) => all.extend(pieces),
                LineRead::Skipped { kind } => skipped.push(kind),
            }
        }
        let call = |id: &str, tool, label: &str| ChatPiece::ToolCall {
            id: Some(id.to_string()),
            tool,
            label: label.to_string(),
        };
        let result = |id: &str, failed| ChatPiece::ToolResult {
            id: id.to_string(),
            failed,
        };
        assert_eq!(
            all,
            vec![
                ChatPiece::Usage(ChatUsage {
                    model: Some("gpt-test-1".into()),
                    context_tokens: None
                }),
                ChatPiece::Prompt("List the files in the project.".into()),
                ChatPiece::Text("I'll look.".into()),
                result("tc_ri", false),
                call("tc_1", ToolKind::Shell, "ls -la"),
                result("tc_1", false),
                ChatPiece::Usage(ChatUsage {
                    model: Some("gpt-test-1".into()),
                    context_tokens: Some(900)
                }),
                ChatPiece::Text("There are **two** files: `a.txt` and `b.txt`.".into()),
                ChatPiece::Prompt("Open b.txt.\nThen stop.".into()),
                call("tc_2", ToolKind::Read, "/work/project/b.txt"),
                result("tc_2", false),
                call("tc_3", ToolKind::Shell, "false"),
                result("tc_3", true),
                call("tc_4", ToolKind::Search, "TODO"),
                call("tc_5", ToolKind::Other, "github-search"),
                ChatPiece::Interrupted,
                ChatPiece::Compacted,
            ]
        );
        let kinds: Vec<&str> = skipped.iter().map(SkipKind::label).collect();
        assert_eq!(kinds, vec!["unreadable", "unknown", "future.event"]);
    }

    #[test]
    fn a_subagents_own_events_are_left_to_the_tool_call_that_started_it() {
        for line in [
            r#"{"type":"assistant.message","data":{"messageId":"m","content":"inner thought","parentToolCallId":"tc_9"}}"#,
            r#"{"type":"tool.execution_start","data":{"toolCallId":"tc_10","toolName":"bash","arguments":{"command":"ls"},"parentToolCallId":"tc_9"}}"#,
            r#"{"type":"assistant.usage","data":{"model":"m","inputTokens":5,"parentToolCallId":"tc_9"}}"#,
        ] {
            assert_eq!(read(line), LineRead::Pieces(Vec::new()), "{line}");
        }
    }

    #[test]
    fn the_prompt_is_what_was_typed_and_not_what_the_cli_made_of_it() {
        let line = r#"{"type":"user.message","data":{"content":"real question","transformedContent":"<reminder>injected</reminder>\n\nreal question"}}"#;
        assert_eq!(
            read(line),
            LineRead::Pieces(vec![ChatPiece::Prompt("real question".into())])
        );
    }

    #[test]
    fn a_reply_that_only_calls_tools_adds_no_empty_text() {
        let line = r#"{"type":"assistant.message","data":{"messageId":"m","content":"","toolRequests":[{"toolCallId":"tc_1","name":"bash"}]}}"#;
        assert_eq!(read(line), LineRead::Pieces(Vec::new()));
    }

    #[test]
    fn events_that_are_not_understood_are_skipped_without_content() {
        assert_eq!(
            read("{oops"),
            LineRead::Skipped {
                kind: SkipKind::Unreadable
            }
        );
        assert_eq!(
            read(r#"{"type":"my password is hunter2","data":{}}"#),
            LineRead::Skipped {
                kind: SkipKind::unknown_type(None)
            }
        );
        // A payload of the wrong shape costs the event, never the reader.
        assert_eq!(
            read(r#"{"type":"user.message","data":"oops"}"#),
            LineRead::Pieces(Vec::new())
        );
        assert_eq!(
            read(r#"{"type":"user.message","data":{"content":7}}"#),
            LineRead::Pieces(Vec::new())
        );
    }
}
