//! Reading the session histories that agent CLIs leave on disk.
//!
//! Four agents, four unrelated stores, one trait:
//!
//! - **Claude Code** appends JSONL to `~/.claude/projects/<encoded-cwd>/<uuid>.jsonl`
//!   with a sidecar directory of subagent transcripts beside it.
//! - **Codex** keeps one row per thread in `~/.codex/state_<schema>.sqlite` and a
//!   rollout transcript under `~/.codex/sessions/`.
//! - **Copilot** keeps a directory per session under `~/.copilot/session-state/`,
//!   pairing a `workspace.yaml` of flat scalars with an `events.jsonl` of typed
//!   events.
//! - **opencode** keeps sessions, messages and parts as rows in one sqlite
//!   database, `~/.local/share/opencode/opencode.db`, and offers no way for
//!   another program to write to it -- so unlike the other three, deleting an
//!   opencode session means asking its own CLI, not moving a file to the trash.
//!
//! Neither format is documented and neither belongs to this editor, so the rule
//! throughout is that a field degrades on its own: a store that has changed shape
//! costs a column, never the panel. Nothing here is async and nothing here
//! deletes — callers run these on a background executor, and the one destructive
//! act goes through the app's own `Fs`, or the agent's own CLI, in the layer that
//! owns the confirmation.

mod chat_transcript;
mod claude;
mod claude_log;
mod codex;
mod copilot;
mod opencode;
mod provider;
mod session_index;
mod summary;
mod transcript_claude;
mod transcript_codex;
mod transcript_copilot;
pub mod wire;

pub use chat_transcript::{
    ChatPiece, ChatUsage, LineRead, SkipKind, ToolKind, TranscriptReader, tool_summary,
    transcript_reader_for,
};
pub use claude::{ClaudeProvider, last_permission_mode as last_claude_permission_mode};
pub use codex::CodexProvider;
pub use copilot::CopilotProvider;
pub use opencode::OpenCodeProvider;
pub use provider::{SessionProvider, is_safe_component};
pub use session_index::SessionIndex;
pub use summary::{
    AgentCommand, AgentKind, Availability, Deletion, Fork, SessionCounts, SessionSummary, Speaker,
    SubagentEvent, SubagentSummary, TranscriptProgress, TurnMark,
};

use std::sync::Arc;

/// Transcripts shaped like the real thing, with nothing of anyone's in them, for
/// other crates' tests to read.
#[cfg(any(test, feature = "test-support"))]
pub mod test_fixtures {
    /// A Claude Code session: prompts, replies, tool calls and their results,
    /// a turn's duration, and the bookkeeping lines a chat skips.
    pub const CLAUDE_CHAT_TRANSCRIPT: &str =
        include_str!("../test_data/claude_chat_transcript.jsonl");

    /// A Codex rollout: prompts, replies, shell, code-mode and patch calls,
    /// a failed call, an interruption, a compaction, and the records a chat
    /// skips.
    pub const CODEX_CHAT_TRANSCRIPT: &str =
        include_str!("../test_data/codex_chat_transcript.jsonl");

    /// A Copilot `events.jsonl` of the same conversation shape.
    pub const COPILOT_CHAT_TRANSCRIPT: &str =
        include_str!("../test_data/copilot_chat_transcript.jsonl");
}

/// The stores this editor knows how to read, in the order their sessions should
/// be merged.
pub fn default_providers() -> Vec<Arc<dyn SessionProvider>> {
    vec![
        Arc::new(ClaudeProvider::new(ClaudeProvider::default_root())),
        Arc::new(CodexProvider::new(CodexProvider::default_root())),
        Arc::new(CopilotProvider::new(CopilotProvider::default_root())),
        Arc::new(OpenCodeProvider::new(OpenCodeProvider::default_root())),
    ]
}

/// The transcript a chat view may read for `session`: the file its store names,
/// when that file is really the session's own.
///
/// Claude's and Copilot's paths are built by their providers from the store's
/// directory layout. Codex's comes out of a database row, which another
/// program owns, so it is read only while it resolves inside the Codex
/// directory; a row pointing anywhere else yields nothing to read.
pub fn own_transcript(session: &SessionSummary) -> Option<std::path::PathBuf> {
    own_transcript_in(session, &CodexProvider::default_root())
}

/// [`own_transcript`], with the Codex directory given.
fn own_transcript_in(
    session: &SessionSummary,
    codex_root: &std::path::Path,
) -> Option<std::path::PathBuf> {
    let path = session.log_path.clone()?;
    match session.agent {
        // The canonical path, so that what is read is what was checked.
        AgentKind::Codex => CodexProvider::new(codex_root.to_path_buf())
            .contains(&path)
            .then(|| std::fs::canonicalize(&path).ok())
            .flatten(),
        AgentKind::Claude | AgentKind::Copilot | AgentKind::OpenCode => Some(path),
    }
}

