//! Claude Code's transcript, read into chat pieces.
//!
//! The same line types and the same decisions as the scan in `claude_log`: what
//! counts as the user speaking, which assistant lines no model wrote, and which
//! lines belong to a subagent rather than to this conversation.

use std::time::Duration;

use crate::chat_transcript::{
    ChatPiece, ChatUsage, LineRead, SkipKind, ToolKind, TranscriptReader, label_from_first_line,
};
use crate::claude_log::{
    Content, INTERRUPT_MARKER, Lenient, Line, ToolInput, blocks_of, parse_object,
    spoken_by_the_user,
};

/// Reads Claude Code's JSONL transcript.
pub struct ClaudeTranscriptReader;

impl TranscriptReader for ClaudeTranscriptReader {
    fn read_line(&self, line: &str) -> LineRead {
        let Some(parsed) = parse_object::<Line>(line.trim()) else {
            return LineRead::Skipped {
                kind: SkipKind::Unreadable,
            };
        };
        match parsed.kind.0.as_deref() {
            Some("user") => LineRead::Pieces(user_pieces(&parsed)),
            Some("assistant") => LineRead::Pieces(assistant_pieces(&parsed)),
            Some("system") => LineRead::Pieces(system_pieces(&parsed)),
            other => LineRead::Skipped {
                kind: SkipKind::unknown_type(other),
            },
        }
    }
}

fn flagged(flag: &Lenient<bool>) -> bool {
    flag.0.unwrap_or(false)
}

fn user_pieces(line: &Line) -> Vec<ChatPiece> {
    // A subagent's own conversation is its business; the parent reports it
    // through the tool call that started it.
    if flagged(&line.is_sidechain) {
        return Vec::new();
    }
    let content = line
        .message
        .0
        .as_ref()
        .and_then(|message| message.content.0.as_ref());

    let results: Vec<ChatPiece> = blocks_of(content)
        .filter(|block| block.kind.0.as_deref() == Some("tool_result"))
        .filter_map(|block| {
            Some(ChatPiece::ToolResult {
                id: block.tool_use_id.0.clone()?,
                failed: flagged(&block.is_error),
            })
        })
        .collect();
    // A line carrying results is the CLI reporting back, never the user
    // speaking, whatever text rides along with it.
    if !results.is_empty()
        || blocks_of(content).any(|block| block.kind.0.as_deref() == Some("tool_result"))
    {
        return results;
    }
    // A compaction summary is the CLI restating history; the boundary line
    // before it is what the chat shows.
    if flagged(&line.is_compact_summary) {
        return Vec::new();
    }

    let text = match content {
        Some(Content::Text(text)) => text.clone(),
        Some(Content::Blocks(_)) => blocks_of(content)
            .filter(|block| block.kind.0.as_deref() == Some("text"))
            .filter_map(|block| block.text.0.as_deref())
            .collect::<Vec<_>>()
            .join("\n"),
        None => return Vec::new(),
    };
    if text.trim_start().starts_with(INTERRUPT_MARKER) {
        return vec![ChatPiece::Interrupted];
    }
    match spoken_by_the_user(text, line.is_meta.0) {
        Some(text) if !text.trim().is_empty() => vec![ChatPiece::Prompt(text)],
        _ => Vec::new(),
    }
}

fn assistant_pieces(line: &Line) -> Vec<ChatPiece> {
    if flagged(&line.is_sidechain) {
        return Vec::new();
    }
    let Some(message) = line.message.0.as_ref() else {
        return Vec::new();
    };
    let model = message.model.0.as_deref();
    // On resume the CLI writes a stand-in reply that no model produced. A
    // failed request is written the same way and is worth showing.
    if model == Some("<synthetic>") && !flagged(&line.is_api_error_message) {
        return Vec::new();
    }

    let content = message.content.0.as_ref();
    let mut pieces = Vec::new();
    if let Some(Content::Text(text)) = content
        && !text.trim().is_empty()
    {
        pieces.push(ChatPiece::Text(text.clone()));
    }
    for block in blocks_of(content) {
        match block.kind.0.as_deref() {
            Some("text") => {
                if let Some(text) = block.text.0.as_ref().filter(|text| !text.trim().is_empty()) {
                    pieces.push(ChatPiece::Text(text.clone()));
                }
            }
            Some("tool_use") => {
                let name = block.name.0.as_deref();
                let tool = tool_kind(name);
                pieces.push(ChatPiece::ToolCall {
                    id: block.id.0.clone(),
                    tool,
                    label: tool_label(tool, name, block.input.0.as_ref()),
                });
            }
            _ => {}
        }
    }
    // A failed request's stand-in reply carries all-zero usage that no model
    // reported, and would blank the model and the context size.
    if let Some(usage) = message.usage.0.as_ref()
        && model != Some("<synthetic>")
    {
        let parts = [
            usage.input_tokens.0,
            usage.cache_creation_input_tokens.0,
            usage.cache_read_input_tokens.0,
        ];
        let context_tokens = parts.iter().any(Option::is_some).then(|| {
            parts
                .iter()
                .flatten()
                .copied()
                .fold(0u64, u64::saturating_add)
        });
        pieces.push(ChatPiece::Usage(ChatUsage {
            model: model.map(str::to_owned),
            context_tokens,
        }));
    }
    pieces
}

