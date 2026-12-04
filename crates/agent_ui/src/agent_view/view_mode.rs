//! The agent tab's two faces: the CLI in its terminal, and a chat view drawn
//! from the transcript that CLI writes.
//!
//! Switching is a change of what is drawn and nothing else. The CLI keeps
//! running in the same pty, the terminal keeps taking its output while it is
//! hidden, and the chat view types into that same terminal. While the terminal
//! is in front the chat view is paused: it has no watch, no timer and no read.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use agent_sessions::{
    AgentKind, ClaudeProvider, CodexProvider, CopilotProvider, SessionProvider as _,
};
use gpui::{AnyElement, Entity, Focusable as _};
use project::agent_session_host::AgentSessionHost;
use settings::{AgentViewModeContent, RegisterSetting, Settings, SettingsContent};
use terminal_view::TerminalView;
use ui::{Tooltip, prelude::*};
use zode_actions::agent::{AgentViewMode, ToggleViewMode};

use super::{APPROVAL_QUIET, AgentView, SessionIntent, State};
use crate::agent_chat_view::{AgentChatView, SendToAgent};
use crate::transcript_tail::{LocalTranscriptFile, TranscriptSource};
use crate::turn_tracker::{approval_is_quiet, screen_asks_for_approval, screen_offers_a_choice};

/// How many activity ticks pass between two reads of the screen for a dialog
/// that hides the chat. About a second: reading copies the visible screen.
const SCREEN_READ_TICKS: u32 = super::APPROVAL_READ_TICKS;

const TOOL_RUNNING_NOTE: &str = "Not sent: the agent is running a tool. \
    Send again once it finishes; if it asks you something, answer in the terminal.";

/// The `agent_view` settings.
#[derive(Debug, Clone, Copy, RegisterSetting)]
pub(crate) struct AgentViewSettings {
    default_view_mode: AgentViewMode,
}

impl Settings for AgentViewSettings {
    fn from_settings(content: &SettingsContent) -> Self {
        let mode = content
            .agent_view
            .as_ref()
            .and_then(|agent_view| agent_view.default_view_mode)
            .unwrap_or_default();
        Self {
            default_view_mode: match mode {
                AgentViewModeContent::Terminal => AgentViewMode::Terminal,
                AgentViewModeContent::Ui => AgentViewMode::Ui,
            },
        }
    }
}

/// The view a tab opens in when nobody chose one and the agent has none
/// remembered. A remote project's transcript is on another machine, so its
/// tabs open the terminal whatever the setting says.
pub(crate) fn default_view_mode(project_is_local: bool, cx: &App) -> AgentViewMode {
    if !project_is_local {
        return AgentViewMode::Terminal;
    }
    AgentViewSettings::get_global(cx).default_view_mode
}

/// Whether an agent's CLI can be shown as a chat.
///
/// Every one of these CLIs draws its whole interface on the alternate screen
/// from the moment it starts: each was run in a pty and sent `ESC[?1049h`
/// before anything was typed (Claude Code 2.1.334, Codex 0.157.1, Copilot CLI
/// 1.0.82, opencode 1.18.30). So the alternate screen says nothing about a
/// dialog, and the chat gives way to the terminal only for one it can
/// recognise from the screen's text. Claude Code's are recognised
/// ([`screen_asks_for_approval`]); the others have no screen text on record, so
/// a chat over them would hide their approval dialogs. Their transcript readers
/// are built and tested; this is the single place to switch an agent on once
/// its approval screens are covered by a fixture.
fn chat_view_supported(agent: AgentKind) -> bool {
    match agent {
        AgentKind::Claude => true,
        AgentKind::Codex | AgentKind::Copilot | AgentKind::OpenCode => false,
    }
}

