//! Codex's rollout transcript, read into chat pieces.
//!
//! A rollout is JSONL: every line is `{"type": ..., "payload": {...}}`. The
//! conversation is the `response_item` lines; `event_msg` lines repeat much of
//! it for the CLI's own UI and are read only for what the items lack (how long
//! a turn took, that the user stopped it, how full the context is).

use std::time::Duration;

use serde::Deserialize;
use serde_json::value::RawValue;

use crate::chat_transcript::{
    ChatPiece, ChatUsage, LineRead, SkipKind, ToolKind, TranscriptReader, label_from_first_line,
};
use crate::claude_log::{Lenient, Object, parse_object};

/// Reads a Codex rollout.
pub struct CodexTranscriptReader;

/// The payload stays raw until the line's kind is known, so a kind that is only
/// bookkeeping never has its payload read at all.
#[derive(Deserialize)]
struct Record<'a> {
    #[serde(rename = "type", default)]
    kind: Lenient<String>,
    #[serde(default, borrow)]
    payload: Option<&'a RawValue>,
}

/// Every field any payload kind uses. Which ones are filled depends on the
/// kind, and a field that is the wrong shape for its kind is simply absent.
#[derive(Default, Deserialize)]
struct Payload<'a> {
    #[serde(rename = "type", default)]
    kind: Lenient<String>,
    #[serde(default)]
    role: Lenient<String>,
    #[serde(default)]
    content: Lenient<Vec<Lenient<Part>>>,
    #[serde(default)]
    name: Lenient<String>,
    #[serde(default)]
    call_id: Lenient<String>,
    #[serde(default)]
    id: Lenient<String>,
    /// A custom tool's input is source text; a function call's `arguments` is
    /// a JSON document held in a string.
    #[serde(default)]
    input: Lenient<String>,
    #[serde(default)]
    arguments: Lenient<String>,
    #[serde(default)]
    action: Object<Action>,
    /// A string, a list of parts or an object, and as large as a file; only
    /// looked into for an exit code.
    #[serde(default, borrow)]
    output: Option<&'a RawValue>,
    #[serde(default)]
    duration_ms: Lenient<u64>,
    #[serde(default)]
    model: Lenient<String>,
    #[serde(default)]
    info: Object<TokenInfo>,
}

#[derive(Deserialize)]
struct Part {
    #[serde(rename = "type", default)]
    kind: Lenient<String>,
    #[serde(default)]
    text: Lenient<String>,
}

#[derive(Default, Deserialize)]
struct Action {
    #[serde(default)]
    command: Lenient<Vec<String>>,
    #[serde(default)]
    query: Lenient<String>,
}

#[derive(Deserialize)]
struct TokenInfo {
    #[serde(default)]
    last_token_usage: Object<TokenCounts>,
}

#[derive(Deserialize)]
struct TokenCounts {
    #[serde(default)]
    input_tokens: Lenient<u64>,
}

impl TranscriptReader for CodexTranscriptReader {
    fn read_line(&self, line: &str) -> LineRead {
        let Some(record) = parse_object::<Record>(line.trim()) else {
            return LineRead::Skipped {
                kind: SkipKind::Unreadable,
            };
        };
        let kind = record.kind.0.as_deref();
        let bookkeeping = matches!(
            kind,
            Some("session_meta" | "world_state" | "token_usage_record")
        );
        if bookkeeping {
            return LineRead::Pieces(Vec::new());
        }
        let Some(payload) = record
            .payload
            .and_then(|raw| parse_object::<Payload>(raw.get()))
        else {
            return LineRead::Skipped {
                kind: SkipKind::unknown_type(kind),
            };
        };
        match kind {
            Some("response_item") => response_item(&payload),
            Some("event_msg") => event_message(&payload),
            Some("turn_context") => LineRead::Pieces(
                payload
                    .model
                    .0
                    .map(|model| {
                        vec![ChatPiece::Usage(ChatUsage {
                            model: Some(model),
                            context_tokens: None,
                        })]
                    })
                    .unwrap_or_default(),
            ),
            Some("compacted") => LineRead::Pieces(vec![ChatPiece::Compacted]),
            other => LineRead::Skipped {
                kind: SkipKind::unknown_type(other),
            },
        }
    }
}