fn system_pieces(line: &Line) -> Vec<ChatPiece> {
    if flagged(&line.is_sidechain) {
        return Vec::new();
    }
    match line.subtype.0.as_deref() {
        Some("turn_duration") => line
            .duration_ms
            .0
            .map(|millis| vec![ChatPiece::TurnDuration(Duration::from_millis(millis))])
            .unwrap_or_default(),
        Some("away_summary") => line
            .queued
            .0
            .as_ref()
            .filter(|text| !text.trim().is_empty())
            .map(|text| vec![ChatPiece::Recap(text.clone())])
            .unwrap_or_default(),
        Some("compact_boundary") => vec![ChatPiece::Compacted],
        _ => Vec::new(),
    }
}

fn tool_kind(name: Option<&str>) -> ToolKind {
    match name.unwrap_or_default() {
        "Bash" | "BashOutput" | "KillShell" | "KillBash" => ToolKind::Shell,
        "Read" | "NotebookRead" => ToolKind::Read,
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => ToolKind::Edit,
        "Grep" | "Glob" | "LS" => ToolKind::Search,
        "WebFetch" | "WebSearch" => ToolKind::Web,
        "Agent" | "Task" => ToolKind::Subagent,
        _ => ToolKind::Other,
    }
}

/// What a tool call worked on, as one short line. Display only: a path in here
/// came out of the transcript and is never opened or followed.
fn tool_label(tool: ToolKind, name: Option<&str>, input: Option<&ToolInput>) -> String {
    let field = |field: &Lenient<String>| field.0.clone().filter(|text| !text.trim().is_empty());
    let subject = input.and_then(|input| match tool {
        ToolKind::Shell => field(&input.command).or_else(|| field(&input.description)),
        ToolKind::Read | ToolKind::Edit => field(&input.file_path)
            .or_else(|| field(&input.notebook_path))
            .or_else(|| field(&input.path)),
        ToolKind::Search => field(&input.pattern).or_else(|| field(&input.path)),
        ToolKind::Web => field(&input.url).or_else(|| field(&input.query)),
        ToolKind::Subagent | ToolKind::Other => field(&input.description),
    });
    let subject = subject
        .or_else(|| name.map(str::to_owned))
        .unwrap_or_default();
    label_from_first_line(&subject)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat_transcript::{ChatPiece, ChatUsage, SkipKind, ToolKind};
    use std::time::Duration;

    const FIXTURE: &str = include_str!("../test_data/claude_chat_transcript.jsonl");

    fn usage(context_tokens: u64) -> ChatPiece {
        ChatPiece::Usage(ChatUsage {
            model: Some("claude-opus-4-5".to_string()),
            context_tokens: Some(context_tokens),
        })
    }

    fn call(id: &str, tool: ToolKind, label: &str) -> ChatPiece {
        ChatPiece::ToolCall {
            id: Some(id.to_string()),
            tool,
            label: label.to_string(),
        }
    }

    fn result(id: &str, failed: bool) -> ChatPiece {
        ChatPiece::ToolResult {
            id: id.to_string(),
            failed,
        }
    }

    fn pieces(pieces: Vec<ChatPiece>) -> LineRead {
        LineRead::Pieces(pieces)
    }

    fn unknown(name: &str) -> LineRead {
        LineRead::Skipped {
            kind: SkipKind::UnknownType(Some(name.to_string())),
        }
    }

    #[test]
    fn the_fixture_reads_line_by_line_into_chat_pieces() {
        let reader = ClaudeTranscriptReader;
        let read: Vec<LineRead> = FIXTURE.lines().map(|line| reader.read_line(line)).collect();
        let table = "Fixed. The test now passes.\n\n| Test | Result |\n| --- | --- |\n| widget_renders | ok |\n\nSee [the issue](https://example.com/issues/1).";
        let expected = vec![
            unknown("permission-mode"),
            pieces(vec![ChatPiece::Prompt(
                "Find the failing test and fix it".to_string(),
            )]),
            pieces(vec![usage(19206)]),
            pieces(vec![
                ChatPiece::Text("I'll run the tests first.".to_string()),
                usage(19206),
            ]),
            pieces(vec![
                call("toolu_01", ToolKind::Shell, "cargo test -p widgets"),
                usage(19206),
            ]),
            pieces(vec![result("toolu_01", true)]),
            pieces(vec![
                call(
                    "toolu_02",
                    ToolKind::Read,
                    "/home/someone/project/src/widget.rs",
                ),
                usage(19504),
            ]),
            pieces(vec![
                call("toolu_03", ToolKind::Search, "fn render_widget"),
                usage(19504),
            ]),
            pieces(vec![result("toolu_02", false)]),
            pieces(vec![result("toolu_03", false)]),
            pieces(vec![]),
            pieces(vec![
                call(
                    "toolu_04",
                    ToolKind::Edit,
                    "/home/someone/project/src/widget.rs",
                ),
                usage(19603),
            ]),
            pieces(vec![result("toolu_04", false)]),
            pieces(vec![ChatPiece::Text(table.to_string()), usage(19652)]),
            pieces(vec![ChatPiece::TurnDuration(Duration::from_secs(56))]),
            pieces(vec![]),
            unknown("file-history-snapshot"),
            pieces(vec![]),
            pieces(vec![]),
            pieces(vec![ChatPiece::Prompt(
                "Now write a short summary\nwith two lines".to_string(),
            )]),
            pieces(vec![ChatPiece::Interrupted]),
            pieces(vec![]),
            pieces(vec![ChatPiece::Recap(
                "The failing widget test was fixed and passes.".to_string(),
            )]),
            pieces(vec![ChatPiece::Compacted]),
            pieces(vec![]),
            unknown("attachment"),
            LineRead::Skipped {
                kind: SkipKind::Unreadable,
            },
            pieces(vec![ChatPiece::Text("Ready.".to_string()), usage(4001)]),
        ];
        assert_eq!(read.len(), expected.len(), "one reading per line");
        for (index, (read, expected)) in read.iter().zip(&expected).enumerate() {
            assert_eq!(read, expected, "line {}", index + 1);
        }
    }

    /// The format belongs to another program: whatever a line holds, reading it
    /// answers rather than panics.
    #[test]
    fn malformed_lines_are_skipped_rather_than_read() {
        let reader = ClaudeTranscriptReader;
        for line in [
            "",
            "{",
            "[1, 2, 3]",
            "null",
            r#"{"type":"user","message":"not an object"}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","input":[1,2]}]}}"#,
            r#"{"type":"user","message":{"content":[{"type":"tool_result"}]}}"#,
            r#"{"type":"system","subtype":"turn_duration","durationMs":"soon"}"#,
            "\u{0}\u{1}\u{2}",
        ] {
            let read = reader.read_line(line);
            assert!(
                matches!(read, LineRead::Skipped { .. } | LineRead::Pieces(_)),
                "{line:?}"
            );
        }
        assert_eq!(
            reader.read_line("{"),
            LineRead::Skipped {
                kind: SkipKind::Unreadable
            }
        );
        assert_eq!(
            reader.read_line(r#"{"type":"user","message":{"content":[{"type":"tool_result"}]}}"#),
            LineRead::Pieces(Vec::new()),
            "a result naming no call has nothing to attach to"
        );
    }

    /// A request that failed is shown, but the CLI writes it with a made-up
    /// model and all-zero usage, which say nothing about the session.
    #[test]
    fn a_failed_request_shows_its_error_and_leaves_the_usage_alone() {
        let line = r#"{"type":"assistant","isApiErrorMessage":true,"message":{"model":"<synthetic>","role":"assistant","content":[{"type":"text","text":"API Error: 529 Overloaded"}],"usage":{"input_tokens":0,"output_tokens":0,"cache_creation_input_tokens":0,"cache_read_input_tokens":0}}}"#;
        assert_eq!(
            ClaudeTranscriptReader.read_line(line),
            LineRead::Pieces(vec![ChatPiece::Text(
                "API Error: 529 Overloaded".to_string()
            )])
        );
    }

    /// The counts come from a file another program writes; a sum past what
    /// fits is held at the most there can be rather than overflowing.
    #[test]
    fn context_tokens_past_the_largest_count_saturate() {
        let line = format!(
            r#"{{"type":"assistant","message":{{"model":"claude-opus-4-5","content":[],"usage":{{"input_tokens":{},"cache_creation_input_tokens":1}}}}}}"#,
            u64::MAX
        );
        assert_eq!(
            ClaudeTranscriptReader.read_line(&line),
            LineRead::Pieces(vec![ChatPiece::Usage(ChatUsage {
                model: Some("claude-opus-4-5".to_string()),
                context_tokens: Some(u64::MAX),
            })])
        );
    }

    /// A label is drawn on one line, so a long multi-line command is cut.
    #[test]
    fn a_tool_label_is_one_short_line() {
        let reader = ClaudeTranscriptReader;
        let command = format!("echo {}\nsecond line", "x".repeat(500));
        let line = serde_json::json!({
            "type": "assistant",
            "message": {
                "model": "claude-opus-4-5",
                "content": [{"type": "tool_use", "id": "toolu_x", "name": "Bash", "input": {"command": command}}],
                "stop_reason": "tool_use"
            }
        })
        .to_string();
        let LineRead::Pieces(pieces) = reader.read_line(&line) else {
            panic!("a tool call is read");
        };
        let Some(ChatPiece::ToolCall { label, .. }) = pieces.first() else {
            panic!("the first piece is the call");
        };
        assert!(!label.contains('\n'));
        assert!(label.chars().count() <= 121, "{}", label.chars().count());
        assert!(label.ends_with('…'));
    }
}