/// The bytes that send `text` to an agent's CLI as if typed and entered.
///
/// Text with no control characters goes as it is, followed by Enter. A line
/// break or a tab would be read by the CLI as a key, so text holding one is
/// sent only as a bracketed paste, and only to a CLI that asked for those;
/// otherwise nothing is sent and the reason comes back. Any other control
/// character -- an escape above all, which could end the paste early and have
/// the rest read as keys -- is never sent. Nothing is ever added but the
/// brackets and the Enter.
pub(crate) fn submission_bytes(
    text: &str,
    accepts_bracketed_paste: bool,
) -> Result<Vec<u8>, SharedString> {
    let mut breaks = false;
    for character in text.chars() {
        match character {
            '\n' | '\t' => breaks = true,
            character if character.is_control() => {
                return Err(
                    "Not sent: the message holds a control character the agent would read as a key."
                        .into(),
                );
            }
            _ => {}
        }
    }
    let mut bytes = Vec::with_capacity(text.len() + 13);
    if breaks {
        if !accepts_bracketed_paste {
            return Err(
                "Not sent: this agent takes one line at a time here. Join the lines, or type it in the terminal."
                    .into(),
            );
        }
        bytes.extend_from_slice(b"\x1b[200~");
        bytes.extend_from_slice(text.as_bytes());
        bytes.extend_from_slice(b"\x1b[201~");
    } else {
        bytes.extend_from_slice(text.as_bytes());
    }
    bytes.push(b'\r');
    Ok(bytes)
}

/// What the tab is showing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Displayed {
    Terminal,
    Chat,
    /// The tab is in chat mode, but the CLI is showing something only its
    /// terminal can: a permission dialog, a question, or whatever a command
    /// sent from the chat opened.
    WaitingInTerminal,
}

/// The chat face's state, kept on the tab.
#[derive(Default)]
pub(crate) struct ChatFace {
    view: Option<Entity<AgentChatView>>,
    waiting_in_terminal: bool,
    /// What the last read of the screen found.
    screen_asks: bool,
    /// A slash command went from the chat. What it opens -- a picker, a
    /// settings screen -- is in no transcript and has no text to recognise it
    /// by, so the terminal stays in front until the user goes back.
    command_in_terminal: bool,
    ticks_since_screen_read: u32,
    /// The pty writes in the window at the last tick, to notice the tick
    /// they fall to none.
    writes_at_last_tick: usize,
    last_displayed: Option<Displayed>,
    _locating: Option<gpui::Task<()>>,
    /// Stands in for the transcript on disk.
    #[cfg(test)]
    pub(super) source_for_tests: Option<TranscriptSource>,
    /// Offers the chat to an agent [`chat_view_supported`] holds back, so the
    /// rest of the chat can be tested for it.
    #[cfg(test)]
    pub(super) offered_for_tests: bool,
}

impl AgentView {
    /// Whether this tab can show a chat view: an agent whose transcript can be
    /// read, a session with an id to find it by, on this machine.
    pub(crate) fn chat_available(&self) -> bool {
        matches!(self.session_host, Some(AgentSessionHost::Local(_)))
            && matches!(self.origin.intent, SessionIntent::Tracked(_))
            && AgentKind::from_builtin_agent_id(self.agent.as_ref()).is_some_and(|kind| {
                self.chat_supported(kind) && agent_sessions::transcript_reader_for(kind).is_some()
            })
    }

    fn chat_supported(&self, kind: AgentKind) -> bool {
        #[cfg(test)]
        if self.chat.offered_for_tests {
            return true;
        }
        chat_view_supported(kind)
    }

    pub(crate) fn displayed(&self) -> Displayed {
        let showing_chat = self.mode == AgentViewMode::Ui
            && self.chat.view.is_some()
            && matches!(self.state, State::Terminal(_))
            && self.chat_available();
        match (showing_chat, self.chat.waiting_in_terminal) {
            (false, _) => Displayed::Terminal,
            (true, false) => Displayed::Chat,
            (true, true) => Displayed::WaitingInTerminal,
        }
    }

    #[cfg(test)]
    pub(crate) fn view_mode(&self) -> AgentViewMode {
        self.mode
    }

    pub(crate) fn chat_view(&self) -> Option<&Entity<AgentChatView>> {
        self.chat.view.as_ref()
    }