fn response_item(payload: &Payload<'_>) -> LineRead {
    let pieces = match payload.kind.0.as_deref() {
        Some("message") => message_pieces(payload),
        Some("function_call") => vec![tool_call(
            payload,
            function_tool(payload.name.0.as_deref()),
            function_label(payload),
        )],
        Some("custom_tool_call") => {
            let input = payload.input.0.as_deref().unwrap_or_default();
            let tool = custom_tool(payload.name.0.as_deref(), input);
            vec![tool_call(payload, tool, custom_label(tool, payload, input))]
        }
        Some("local_shell_call") => {
            let command = payload
                .action
                .0
                .as_ref()
                .and_then(|action| action.command.0.as_deref())
                .map(command_text)
                .unwrap_or_default();
            vec![tool_call(
                payload,
                ToolKind::Shell,
                label_from_first_line(&command),
            )]
        }
        Some("web_search_call") => {
            let query = payload
                .action
                .0
                .as_ref()
                .and_then(|action| action.query.0.clone())
                .unwrap_or_default();
            vec![tool_call(
                payload,
                ToolKind::Web,
                label_from_first_line(&query),
            )]
        }
        Some("function_call_output" | "custom_tool_call_output") => payload
            .call_id
            .0
            .clone()
            .map(|id| {
                vec![ChatPiece::ToolResult {
                    id,
                    failed: output_failed(payload.output),
                }]
            })
            .unwrap_or_default(),
        // The model's own reasoning, encrypted or a summary of it: not what
        // the chat shows.
        Some("reasoning" | "compaction") => Vec::new(),
        other => {
            return LineRead::Skipped {
                kind: SkipKind::unknown_type(other),
            };
        }
    };
    LineRead::Pieces(pieces)
}

fn message_pieces(payload: &Payload<'_>) -> Vec<ChatPiece> {
    let parts = payload.content.0.as_deref().unwrap_or_default();
    match payload.role.0.as_deref() {
        Some("user") => {
            let text = parts
                .iter()
                .filter_map(|part| part.0.as_ref())
                .filter(|part| part.kind.0.as_deref() == Some("input_text"))
                .filter_map(|part| part.text.0.as_deref())
                // Attaching an image wraps it in tags that name a path on the
                // user's disk; the chat has nothing to show for them.
                .filter(|text| !text.starts_with("<image ") && !text.starts_with("</image>"))
                .collect::<Vec<_>>()
                .join("\n");
            if text.trim().is_empty() || is_injected_context(&text) {
                Vec::new()
            } else {
                vec![ChatPiece::Prompt(text)]
            }
        }
        Some("assistant") => {
            let text = parts
                .iter()
                .filter_map(|part| part.0.as_ref())
                .filter(|part| part.kind.0.as_deref() == Some("output_text"))
                .filter_map(|part| part.text.0.as_deref())
                .collect::<Vec<_>>()
                .join("\n");
            if text.trim().is_empty() {
                Vec::new()
            } else {
                vec![ChatPiece::Text(text)]
            }
        }
        // `developer` lines are the harness's own instructions.
        _ => Vec::new(),
    }
}

/// Messages the CLI writes as if the user had, to tell the model about the
/// environment: not something the person typed.
fn is_injected_context(text: &str) -> bool {
    let text = text.trim_start();
    const TAGS: [&str; 6] = [
        "<environment_context>",
        "<user_instructions>",
        "<user_shell_command>",
        "<turn_aborted>",
        "<subagent_notification>",
        "# AGENTS.md instructions for ",
    ];
    TAGS.iter().any(|tag| text.starts_with(tag))
        || text.starts_with("The following is the Codex agent history")
}

