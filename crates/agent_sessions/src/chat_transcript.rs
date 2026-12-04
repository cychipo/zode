//! What a chat view can draw from one line of an agent's transcript.
//!
//! The view reads the transcript the agent's CLI is already writing while the
//! CLI keeps running in its pty, so everything here is a reading of somebody
//! else's file. Each agent gets its own [`TranscriptReader`]; the pieces they
//! produce are the same, so the view does not know which agent it is showing.
//!
//! A reader is a pure function of one line. It holds no state, which is what
//! lets a caller re-read any stretch of the file and get the same pieces back.

use std::time::Duration;

use crate::AgentKind;

/// One thing a transcript line says, in the order the line says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatPiece {
    /// What the user sent.
    Prompt(String),
    /// A reply from the agent, as markdown.
    Text(String),
    /// The agent called a tool. `label` is a one-line description of what it
    /// worked on, for display only.
    ToolCall {
        id: Option<String>,
        tool: ToolKind,
        label: String,
    },
    /// A tool call reported back.
    ToolResult { id: String, failed: bool },
    /// How long the turn that just ended took.
    TurnDuration(Duration),
    /// The user stopped the turn.
    Interrupted,
    /// The conversation was compacted.
    Compacted,
    /// A summary the CLI wrote of where the conversation stands.
    Recap(String),
    /// What the latest request cost.
    Usage(ChatUsage),
}

/// The model and how much of its context the latest request filled.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChatUsage {
    pub model: Option<String>,
    pub context_tokens: Option<u64>,
}

/// The kinds of tool call a chat view groups and counts together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ToolKind {
    Shell,
    Read,
    Edit,
    Search,
    Web,
    Subagent,
    Other,
}

impl ToolKind {
    /// How a group of `count` calls of this kind reads, starting a sentence.
    fn phrase(self, count: usize) -> String {
        let plural = |one: &str, many: &str| if count == 1 { one } else { many }.to_string();
        match self {
            Self::Shell => format!("Ran {count} {}", plural("shell command", "shell commands")),
            Self::Read => format!("Read {count} {}", plural("file", "files")),
            Self::Edit => format!("Edited {count} {}", plural("file", "files")),
            Self::Search => format!("Searched {count} {}", plural("time", "times")),
            Self::Web => format!("Fetched {count} {}", plural("page", "pages")),
            Self::Subagent => format!("Started {count} {}", plural("subagent", "subagents")),
            Self::Other => format!("Used {count} {}", plural("tool", "tools")),
        }
    }
}

/// The one-line summary of a group of tool calls: "Ran 4 shell commands, read 2
/// files". Kinds appear in a fixed order so the line does not reshuffle as the
/// group grows.
pub fn tool_summary(kinds: impl IntoIterator<Item = ToolKind>) -> String {
    let mut counts = std::collections::BTreeMap::<ToolKind, usize>::new();
    for kind in kinds {
        *counts.entry(kind).or_default() += 1;
    }
    let mut summary = String::new();
    for (kind, count) in counts {
        let phrase = kind.phrase(count);
        if summary.is_empty() {
            summary.push_str(&phrase);
        } else {
            summary.push_str(", ");
            let mut chars = phrase.chars();
            if let Some(first) = chars.next() {
                summary.extend(first.to_lowercase());
                summary.push_str(chars.as_str());
            }
        }
    }
    summary
}

/// How many characters of a tool call's subject a label keeps.
const LABEL_CHARS: usize = 120;

/// A tool call's subject as one display line: its first line, control
/// characters and Unicode line separators blanked, cut at [`LABEL_CHARS`]. Display only: a path in here
/// came out of the transcript and is never opened or followed.
///
/// Bidi controls and every other invisible format character are dropped,
/// because they make a label read differently from the command it names, or
/// carry text nobody sees.
pub(crate) fn label_from_first_line(text: &str) -> String {
    let line = text.trim_start().lines().next().unwrap_or_default();
    let visible = line.chars().filter(|c| !is_hidden_format_character(*c));
    let mut out: String = visible
        .clone()
        .map(|c| {
            if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
                ' '
            } else {
                c
            }
        })
        .take(LABEL_CHARS)
        .collect();
    if visible.count() > LABEL_CHARS {
        out.push('…');
    }
    out.trim_end().to_string()
}

fn is_hidden_format_character(character: char) -> bool {
    matches!(
        character,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'
            | '\u{1160}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{E0000}'..='\u{E007F}'
            | '\u{E0100}'..='\u{E01EF}'
    )
}

/// What reading one line came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LineRead {
    /// The line was understood. Empty when it is one the chat has nothing to
    /// draw for, such as bookkeeping the CLI keeps for itself.
    Pieces(Vec<ChatPiece>),
    /// The line could not be used. `kind` names what sort of line it was --
    /// never anything from its content -- so the caller can count and log it.
    Skipped { kind: SkipKind },
}

/// Why a line was skipped.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SkipKind {
    /// Not a JSON object.
    Unreadable,
    /// A JSON object of a type this reader does not draw. Carries the type's
    /// name when it is a short schema identifier, and nothing otherwise.
    UnknownType(Option<String>),
}