    pub(crate) fn toggle_view_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.chat_available() {
            return;
        }
        let next = match self.mode {
            AgentViewMode::Terminal => AgentViewMode::Ui,
            AgentViewMode::Ui => AgentViewMode::Terminal,
        };
        self.set_mode(next, window, cx);
    }

    /// Starts or pauses the chat view to match the mode and the state.
    pub(super) fn sync_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.mode == AgentViewMode::Ui
            && matches!(self.state, State::Terminal(_))
            && self.chat_available();
        if !wanted {
            if let Some(chat) = &self.chat.view {
                chat.update(cx, |chat, _| chat.pause());
            }
            self.chat._locating = None;
            self.chat.waiting_in_terminal = false;
            self.chat.screen_asks = false;
            self.chat.command_in_terminal = false;
            return;
        }
        let chat = match &self.chat.view {
            Some(chat) => chat.clone(),
            None => {
                let chat = self.new_chat_view(window, cx);
                self.chat.view = Some(chat.clone());
                chat
            }
        };
        if !chat.read(cx).has_source() && self.chat._locating.is_none() {
            self.locate_transcript(&chat, cx);
        }
        chat.update(cx, |chat, cx| chat.resume(cx));
        // A dialog already up when the chat is asked for must not be hidden
        // behind it for the second the tick takes.
        self.refresh_chat_fallback(true, cx);
    }

    fn new_chat_view(&self, window: &mut Window, cx: &mut Context<Self>) -> Entity<AgentChatView> {
        let this = self.self_handle.clone();
        let send: SendToAgent = Rc::new(move |text, _window, cx| {
            this.update(cx, |this, cx| this.send_to_terminal(text, cx))
                .unwrap_or_else(|_| Err("Not sent: this agent's tab is closed.".into()))
        });
        let agent_name = self.display_name.clone();
        cx.new(|cx| AgentChatView::new(&agent_name, send, window, cx))
    }

    /// Points the chat at this session's own transcript: the one the session
    /// was opened on, or the one its id names in the agent's store. Nothing
    /// else is ever read.
    fn locate_transcript(&mut self, chat: &Entity<AgentChatView>, cx: &mut Context<Self>) {
        #[cfg(test)]
        if let Some(source) = self.chat.source_for_tests.clone() {
            chat.update(cx, |chat, cx| chat.set_source(source, cx));
            return;
        }
        let Some(kind) = AgentKind::from_builtin_agent_id(self.agent.as_ref()) else {
            return;
        };
        let fs = self.project.read(cx).fs().clone();
        if let Some(session) = self.origin.anchor.as_ref() {
            if let Some(source) =
                agent_sessions::own_transcript(session).and_then(|path| source_for(path, fs, kind))
            {
                chat.update(cx, |chat, cx| chat.set_source(source, cx));
            }
            return;
        }
        let SessionIntent::Tracked(id) = &self.origin.intent else {
            return;
        };
        let id = id.to_string();
        // Where `start` runs a session that has no transcript yet.
        let cwd = self
            .project
            .read(cx)
            .visible_worktrees(cx)
            .next()
            .map(|worktree| worktree.read(cx).abs_path().to_path_buf());
        let chat = chat.downgrade();
        self.chat._locating = Some(cx.spawn(async move |this, cx| {
            let path = cx
                .background_spawn(async move { locate_transcript_path(kind, &id, cwd.as_deref()) })
                .await;
            this.update(cx, |this, _| this.chat._locating = None).ok();
            let Some(source) = path.and_then(|path| source_for(path, fs, kind)) else {
                log::debug!("no transcript to show for this agent tab's session");
                return;
            };
            chat.update(cx, |chat, cx| chat.set_source(source, cx)).ok();
        }));
    }

    /// The session moved to another transcript; the chat follows it there.
    pub(super) fn chat_follows(&mut self, log_path: Option<PathBuf>, cx: &mut Context<Self>) {
        self.chat._locating = None;
        let Some(chat) = self.chat.view.clone() else {
            return;
        };
        let Some(kind) = AgentKind::from_builtin_agent_id(self.agent.as_ref()) else {
            return;
        };
        let fs = self.project.read(cx).fs().clone();
        if let Some(source) = log_path.and_then(|path| source_for(path, fs, kind)) {
            chat.update(cx, |chat, cx| chat.set_source(source, cx));
        }
    }

    /// Forgets the chat view, for a tab whose terminal is replaced.
    pub(super) fn drop_chat(&mut self) {
        self.chat = ChatFace {
            #[cfg(test)]
            source_for_tests: self.chat.source_for_tests.take(),
            #[cfg(test)]
            offered_for_tests: self.chat.offered_for_tests,
            ..ChatFace::default()
        };
    }

    /// Whether the CLI is waiting on something the chat cannot show, checked
    /// on the activity tick. The screen is read only when the terminal wrote
    /// something lately or a dialog was already up, so an idle tab reads
    /// nothing.
    pub(super) fn check_chat_fallback(&mut self, cx: &mut Context<Self>) {
        self.refresh_chat_fallback(false, cx);
    }

    fn refresh_chat_fallback(&mut self, read_now: bool, cx: &mut Context<Self>) {
        if self.mode != AgentViewMode::Ui || self.chat.view.is_none() {
            return;
        }
        let Some(terminal_view) = self.terminal() else {
            return;
        };
        let terminal = terminal_view.read(cx).terminal().read(cx);
        let writes = terminal.pty_writes_within(APPROVAL_QUIET);
        // Output that stops all at once leaves the window empty, and an empty
        // window is never read again; whatever it last drew is read now.
        let fell_silent = writes == 0 && self.chat.writes_at_last_tick > 0;
        self.chat.writes_at_last_tick = writes;
        self.chat.ticks_since_screen_read = self.chat.ticks_since_screen_read.saturating_add(1);
        let read_due = read_now
            || fell_silent
            || ((self.chat.screen_asks || writes > 0)
                && self.chat.ticks_since_screen_read >= SCREEN_READ_TICKS);
        if read_due {
            self.chat.ticks_since_screen_read = 0;
            let rows = screen_rows(terminal);
            // A question is noticed on a quiet screen, as the turn tracker
            // does, so a reply that quotes one while streaming does not flip
            // the tab; once noticed it holds for as long as it is on screen. A
            // menu needs no quiet: Enter would answer it.
            let settled = read_now || self.chat.screen_asks || approval_is_quiet(writes);
            self.chat.screen_asks =
                (settled && screen_asks_for_approval(&rows)) || screen_offers_a_choice(&rows);
        }
        self.update_waiting_in_terminal(cx);
    }

    /// Whether what holds the terminal in front is the CLI waiting on an
    /// answer, as opposed to a command the user sent.
    fn dialog_up(&self) -> bool {
        self.turns.awaiting_approval() || self.chat.screen_asks
    }

    fn update_waiting_in_terminal(&mut self, cx: &mut Context<Self>) {
        let waiting = self.chat.command_in_terminal
            || self.turns.awaiting_approval()
            || self.chat.screen_asks;
        if waiting != self.chat.waiting_in_terminal {
            self.chat.waiting_in_terminal = waiting;
            cx.notify();
        }
    }

    /// Brings the chat back over the terminal a command from the chat put in
    /// front. A dialog still on screen keeps the terminal there.
    pub(crate) fn return_to_chat(&mut self, cx: &mut Context<Self>) {
        self.chat.command_in_terminal = false;
        self.update_waiting_in_terminal(cx);
    }

    /// Writes what the user typed into the agent's terminal.
    fn send_to_terminal(&mut self, text: &str, cx: &mut Context<Self>) -> Result<(), SharedString> {
        let Some(terminal_view) = self.terminal() else {
            return Err("Not sent: the agent is not running.".into());
        };
        // A CLI that exited leaves its terminal in place; nothing reads what
        // is written to it.
        if !self.is_working(cx) {
            return Err("Not sent: the agent is not running.".into());
        }
        let terminal = terminal_view.read(cx).terminal().clone();
        // Read here and not only on the tick: a dialog drawn since the last
        // read would take this Enter as its answer.
        let rows = screen_rows(terminal.read(cx));
        if self.turns.awaiting_approval()
            || screen_asks_for_approval(&rows)
            || screen_offers_a_choice(&rows)
        {
            self.chat.screen_asks = true;
            self.chat.ticks_since_screen_read = 0;
            self.update_waiting_in_terminal(cx);
            return Err("Not sent: the agent is waiting on something in the terminal.".into());
        }
        // Every dialog that answers a tool call -- a permission, a plan
        // approval, a question, an MCP elicitation drawn without numbers -- is
        // up only while that call has no result, and the CLI writes the call
        // to the transcript before it draws the dialog. The transcript is read
        // about once a second, so a dialog the screen rules above miss can
        // still slip through that window. A tool that simply runs long looks
        // the same, so this keeps the chat in front and points at the terminal.
        if self.turns.tool_pending() {
            return Err(TOOL_RUNNING_NOTE.into());
        }
        let bytes = submission_bytes(text, terminal.read(cx).accepts_bracketed_paste())?;
        terminal.update(cx, |terminal, _| terminal.input(bytes));
        if text.trim_start().starts_with('/') {
            self.chat.command_in_terminal = true;
            self.update_waiting_in_terminal(cx);
        }
        Ok(())
    }

    /// The body for a live terminal, in whichever face is showing.
    pub(super) fn render_live_body(
        &mut self,
        terminal: Entity<TerminalView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let displayed = self.displayed();
        let chat = self.chat.view.clone();
        if self.chat.last_displayed.replace(displayed) != Some(displayed) {
            self.carry_focus(displayed, &terminal, window, cx);
        }
        match (displayed, chat) {
            (Displayed::Chat, Some(chat)) => chat.into_any_element(),
            (Displayed::WaitingInTerminal, _) => {
                let colors = cx.theme().colors();
                let dialog_up = self.dialog_up();
                let (title, detail) = if dialog_up {
                    (
                        "Agent is waiting in the terminal",
                        "Click the terminal to answer. The chat comes back once this is answered.",
                    )
                } else {
                    (
                        "Showing the terminal for your command",
                        "Go back to the chat when you are done here.",
                    )
                };
                v_flex()
                    .size_full()
                    .child(
                        h_flex()
                            .flex_none()
                            .gap_2()
                            .px_3()
                            .py_1p5()
                            .bg(colors.element_background)
                            .border_b_1()
                            .border_color(colors.border)
                            .child(
                                Icon::new(IconName::Info)
                                    .size(IconSize::Small)
                                    .color(Color::Accent),
                            )
                            .child(Label::new(title).size(LabelSize::Small))
                            .child(
                                Label::new(detail)
                                    .size(LabelSize::Small)
                                    .color(Color::Muted),
                            )
                            .when(
                                shows_back_to_chat(self.chat.command_in_terminal, dialog_up),
                                |this| {
                                    this.child(div().flex_1()).child(
                                        Button::new("agent-back-to-chat", "Back to Chat")
                                            .style(ButtonStyle::Subtle)
                                            .label_size(LabelSize::Small)
                                            .on_click(cx.listener(|this, _, _window, cx| {
                                                this.return_to_chat(cx)
                                            })),
                                    )
                                },
                            ),
                    )
                    .child(div().flex_1().min_h_0().child(terminal))
                    .into_any_element()
            }
            _ => terminal.into_any_element(),
        }
    }

    /// Moves focus to the face now in front, when it was on the one that
    /// went away; otherwise keystrokes would land on something not drawn.
    fn carry_focus(
        &self,
        displayed: Displayed,
        terminal: &Entity<TerminalView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let terminal_focus = terminal.focus_handle(cx);
        let chat_focus = self
            .chat
            .view
            .as_ref()
            .map(|chat| chat.read(cx).input_focus_handle(cx));
        let focused_here = terminal_focus.contains_focused(window, cx)
            || self.focus_handle.contains_focused(window, cx)
            || chat_focus
                .as_ref()
                .is_some_and(|focus| focus.contains_focused(window, cx));
        if !focused_here {
            return;
        }
        let target = match (displayed, chat_focus) {
            (Displayed::Chat, Some(chat_focus)) => chat_focus,
            // The CLI's dialogs take a digit or Enter as the answer, so keys
            // already on their way to the chat must not land in one. The tab
            // holds focus until the user clicks the terminal.
            (Displayed::WaitingInTerminal, _) if self.dialog_up() => {
                if terminal_focus.contains_focused(window, cx) {
                    return;
                }
                self.focus_handle.clone()
            }
            _ => terminal_focus,
        };
        window.defer(cx, move |window, cx| window.focus(&target, cx));
    }

    /// The tab's button between the two faces, shown on the selected tab.
    pub(super) fn view_toggle_button(&self, selected: bool) -> Option<AnyElement> {
        if !selected || !self.chat_available() {
            return None;
        }
        let showing_chat = self.mode == AgentViewMode::Ui;
        let (icon, tooltip) = if showing_chat {
            (IconName::Terminal, "Show Terminal")
        } else {
            (IconName::QueueMessage, "Show Chat")
        };
        let this = self.self_handle.clone();
        Some(
            IconButton::new("agent-view-mode-toggle", icon)
                .icon_size(IconSize::XSmall)
                .icon_color(Color::Muted)
                .tooltip(move |_window, cx| Tooltip::for_action(tooltip, &ToggleViewMode, cx))
                .on_click(move |_, window, cx| {
                    this.update(cx, |this, cx| this.toggle_view_mode(window, cx))
                        .ok();
                })
                .into_any_element(),
        )
    }
}