fn event_message(payload: &Payload<'_>) -> LineRead {
    let pieces = match payload.kind.0.as_deref() {
        Some("task_complete") => payload
            .duration_ms
            .0
            .map(|millis| vec![ChatPiece::TurnDuration(Duration::from_millis(millis))])
            .unwrap_or_default(),
        Some("turn_aborted") => vec![ChatPiece::Interrupted],
        Some("token_count") => payload
            .info
            .0
            .as_ref()
            .and_then(|info| info.last_token_usage.0.as_ref())
            .and_then(|counts| counts.input_tokens.0)
            .map(|tokens| {
                vec![ChatPiece::Usage(ChatUsage {
                    model: None,
                    context_tokens: Some(tokens),
                })]
            })
            .unwrap_or_default(),
        // Repeats of what the response items say, and the CLI's own progress.
        Some(
            "user_message"
            | "agent_message"
            | "agent_reasoning"
            | "item_completed"
            | "task_started"
            | "thread_settings_applied"
            | "context_compacted",
        ) => Vec::new(),
        other => {
            return LineRead::Skipped {
                kind: SkipKind::unknown_type(other),
            };
        }
    };
    LineRead::Pieces(pieces)
}

fn tool_call(payload: &Payload<'_>, tool: ToolKind, label: String) -> ChatPiece {
    ChatPiece::ToolCall {
        id: payload.call_id.0.clone().or_else(|| payload.id.0.clone()),
        tool,
        label,
    }
}

fn function_tool(name: Option<&str>) -> ToolKind {
    match name.unwrap_or_default() {
        "shell" | "container.exec" | "shell_command" | "exec_command" | "write_stdin"
        | "local_shell" => ToolKind::Shell,
        "apply_patch" => ToolKind::Edit,
        "web_search" | "web.run" => ToolKind::Web,
        "view_image" => ToolKind::Read,
        _ => ToolKind::Other,
    }
}

/// Code mode's one tool, `exec`, runs a script that calls the real tools; the
/// script says which.
fn custom_tool(name: Option<&str>, input: &str) -> ToolKind {
    match name.unwrap_or_default() {
        "apply_patch" => ToolKind::Edit,
        "exec" if input.contains("*** Begin Patch") => ToolKind::Edit,
        "exec" if input.contains("exec_command") || input.contains("write_stdin") => {
            ToolKind::Shell
        }
        "exec" if input.contains("tools.web") => ToolKind::Web,
        "exec" if input.contains("tools.view_image") => ToolKind::Read,
        _ => ToolKind::Other,
    }
}

fn function_label(payload: &Payload<'_>) -> String {
    let name = payload.name.0.as_deref().unwrap_or_default();
    let arguments: Option<serde_json::Value> = payload
        .arguments
        .0
        .as_deref()
        .and_then(|text| serde_json::from_str(text).ok());
    let subject = arguments.as_ref().and_then(|arguments| {
        let field = |key: &str| arguments.get(key);
        // A shell call's command is a list (`["bash", "-lc", "ls"]`) or a
        // string, under one of two names, depending on the tool.
        match field("command").or_else(|| field("cmd")) {
            Some(serde_json::Value::Array(items)) => {
                let items: Vec<String> = items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_owned))
                    .collect();
                Some(command_text(&items))
            }
            Some(serde_json::Value::String(text)) => Some(text.clone()),
            _ => field("path")
                .or_else(|| field("query"))
                .and_then(|value| value.as_str())
                .map(str::to_owned),
        }
    });
    label_from_first_line(subject.as_deref().unwrap_or(name))
}

fn custom_label(tool: ToolKind, payload: &Payload<'_>, input: &str) -> String {
    let subject = match tool {
        ToolKind::Edit => patch_target(input),
        ToolKind::Shell => string_argument(input, "cmd"),
        _ => None,
    };
    let name = payload.name.0.as_deref().unwrap_or_default();
    label_from_first_line(subject.as_deref().unwrap_or(name))
}

/// `["bash", "-lc", "ls -la"]` is the command `ls -la`; any other list is the
/// words of the command.
fn command_text(items: &[String]) -> String {
    match items {
        [_, flag, script] if flag == "-lc" || flag == "-c" => script.clone(),
        _ => items.join(" "),
    }
}

/// The file the first hunk of a patch names. The patch sits inside a script
/// as a string literal, so its line ends are written out as `\n`.
fn patch_target(input: &str) -> Option<String> {
    let start = ["*** Update File: ", "*** Add File: ", "*** Delete File: "]
        .iter()
        .filter_map(|marker| input.find(marker).map(|at| at + marker.len()))
        .min()?;
    let rest = &input[start..];
    let end = rest.find(['\n', '"', '\'', '`']).unwrap_or(rest.len());
    let end = rest[..end].find("\\n").unwrap_or(end);
    Some(rest[..end].to_string())
}