/// The store for one agent.
///
/// Built on demand rather than looked up in a registry: a provider is a path and
/// nothing else, so constructing one costs less than caching it would. Kept
/// beside [`default_providers`] so the roster of known stores stays in one place.
pub fn provider_for(agent: AgentKind) -> Arc<dyn SessionProvider> {
    match agent {
        AgentKind::Claude => Arc::new(ClaudeProvider::new(ClaudeProvider::default_root())),
        AgentKind::Codex => Arc::new(CodexProvider::new(CodexProvider::default_root())),
        AgentKind::Copilot => Arc::new(CopilotProvider::new(CopilotProvider::default_root())),
        AgentKind::OpenCode => Arc::new(OpenCodeProvider::new(OpenCodeProvider::default_root())),
    }
}

/// Every session every provider can see, newest first.
///
/// A provider that fails is logged and skipped rather than failing the sweep: one
/// unreadable store must not hide the other's history.
pub fn list_all(providers: &[Arc<dyn SessionProvider>]) -> Vec<SessionSummary> {
    let mut sessions = Vec::new();
    for provider in providers {
        match provider.list() {
            Ok(mut found) => sessions.append(&mut found),
            Err(error) => log::warn!(
                "listing {} sessions failed: {error}",
                provider.agent().label()
            ),
        }
    }
    sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    sessions
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(agent: AgentKind, log_path: Option<&std::path::Path>) -> SessionSummary {
        SessionSummary {
            id: Arc::from("id"),
            agent,
            title: String::new(),
            preview: String::new(),
            preview_speaker: None,
            cwd: std::path::PathBuf::new(),
            branch: None,
            model: None,
            updated_at: std::time::UNIX_EPOCH,
            log_path: log_path.map(std::path::Path::to_path_buf),
            log_bytes: 0,
        }
    }

    /// A Codex thread row is another program's data. One that names a file
    /// outside the Codex directory is not a transcript to read.
    #[test]
    fn a_codex_row_pointing_outside_its_directory_names_no_transcript() {
        let outside = tempfile::tempdir().expect("a temporary directory");
        let elsewhere = outside.path().join("rollout.jsonl");
        std::fs::write(&elsewhere, "{}\n").expect("the file is written");
        assert_eq!(
            own_transcript(&session(AgentKind::Codex, Some(&elsewhere))),
            None
        );
        assert_eq!(own_transcript(&session(AgentKind::Codex, None)), None);
        assert_eq!(
            own_transcript(&session(AgentKind::Copilot, Some(&elsewhere))),
            Some(elsewhere),
            "Copilot's path is built by its provider from its own directory layout"
        );
    }

    /// A Codex row is read only where it really resolves inside the Codex
    /// directory: not through a link out of it, not by climbing out of it with
    /// `..`, and not at all when the file is not there.
    #[test]
    fn a_codex_transcript_is_read_only_inside_its_directory() {
        let root = tempfile::tempdir().expect("a temporary Codex directory");
        let outside = tempfile::tempdir().expect("a directory outside it");
        let sessions = root.path().join("sessions");
        std::fs::create_dir(&sessions).expect("the sessions directory is made");
        let inside = sessions.join("rollout.jsonl");
        std::fs::write(&inside, "{}\n").expect("the transcript is written");
        let elsewhere = outside.path().join("secret.jsonl");
        std::fs::write(&elsewhere, "{}\n").expect("the outside file is written");
        let codex = |path: &std::path::Path| {
            own_transcript_in(&session(AgentKind::Codex, Some(path)), root.path())
        };

        assert_eq!(
            codex(&inside),
            Some(std::fs::canonicalize(&inside).expect("the transcript resolves"))
        );

        #[cfg(unix)]
        {
            let link = sessions.join("link.jsonl");
            std::os::unix::fs::symlink(&elsewhere, &link).expect("the link is made");
            assert_eq!(codex(&link), None, "a link inside pointing outside");
        }

        let climbing = root
            .path()
            .join("..")
            .join(outside.path().file_name().expect("a named directory"))
            .join("secret.jsonl");
        assert!(
            climbing.starts_with(root.path()),
            "the path begins inside the root, so only resolving it can tell"
        );
        if root.path().parent() == outside.path().parent() {
            assert!(std::fs::metadata(&climbing).is_ok());
        }
        assert_eq!(codex(&climbing), None, "a path climbing out with ..");

        assert_eq!(codex(&sessions.join("missing.jsonl")), None);
    }
}