/// The rows on the terminal's screen, one per line.
fn screen_rows(terminal: &::terminal::Terminal) -> Vec<String> {
    terminal
        .visible_content()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Whether the banner over the terminal offers the way back to the chat: only
/// for the user's own command, never while a dialog waits, since the chat in
/// front would hide what the CLI is waiting on.
fn shows_back_to_chat(command_in_terminal: bool, dialog_up: bool) -> bool {
    command_in_terminal && !dialog_up
}

/// Where a session's transcript is, or will be once its CLI writes it.
fn locate_transcript_path(kind: AgentKind, id: &str, cwd: Option<&Path>) -> Option<PathBuf> {
    let found = match kind {
        AgentKind::Claude => {
            let provider = ClaudeProvider::new(ClaudeProvider::default_root());
            let found = provider.find(id);
            if let Ok(Some(found)) = &found
                && found.log_path.is_some()
            {
                return agent_sessions::own_transcript(found);
            }
            if let Err(error) = &found {
                log::debug!("looking up an agent session's transcript failed: {error}");
            }
            // The CLI names the directory after its working directory as the
            // system reports it, with links resolved.
            let cwd = cwd?;
            let cwd = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
            return provider.expected_log_path(id, &cwd);
        }
        AgentKind::Codex => CodexProvider::new(CodexProvider::default_root()).find(id),
        AgentKind::Copilot => CopilotProvider::new(CopilotProvider::default_root()).find(id),
        AgentKind::OpenCode => return None,
    };
    match found {
        Ok(session) => session.and_then(|session| agent_sessions::own_transcript(&session)),
        Err(error) => {
            log::debug!("looking up an agent session's transcript failed: {error}");
            None
        }
    }
}

fn source_for(path: PathBuf, fs: Arc<dyn fs::Fs>, agent: AgentKind) -> Option<TranscriptSource> {
    Some(TranscriptSource {
        path,
        fs,
        file: Arc::new(LocalTranscriptFile),
        reader: agent_sessions::transcript_reader_for(agent)?,
    })
}

#[cfg(test)]
#[path = "view_mode_tests.rs"]
mod tests;