/// The string a script passes as `key`: `{cmd: "ls"}` or `{"cmd": "ls"}`. Only
/// a plain literal is read; anything computed has no label beyond the tool's
/// name.
fn string_argument(input: &str, key: &str) -> Option<String> {
    let mut search = 0;
    while let Some(found) = input[search..].find(key) {
        let after = search + found + key.len();
        search = after;
        let rest = input[after..].trim_start_matches('"').trim_start();
        let Some(rest) = rest.strip_prefix(':') else {
            continue;
        };
        let mut chars = rest.trim_start().chars();
        let Some(quote @ ('"' | '\'' | '`')) = chars.next() else {
            continue;
        };
        let mut text = String::new();
        let mut escaped = false;
        for character in chars {
            match (escaped, character) {
                (true, 'n' | 't') => text.push(' '),
                (true, other) => text.push(other),
                (false, '\\') => {
                    escaped = true;
                    continue;
                }
                (false, character) if character == quote => return Some(text),
                (false, character) => text.push(character),
            }
            escaped = false;
        }
        return None;
    }
    None
}

/// Whether a tool's output reports that the command failed. Only the form
/// that says so in a field is read -- `{"metadata": {"exit_code": 1}}` -- and
/// anything else counts as having worked, which is the safer thing to show.
fn output_failed(output: Option<&RawValue>) -> bool {
    #[derive(Deserialize)]
    struct Structured {
        #[serde(default)]
        metadata: Object<Metadata>,
    }
    #[derive(Deserialize)]
    struct Metadata {
        #[serde(default)]
        exit_code: Lenient<i64>,
    }
    let Some(raw) = output else {
        return false;
    };
    let text = raw.get();
    // Most outputs are plain text; skip the copy a structured read costs.
    if !text.contains("exit_code") {
        return false;
    }
    // The output is a JSON document held in a string when it is structured.
    let structured = serde_json::from_str::<String>(text)
        .ok()
        .and_then(|inner| parse_object::<Structured>(&inner).map(|found| found.metadata))
        .or_else(|| parse_object::<Structured>(text).map(|found| found.metadata));
    structured
        .and_then(|metadata| metadata.0)
        .and_then(|metadata| metadata.exit_code.0)
        .is_some_and(|code| code != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::CODEX_CHAT_TRANSCRIPT;

    fn read(line: &str) -> LineRead {
        CodexTranscriptReader.read_line(line)
    }

    fn pieces(line: &str) -> Vec<ChatPiece> {
        match read(line) {
            LineRead::Pieces(pieces) => pieces,
            LineRead::Skipped { kind } => panic!("skipped as {kind:?}"),
        }
    }

    fn call(id: &str, tool: ToolKind, label: &str) -> ChatPiece {
        ChatPiece::ToolCall {
            id: Some(id.to_string()),
            tool,
            label: label.to_string(),
        }
    }

    #[test]
    fn the_fixture_reads_into_the_conversation_it_holds() {
        let mut all = Vec::new();
        let mut skipped = Vec::new();
        for line in CODEX_CHAT_TRANSCRIPT.lines() {
            match read(line) {
                LineRead::Pieces(pieces) => all.extend(pieces),
                LineRead::Skipped { kind } => skipped.push(kind),
            }
        }
        assert_eq!(
            all,
            vec![
                ChatPiece::Usage(ChatUsage {
                    model: Some("gpt-test-1".into()),
                    context_tokens: None
                }),
                ChatPiece::Prompt("List the files in the project.".into()),
                call("call_shell_1", ToolKind::Shell, "ls -la"),
                ChatPiece::ToolResult {
                    id: "call_shell_1".into(),
                    failed: false
                },
                ChatPiece::Text("There are **two** files: `a.txt` and `b.txt`.".into()),
                ChatPiece::Usage(ChatUsage {
                    model: None,
                    context_tokens: Some(1200)
                }),
                ChatPiece::TurnDuration(Duration::from_millis(4963)),
                ChatPiece::Prompt("Now rename a.txt.\nKeep the extension.".into()),
                call("call_code_1", ToolKind::Shell, "git mv a.txt c.txt"),
                ChatPiece::ToolResult {
                    id: "call_code_1".into(),
                    failed: false
                },
                call("call_patch_1", ToolKind::Edit, "/work/project/c.txt"),
                ChatPiece::ToolResult {
                    id: "call_patch_1".into(),
                    failed: false
                },
                call("call_shell_2", ToolKind::Shell, "false"),
                ChatPiece::ToolResult {
                    id: "call_shell_2".into(),
                    failed: true
                },
                call("call_search_1", ToolKind::Web, "release notes"),
                ChatPiece::Text("Renamed it.".into()),
                ChatPiece::Interrupted,
                ChatPiece::Compacted,
                ChatPiece::Usage(ChatUsage {
                    model: None,
                    context_tokens: Some(2400)
                }),
                ChatPiece::TurnDuration(Duration::from_millis(12000)),
            ]
        );
        let kinds: Vec<&str> = skipped.iter().map(SkipKind::label).collect();
        assert_eq!(kinds, vec!["unreadable", "unknown", "future_record"]);
    }

    #[test]
    fn what_the_cli_wrote_to_brief_the_model_is_not_a_prompt() {
        for text in [
            "<environment_context>\\n  <cwd>/w</cwd>\\n</environment_context>",
            "# AGENTS.md instructions for /w\\n\\nrules",
            "<user_instructions>be brief</user_instructions>",
            "The following is the Codex agent history of earlier work",
        ] {
            let line = format!(
                r#"{{"type":"response_item","payload":{{"type":"message","role":"user","content":[{{"type":"input_text","text":"{text}"}}]}}}}"#
            );
            assert_eq!(pieces(&line), Vec::new(), "{text}");
        }
    }

    #[test]
    fn an_attached_image_leaves_no_path_in_the_prompt() {
        let line = r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<image name=[Image #1] path=/home/u/shot.png>"},{"type":"input_image","image_url":"data:"},{"type":"input_text","text":"</image>"},{"type":"input_text","text":"what is this?"}]}}"#;
        assert_eq!(
            pieces(line),
            vec![ChatPiece::Prompt("what is this?".into())]
        );
    }

    #[test]
    fn a_failed_shell_call_is_marked_from_its_exit_code() {
        let failed = r#"{"type":"response_item","payload":{"type":"function_call_output","call_id":"c","output":"{\"output\":\"nope\",\"metadata\":{\"exit_code\":2}}"}}"#;
        let worked = r#"{"type":"response_item","payload":{"type":"function_call_output","call_id":"c","output":{"output":"ok","metadata":{"exit_code":0}}}}"#;
        let plain = r#"{"type":"response_item","payload":{"type":"function_call_output","call_id":"c","output":"exit code 1 in prose"}}"#;
        let result = |failed| {
            vec![ChatPiece::ToolResult {
                id: "c".into(),
                failed,
            }]
        };
        assert_eq!(pieces(failed), result(true));
        assert_eq!(pieces(worked), result(false));
        assert_eq!(pieces(plain), result(false));
    }

    #[test]
    fn a_command_list_reads_as_the_command() {
        assert_eq!(
            command_text(&["bash".into(), "-lc".into(), "ls -la".into()]),
            "ls -la"
        );
        assert_eq!(command_text(&["git".into(), "status".into()]), "git status");
    }

    #[test]
    fn records_that_are_not_understood_are_skipped_without_content() {
        assert_eq!(
            read("not json"),
            LineRead::Skipped {
                kind: SkipKind::Unreadable
            }
        );
        assert_eq!(
            read(r#"["response_item"]"#),
            LineRead::Skipped {
                kind: SkipKind::Unreadable
            }
        );
        assert_eq!(
            read(r#"{"type":"future_record","payload":{"text":"secret words"}}"#),
            LineRead::Skipped {
                kind: SkipKind::unknown_type(Some("future_record"))
            }
        );
        // A payload of the wrong shape costs the line, never the reader.
        assert_eq!(
            read(r#"{"type":"response_item","payload":"oops"}"#),
            LineRead::Skipped {
                kind: SkipKind::unknown_type(Some("response_item"))
            }
        );
        assert_eq!(
            read(
                r#"{"type":"response_item","payload":{"type":"message","role":"user","content":5}}"#
            ),
            LineRead::Pieces(Vec::new())
        );
    }
}