impl SkipKind {
    /// A name for the log that carries nothing read from the user's content.
    pub fn label(&self) -> &str {
        match self {
            Self::Unreadable => "unreadable",
            Self::UnknownType(Some(name)) => name,
            Self::UnknownType(None) => "unknown",
        }
    }

    /// `name` if it looks like a type identifier in a schema, so that a
    /// malformed line cannot get arbitrary text into a log line.
    pub fn unknown_type(name: Option<&str>) -> Self {
        let identifier = name.filter(|name| {
            !name.is_empty()
                && name.len() <= 40
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        });
        Self::UnknownType(identifier.map(str::to_owned))
    }
}

/// Reads one agent's transcript lines into [`ChatPiece`]s.
pub trait TranscriptReader: Send + Sync {
    /// One complete line, without its line ending. Never panics, whatever the
    /// line holds.
    fn read_line(&self, line: &str) -> LineRead;
}

/// The reader for an agent's transcript, or `None` for an agent whose
/// transcript no chat view can draw yet.
pub fn transcript_reader_for(agent: AgentKind) -> Option<std::sync::Arc<dyn TranscriptReader>> {
    match agent {
        AgentKind::Claude => Some(std::sync::Arc::new(
            crate::transcript_claude::ClaudeTranscriptReader,
        )),
        AgentKind::Codex => Some(std::sync::Arc::new(
            crate::transcript_codex::CodexTranscriptReader,
        )),
        AgentKind::Copilot => Some(std::sync::Arc::new(
            crate::transcript_copilot::CopilotTranscriptReader,
        )),
        AgentKind::OpenCode => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_of_one_kind_reads_as_one_phrase() {
        assert_eq!(tool_summary([ToolKind::Shell]), "Ran 1 shell command");
        assert_eq!(tool_summary([ToolKind::Shell; 4]), "Ran 4 shell commands");
    }

    #[test]
    fn a_mixed_group_lists_each_kind_once_in_a_fixed_order() {
        assert_eq!(
            tool_summary([
                ToolKind::Read,
                ToolKind::Shell,
                ToolKind::Read,
                ToolKind::Other
            ]),
            "Ran 1 shell command, read 2 files, used 1 tool"
        );
    }

    #[test]
    fn an_empty_group_says_nothing() {
        assert_eq!(tool_summary([]), "");
    }

    /// A label must read the way the command runs: no character that
    /// reorders the text around it or hides between letters survives.
    #[test]
    fn a_label_drops_bidi_controls_and_invisible_characters() {
        let hidden = [
            '\u{200B}',
            '\u{200C}',
            '\u{200D}',
            '\u{200E}',
            '\u{200F}',
            '\u{202A}',
            '\u{202B}',
            '\u{202C}',
            '\u{202D}',
            '\u{202E}',
            '\u{2066}',
            '\u{2067}',
            '\u{2068}',
            '\u{2069}',
            '\u{FEFF}',
            '\u{00AD}',
            '\u{061C}',
            '\u{180E}',
            '\u{2060}',
            '\u{2061}',
            '\u{2064}',
            '\u{2065}',
            '\u{206A}',
            '\u{206F}',
            '\u{FFF9}',
            '\u{FFFA}',
            '\u{FFFB}',
            '\u{E0000}',
            '\u{E0001}',
            '\u{E0041}',
            '\u{E007F}',
            '\u{034F}',
            '\u{115F}',
            '\u{1160}',
            '\u{3164}',
            '\u{FFA0}',
            '\u{FE00}',
            '\u{FE0F}',
            '\u{E0100}',
            '\u{E01EF}',
        ];
        for character in hidden {
            let label = label_from_first_line(&format!("rm{character} -rf build"));
            assert_eq!(label, "rm -rf build", "U+{:04X}", character as u32);
        }
        assert_eq!(
            label_from_first_line("echo \u{202E}txt.exe\u{202C} done"),
            "echo txt.exe done"
        );
        assert_eq!(
            label_from_first_line("ls\u{E0068}\u{E0069} -la"),
            "ls -la",
            "tag characters carry text nobody sees"
        );
        assert_eq!(
            label_from_first_line("rm\u{2028}-rf\u{2029}build"),
            "rm -rf build",
            "a line or paragraph separator is a break, not text"
        );
        assert_eq!(label_from_first_line("café ☕ 日本"), "café ☕ 日本");
        // The neighbours of each hidden range are ordinary text.
        assert_eq!(
            label_from_first_line("\u{00AC}\u{00AE}\u{061B}\u{FFFC}"),
            "\u{00AC}\u{00AE}\u{061B}\u{FFFC}"
        );
    }

    #[test]
    fn a_skip_kind_never_carries_content() {
        assert_eq!(
            SkipKind::unknown_type(Some("file-history-snapshot")).label(),
            "file-history-snapshot"
        );
        assert_eq!(
            SkipKind::unknown_type(Some("my password is hunter2")).label(),
            "unknown"
        );
        assert_eq!(SkipKind::unknown_type(None).label(), "unknown");
    }
}
