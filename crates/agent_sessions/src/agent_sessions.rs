//! Reading the session histories that agent CLIs leave on disk.
//!
//! Five agents, five unrelated stores, one trait:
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
//! - **Antigravity** keeps a summary row per conversation in
//!   `~/.gemini/antigravity-cli/conversation_summaries.db`; the conversations
//!   themselves are binary, so it has a history list and no transcript. `agy`
//!   has no command that deletes, so a delete removes that one conversation's
//!   rows and files here, through [`SessionProvider::remove_from_store`].
//!
//! Neither format is documented and neither belongs to this editor, so the rule
//! throughout is that a field degrades on its own: a store that has changed shape
//! costs a column, never the panel. Nothing here is async — callers run these on
//! a background executor — and the destructive act goes through the app's own
//! `Fs`, the agent's own CLI, or `remove_from_store`, always from the layer that
//! owns the confirmation.

mod antigravity;
mod claude;
mod claude_log;
mod codex;
mod copilot;
mod opencode;
mod provider;
mod session_index;
mod summary;
pub mod wire;

pub use antigravity::AntigravityProvider;
pub use claude::{
    ClaudeProvider, PermissionModeLine, PermissionModeScan,
    last_permission_mode as last_claude_permission_mode,
};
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

/// The stores this editor knows how to read, in the order their sessions should
/// be merged.
pub fn default_providers() -> Vec<Arc<dyn SessionProvider>> {
    vec![
        Arc::new(ClaudeProvider::new(ClaudeProvider::default_root())),
        Arc::new(CodexProvider::new(CodexProvider::default_root())),
        Arc::new(CopilotProvider::new(CopilotProvider::default_root())),
        Arc::new(OpenCodeProvider::new(OpenCodeProvider::default_root())),
        Arc::new(AntigravityProvider::new(AntigravityProvider::default_root())),
    ]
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
        AgentKind::Antigravity => {
            Arc::new(AntigravityProvider::new(AntigravityProvider::default_root()))
        }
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

    /// A store left out of the defaults is a history list that never shows.
    #[test]
    fn every_agent_has_a_default_store() {
        let agents: Vec<AgentKind> = default_providers()
            .iter()
            .map(|provider| provider.agent())
            .collect();
        for agent in [
            AgentKind::Claude,
            AgentKind::Codex,
            AgentKind::Copilot,
            AgentKind::OpenCode,
            AgentKind::Antigravity,
        ] {
            assert!(agents.contains(&agent), "{} has no store", agent.label());
            assert_eq!(provider_for(agent).agent(), agent);
        }
    }
}
