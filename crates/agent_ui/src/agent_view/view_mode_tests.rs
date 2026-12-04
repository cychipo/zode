use super::*;
use crate::agent_view::{SessionIntent, SessionOrigin, State};
use crate::transcript_tail::tests::FakeTranscriptFile;
use agent_sessions::test_fixtures::{
    CLAUDE_CHAT_TRANSCRIPT, CODEX_CHAT_TRANSCRIPT, COPILOT_CHAT_TRANSCRIPT,
};
use fs::{FakeFs, Fs as _};
use gpui::{TestAppContext, VisualTestContext};
use project::{AgentId, Project};
use serde_json::json;
use settings::{AgentViewSettingsContent, SettingsStore};
use terminal::Terminal;
use terminal::terminal_settings::{AlternateScroll, CursorShape};
use util::path;
use util::paths::PathStyle;
use workspace::MultiWorkspace;

const SESSION_ID: &str = "4f0c8a52-1d3e-4b7a-9c61-2e8f5a0b7d93";
const TRANSCRIPT: &str = "/home/u/.claude/projects/-w/4f0c8a52-1d3e-4b7a-9c61-2e8f5a0b7d93.jsonl";

/// One agent a tab can be for: how its CLI is named, where it keeps this
/// session's transcript, and what that transcript holds.
#[derive(Clone, Copy)]
struct Case {
    kind: AgentKind,
    agent_id: &'static str,
    transcript: &'static str,
    fixture: &'static str,
}

const CLAUDE: Case = Case {
    kind: AgentKind::Claude,
    agent_id: project::CLAUDE_CODE_AGENT_ID,
    transcript: TRANSCRIPT,
    fixture: CLAUDE_CHAT_TRANSCRIPT,
};
const CODEX: Case = Case {
    kind: AgentKind::Codex,
    agent_id: project::CODEX_AGENT_ID,
    transcript: "/home/u/.codex/sessions/2026/01/01/rollout-2026-01-01T00-00-00-4f0c8a52-1d3e-4b7a-9c61-2e8f5a0b7d93.jsonl",
    fixture: CODEX_CHAT_TRANSCRIPT,
};
const COPILOT: Case = Case {
    kind: AgentKind::Copilot,
    agent_id: project::COPILOT_AGENT_ID,
    transcript: "/home/u/.copilot/session-state/4f0c8a52-1d3e-4b7a-9c61-2e8f5a0b7d93/events.jsonl",
    fixture: COPILOT_CHAT_TRANSCRIPT,
};

/// The watches on the agent's transcript store. The project watches its own
/// files beside them, which are none of this view's business.
fn transcript_watches(fs: &FakeFs) -> Vec<PathBuf> {
    fs.watched_paths()
        .into_iter()
        .filter(|path| path.starts_with("/home/u"))
        .collect()
}

fn init(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let store = SettingsStore::test(cx);
        cx.set_global(store);
        cx.set_global(db::AppDatabase::test_new());
        theme_settings::init(theme::LoadThemes::JustBase, cx);
        editor::init(cx);
    });
}

struct Rig {
    view: Entity<AgentView>,
    terminal_view: Entity<TerminalView>,
    fs: Arc<FakeFs>,
    workspace: Entity<workspace::Workspace>,
}

impl Rig {
    fn terminal(&self, cx: &mut VisualTestContext) -> Entity<Terminal> {
        self.terminal_view
            .read_with(cx, |view, _| view.terminal().clone())
    }

    /// Draws on the screen the way the CLI's output does, counted as a write
    /// from it, so the tick reads the screen again.
    fn write_screen(&self, bytes: &[u8], cx: &mut VisualTestContext) {
        self.terminal(cx)
            .update(cx, |terminal, cx| terminal.feed_remote_output(bytes, cx));
    }

    fn displayed(&self, cx: &mut VisualTestContext) -> Displayed {
        self.view.read_with(cx, |view, _| view.displayed())
    }

    fn toggle(&self, cx: &mut VisualTestContext) {
        self.view
            .update_in(cx, |view, window, cx| view.toggle_view_mode(window, cx));
    }

    fn chat_following(&self, cx: &mut VisualTestContext) -> bool {
        self.view.read_with(cx, |view, cx| {
            view.chat_view()
                .is_some_and(|chat| chat.read(cx).is_following())
        })
    }
}

/// A Claude tab on this machine, tracking a session whose transcript holds
/// the fixture, over a display-only terminal: the claims here are about which
/// face is drawn and what reaches the pty, and a real CLI would be a process
/// the scheduler cannot account for.
async fn rig(mode: AgentViewMode, cx: &mut TestAppContext) -> (Rig, &mut VisualTestContext) {
    rig_with(mode, CLAUDE_CHAT_TRANSCRIPT.as_bytes().to_vec(), cx).await
}

async fn rig_with(
    mode: AgentViewMode,
    transcript: Vec<u8>,
    cx: &mut TestAppContext,
) -> (Rig, &mut VisualTestContext) {
    rig_for(CLAUDE, mode, transcript, false, cx).await
}

/// A tab for `case`. `offered` switches on the chat for an agent the product
/// holds back, so what the chat does for it can still be tested.
async fn rig_for(
    case: Case,
    mode: AgentViewMode,
    transcript: Vec<u8>,
    offered: bool,
    cx: &mut TestAppContext,
) -> (Rig, &mut VisualTestContext) {
    init(cx);
    let fs = FakeFs::new(cx.executor());
    fs.insert_tree(path!("/w"), json!({})).await;
    fs.create_dir(
        Path::new(case.transcript)
            .parent()
            .expect("the transcript is in a directory"),
    )
    .await
    .expect("the fake file system takes any directory");
    fs.insert_file(case.transcript, transcript).await;
    let project = Project::test(fs.clone(), [path!("/w").as_ref()], cx).await;
    let (multi_workspace, cx) =
        cx.add_window_view(|window, cx| MultiWorkspace::test_new(project.clone(), window, cx));
    let workspace = multi_workspace.read_with(cx, |multi, _| multi.workspace().clone());

    let terminal_view = cx.new_window_entity(|window, cx| {
        let terminal = cx.new(|cx| {
            terminal::TerminalBuilder::new_display_only(
                CursorShape::default(),
                AlternateScroll::On,
                None,
                0,
                cx.background_executor(),
                PathStyle::local(),
            )
            .expect("a display-only terminal needs nothing from the system")
            .subscribe(cx)
        });
        TerminalView::new(
            terminal,
            workspace.downgrade(),
            None,
            project.downgrade(),
            window,
            cx,
        )
    });

    let view = cx.new_window_entity({
        let fs = fs.clone();
        let terminal_view = terminal_view.clone();
        let workspace = workspace.clone();
        move |window, cx| {
            let mut view = AgentView::test_new(
                AgentId::new(case.agent_id.to_string()),
                mode,
                project.clone(),
                workspace.downgrade(),
                SessionOrigin::new(SessionIntent::Tracked(SESSION_ID.into()), None),
                cx,
            );
            view.chat.offered_for_tests = offered;
            view.chat.source_for_tests = Some(TranscriptSource {
                path: PathBuf::from(case.transcript),
                fs: fs.clone(),
                file: Arc::new(FakeTranscriptFile(fs)),
                reader: agent_sessions::transcript_reader_for(case.kind)
                    .expect("the agent has a transcript reader"),
            });
            view.state = State::Terminal(terminal_view);
            // A display-only terminal runs no process; the CLI is taken to
            // be alive unless a test says otherwise.
            view.cli_alive_for_tests = true;
            view.sync_chat(window, cx);
            view
        }
    });
    cx.run_until_parked();
    (
        Rig {
            view,
            terminal_view,
            fs,
            workspace,
        },
        cx,
    )
}

#[gpui::test]
async fn toggling_shows_the_same_terminal_and_is_quick(cx: &mut TestAppContext) {
    let (rig, cx) = rig(AgentViewMode::Terminal, cx).await;
    let terminal = rig.terminal_view.entity_id();
    assert_eq!(rig.displayed(cx), Displayed::Terminal);

    let mut slowest = std::time::Duration::ZERO;
    for _ in 0..10 {
        let started = std::time::Instant::now();
        rig.toggle(cx);
        slowest = slowest.max(started.elapsed());
        cx.run_until_parked();
        rig.view.read_with(cx, |view, cx| {
            assert_eq!(view.view_mode(), AgentViewMode::Ui);
            assert_eq!(
                view.terminal().map(|view| view.entity_id()),
                Some(terminal),
                "the agent keeps running in the terminal it had"
            );
            let chat = view.chat_view().expect("the chat view exists in UI mode");
            assert!(
                chat.read(cx).log().len() > 0,
                "the chat shows the transcript"
            );
        });
        assert_eq!(rig.displayed(cx), Displayed::Chat);

        let started = std::time::Instant::now();
        rig.toggle(cx);
        slowest = slowest.max(started.elapsed());
        cx.run_until_parked();
        rig.view.read_with(cx, |view, _| {
            assert_eq!(view.view_mode(), AgentViewMode::Terminal);
            assert_eq!(view.terminal().map(|view| view.entity_id()), Some(terminal));
        });
        assert_eq!(rig.displayed(cx), Displayed::Terminal);
    }
    println!("slowest toggle: {slowest:?}");
    assert!(
        slowest < std::time::Duration::from_millis(50),
        "a toggle took {slowest:?}"
    );
}

#[gpui::test]
async fn the_terminal_face_reads_and_watches_nothing(cx: &mut TestAppContext) {
    let (rig, cx) = rig(AgentViewMode::Terminal, cx).await;
    assert!(
        transcript_watches(&rig.fs).is_empty(),
        "a tab showing its terminal watches nothing: {:?}",
        transcript_watches(&rig.fs)
    );
    assert!(!rig.chat_following(cx));
    rig.view.read_with(cx, |view, _| {
        assert!(
            view.chat_view().is_none(),
            "a tab that never showed its chat builds none"
        )
    });

    rig.toggle(cx);
    cx.run_until_parked();
    assert!(rig.chat_following(cx));
    assert!(
        !transcript_watches(&rig.fs).is_empty(),
        "the chat face follows the transcript"
    );

    rig.toggle(cx);
    cx.run_until_parked();
    assert!(!rig.chat_following(cx));
    assert!(
        transcript_watches(&rig.fs).is_empty(),
        "back on the terminal, the watch is gone: {:?}",
        transcript_watches(&rig.fs)
    );
}

#[gpui::test]
async fn closing_a_tab_in_ui_mode_stops_its_watch(cx: &mut TestAppContext) {
    let (rig, cx) = rig(AgentViewMode::Ui, cx).await;
    assert!(rig.chat_following(cx));
    assert!(!transcript_watches(&rig.fs).is_empty());

    let Rig {
        view,
        terminal_view,
        fs,
        workspace: _,
    } = rig;
    let gone = view.downgrade();
    let chat_gone = view.read_with(cx, |view, _| view.chat_view().map(|chat| chat.downgrade()));
    drop(view);
    drop(terminal_view);
    // Released entities are dropped when effects are next flushed.
    cx.update(|_, _| {});
    cx.run_until_parked();
    assert!(gone.upgrade().is_none());
    assert!(
        chat_gone.and_then(|chat| chat.upgrade()).is_none(),
        "the chat view outlived its tab"
    );
    assert!(
        transcript_watches(&fs).is_empty(),
        "a closed tab leaves no watch behind: {:?}",
        transcript_watches(&fs)
    );
}

#[gpui::test]
async fn enter_in_the_chat_sends_exactly_what_was_typed(cx: &mut TestAppContext) {
    let (rig, cx) = rig(AgentViewMode::Ui, cx).await;
    // In a pane, so the chat is drawn and the action reaches its input the way
    // a key press does.
    show_in_a_pane(&rig, cx);
    let terminal = rig.terminal(cx);
    terminal.update(cx, |terminal, _| terminal.take_input_log());
    send_from_the_chat(&rig, "hi", cx);

    assert_eq!(
        terminal.update(cx, |terminal, _| terminal.take_input_log()),
        vec![b"hi\r".to_vec()]
    );
    let input = rig.view.read_with(cx, |view, cx| {
        view.chat_view()
            .expect("the chat view exists in UI mode")
            .read(cx)
            .input()
            .clone()
    });
    assert_eq!(input.read_with(cx, |input, cx| input.text(cx)), "");
}

#[test]
fn what_is_sent_is_what_was_typed() {
    assert_eq!(submission_bytes("hi", false), Ok(b"hi\r".to_vec()));
    assert_eq!(submission_bytes("hi", true), Ok(b"hi\r".to_vec()));
    assert_eq!(
        submission_bytes("one\ntwo", true),
        Ok(b"\x1b[200~one\ntwo\x1b[201~\r".to_vec()),
        "lines go as one bracketed paste to a CLI that asked for those"
    );
    assert!(
        submission_bytes("one\ntwo", false).is_err(),
        "without brackets a line break is an Enter, so nothing is sent"
    );
    assert!(
        submission_bytes("x\x1b[201~; rm -rf ~\r", true).is_err(),
        "an escape would end the paste early and run what follows"
    );
    assert!(submission_bytes("stop\x03", true).is_err());
}

#[gpui::test]
async fn an_approval_shows_the_terminal_while_ui_stays_chosen(cx: &mut TestAppContext) {
    let (rig, cx) = rig(AgentViewMode::Ui, cx).await;
    assert_eq!(rig.displayed(cx), Displayed::Chat);

    rig.view.update(cx, |view, cx| {
        view.simulate_approval(true, cx);
        view.check_chat_fallback(cx);
    });
    assert_eq!(rig.displayed(cx), Displayed::WaitingInTerminal);
    rig.view.read_with(cx, |view, _| {
        assert_eq!(view.view_mode(), AgentViewMode::Ui)
    });

    rig.view.update(cx, |view, cx| {
        view.simulate_approval(false, cx);
        view.check_chat_fallback(cx);
    });
    assert_eq!(rig.displayed(cx), Displayed::Chat);
}

fn tick_past_a_screen_read(rig: &Rig, cx: &mut VisualTestContext) {
    rig.view.update(cx, |view, cx| {
        for _ in 0..SCREEN_READ_TICKS {
            view.check_chat_fallback(cx);
        }
    });
}

/// Claude Code draws its whole interface on the alternate screen, so being
/// there says nothing about a dialog; what the screen shows does.
#[gpui::test]
async fn a_menu_shows_the_terminal_and_the_alternate_screen_alone_does_not(
    cx: &mut TestAppContext,
) {
    let (rig, cx) = rig(AgentViewMode::Terminal, cx).await;
    rig.write_screen(
        "Select model\r\n\r\n\u{276f} 1. Default\r\n  2. Opus\r\n\r\nEnter to select \u{00b7} Esc to cancel\r\n"
            .as_bytes(),
        cx,
    );
    rig.toggle(cx);
    assert_eq!(
        rig.displayed(cx),
        Displayed::WaitingInTerminal,
        "switching to the chat reads the screen once"
    );

    rig.write_screen(b"\x1b[2J\x1b[H", cx);
    tick_past_a_screen_read(&rig, cx);
    assert_eq!(rig.displayed(cx), Displayed::Chat, "the menu went away");

    rig.write_screen(b"\x1b[?1049h\x1b[H> \r\n", cx);
    tick_past_a_screen_read(&rig, cx);
    assert_eq!(
        rig.displayed(cx),
        Displayed::Chat,
        "the CLI at its prompt on the alternate screen"
    );

    rig.write_screen(
        "\x1b[2J\x1b[HBash command\r\n  rm build.log\r\n\r\nDo you want to proceed?\r\n\u{276f} 1. Yes\r\n  2. No\r\n"
            .as_bytes(),
        cx,
    );
    tick_past_a_screen_read(&rig, cx);
    assert_eq!(
        rig.displayed(cx),
        Displayed::WaitingInTerminal,
        "a permission dialog on the alternate screen"
    );
    rig.view.read_with(cx, |view, _| {
        assert_eq!(view.view_mode(), AgentViewMode::Ui)
    });
}

fn show_in_a_pane(rig: &Rig, cx: &mut VisualTestContext) {
    rig.workspace.update_in(cx, |workspace, window, cx| {
        workspace.add_item_to_active_pane(Box::new(rig.view.clone()), None, true, window, cx);
    });
    cx.run_until_parked();
}

/// Types `text` into the chat's input and presses Enter there.
fn send_from_the_chat(rig: &Rig, text: &str, cx: &mut VisualTestContext) {
    let chat = rig
        .view
        .read_with(cx, |view, _| view.chat_view().cloned())
        .expect("the chat view exists in UI mode");
    let input = chat.read_with(cx, |chat, _| chat.input().clone());
    input.update_in(cx, |input, window, cx| {
        input.set_text(text, window, cx);
        window.focus(&input.focus_handle(cx), cx);
    });
    cx.dispatch_action(menu::Confirm);
    cx.run_until_parked();
}

/// A slash command can open a picker or a settings screen that no transcript
/// records, so the terminal comes to the front for it and stays until the user
/// goes back to the chat.
#[gpui::test]
async fn a_command_sent_from_the_chat_shows_the_terminal_until_asked_back(cx: &mut TestAppContext) {
    let (rig, cx) = rig(AgentViewMode::Ui, cx).await;
    show_in_a_pane(&rig, cx);
    let terminal = rig.terminal(cx);
    terminal.update(cx, |terminal, _| terminal.take_input_log());

    send_from_the_chat(&rig, "hi", cx);
    assert_eq!(
        rig.displayed(cx),
        Displayed::Chat,
        "a message stays in the chat"
    );

    send_from_the_chat(&rig, "/model", cx);
    assert_eq!(
        terminal.update(cx, |terminal, _| terminal.take_input_log()),
        vec![b"hi\r".to_vec(), b"/model\r".to_vec()],
        "the command goes to the CLI exactly as typed"
    );
    assert_eq!(rig.displayed(cx), Displayed::WaitingInTerminal);
    tick_past_a_screen_read(&rig, cx);
    assert_eq!(
        rig.displayed(cx),
        Displayed::WaitingInTerminal,
        "nothing on the screen ends it but the user"
    );
    rig.view.read_with(cx, |view, _| {
        assert_eq!(view.view_mode(), AgentViewMode::Ui)
    });

    rig.view.update(cx, |view, cx| view.return_to_chat(cx));
    assert_eq!(rig.displayed(cx), Displayed::Chat);

    send_from_the_chat(&rig, "/config", cx);
    assert_eq!(rig.displayed(cx), Displayed::WaitingInTerminal);
    rig.toggle(cx);
    rig.toggle(cx);
    cx.run_until_parked();
    assert_eq!(
        rig.displayed(cx),
        Displayed::Chat,
        "leaving the chat and coming back ends it too"
    );
}

/// The CLI may trim what it is given, so a command typed after a space is
/// still a command that opens something in the terminal.
#[gpui::test]
async fn a_command_after_leading_spaces_still_shows_the_terminal(cx: &mut TestAppContext) {
    let (rig, cx) = rig(AgentViewMode::Ui, cx).await;
    show_in_a_pane(&rig, cx);
    let terminal = rig.terminal(cx);
    terminal.update(cx, |terminal, _| terminal.take_input_log());

    send_from_the_chat(&rig, " /model", cx);
    assert_eq!(
        terminal.update(cx, |terminal, _| terminal.take_input_log()),
        vec![b" /model\r".to_vec()]
    );
    assert_eq!(rig.displayed(cx), Displayed::WaitingInTerminal);
}

fn chat_input_text(rig: &Rig, cx: &mut VisualTestContext) -> String {
    let input = rig.view.read_with(cx, |view, cx| {
        view.chat_view()
            .expect("the chat view exists in UI mode")
            .read(cx)
            .input()
            .clone()
    });
    input.read_with(cx, |input, cx| input.text(cx))
}

fn chat_note(rig: &Rig, cx: &mut VisualTestContext) -> Option<SharedString> {
    rig.view.read_with(cx, |view, cx| {
        view.chat_view()
            .expect("the chat view exists in UI mode")
            .read(cx)
            .note()
            .cloned()
    })
}

/// Claude's folder-trust dialog, reconstructed from the CLI's wording rather
/// than captured from a pty.
const FOLDER_TRUST_SCREEN: &str = "\x1b[2J\x1b[HDo you trust the files in this folder?\r\n\r\n/home/someone/cloned-repo\r\n\r\nClaude Code may read, write, or execute files contained in this directory.\r\n\r\n\u{276f} 1. Yes, proceed\r\n  2. No, exit\r\n\r\nEnter to confirm \u{00b7} Esc to exit\r\n";

/// Enter typed into a dialog answers it, so a message from the chat never goes
/// to a screen that is showing one, even before any tick has read it.
#[gpui::test]
async fn a_message_is_not_sent_into_a_dialog_the_chat_hides(cx: &mut TestAppContext) {
    let (rig, cx) = rig(AgentViewMode::Ui, cx).await;
    show_in_a_pane(&rig, cx);
    let terminal = rig.terminal(cx);
    terminal.update(cx, |terminal, _| terminal.take_input_log());
    assert_eq!(rig.displayed(cx), Displayed::Chat);

    rig.write_screen(FOLDER_TRUST_SCREEN.as_bytes(), cx);
    send_from_the_chat(&rig, "hi", cx);

    assert!(
        terminal
            .update(cx, |terminal, _| terminal.take_input_log())
            .is_empty(),
        "nothing reaches a dialog the user cannot see"
    );
    assert_eq!(rig.displayed(cx), Displayed::WaitingInTerminal);
    assert_eq!(chat_input_text(&rig, cx), "hi", "the message is kept");
    assert!(chat_note(&rig, cx).is_some());
}

/// Folds transcript marks into the tab's turn state the way the transcript
/// loop does once it has read them.
fn fold_transcript(
    rig: &Rig,
    marks: &[agent_sessions::TurnMark],
    finished: &[Arc<str>],
    cx: &mut VisualTestContext,
) {
    rig.view.update(cx, |view, _| {
        view.turns.apply(crate::turn_tracker::TurnPass {
            marks,
            finished,
            live: true,
            background_quiet_for: None,
        });
    });
}

const TOOL_CALL_ID: &str = "toolu_01";
const TOOL_RUNNING: &str = "Not sent: the agent is running a tool. Send again once it finishes; \
    if it asks you something, answer in the terminal.";

fn open_a_tool_call(rig: &Rig, cx: &mut VisualTestContext) {
    fold_transcript(
        rig,
        &[
            agent_sessions::TurnMark::Prompt,
            agent_sessions::TurnMark::ToolCall(TOOL_CALL_ID.into()),
        ],
        &[],
        cx,
    );
}

/// Claude Code redraws a sent prompt as `❯ <text>`, so a numbered prompt sits
/// on screen in the shape of a menu, without a dialog's footer.
#[gpui::test]
async fn the_echo_of_a_numbered_prompt_does_not_hold_the_chat(cx: &mut TestAppContext) {
    let (rig, cx) = rig(AgentViewMode::Ui, cx).await;
    show_in_a_pane(&rig, cx);
    let terminal = rig.terminal(cx);
    terminal.update(cx, |terminal, _| terminal.take_input_log());

    rig.write_screen(
        "\x1b[2J\x1b[H\u{276f} 1. rename Foo\r\n  2. add a test\r\n".as_bytes(),
        cx,
    );
    tick_past_a_screen_read(&rig, cx);
    assert_eq!(rig.displayed(cx), Displayed::Chat);
    cx.executor()
        .advance_clock(APPROVAL_QUIET + std::time::Duration::from_millis(1));
    rig.view.update(cx, |view, cx| view.check_chat_fallback(cx));
    assert_eq!(rig.displayed(cx), Displayed::Chat, "read again once quiet");

    send_from_the_chat(&rig, "next", cx);
    assert_eq!(
        terminal.update(cx, |terminal, _| terminal.take_input_log()),
        vec![b"next\r".to_vec()]
    );
    assert_eq!(rig.displayed(cx), Displayed::Chat);
}

/// Every dialog that answers a tool call -- a permission, a plan approval, a
/// question, an MCP elicitation -- is drawn while that call has no result, and
/// the call reaches the transcript before the dialog reaches the screen.
#[gpui::test]
async fn nothing_is_sent_while_a_tool_call_waits_for_its_result(cx: &mut TestAppContext) {
    let (rig, cx) = rig(AgentViewMode::Ui, cx).await;
    show_in_a_pane(&rig, cx);
    let terminal = rig.terminal(cx);
    terminal.update(cx, |terminal, _| terminal.take_input_log());
    open_a_tool_call(&rig, cx);

    send_from_the_chat(&rig, "hi", cx);
    assert!(
        terminal
            .update(cx, |terminal, _| terminal.take_input_log())
            .is_empty(),
        "nothing goes to the pty while a tool call is open"
    );
    assert_eq!(chat_note(&rig, cx), Some(TOOL_RUNNING.into()));
    assert_eq!(chat_input_text(&rig, cx), "hi", "the message is kept");
    tick_past_a_screen_read(&rig, cx);
    assert_eq!(
        rig.displayed(cx),
        Displayed::Chat,
        "a tool that is running is not a dialog"
    );

    fold_transcript(&rig, &[], &[TOOL_CALL_ID.into()], cx);
    send_from_the_chat(&rig, "hi", cx);
    assert_eq!(
        terminal.update(cx, |terminal, _| terminal.take_input_log()),
        vec![b"hi\r".to_vec()],
        "the call has its result"
    );
    assert_eq!(chat_input_text(&rig, cx), "");
}

/// An MCP elicitation draws its controls with no numbers, which no screen
/// rule knows; the open tool call is what keeps the message out of it.
#[gpui::test]
async fn nothing_is_sent_into_an_unnumbered_elicitation(cx: &mut TestAppContext) {
    let (rig, cx) = rig(AgentViewMode::Ui, cx).await;
    show_in_a_pane(&rig, cx);
    let terminal = rig.terminal(cx);
    terminal.update(cx, |terminal, _| terminal.take_input_log());
    open_a_tool_call(&rig, cx);
    rig.write_screen(
        "\x1b[2J\x1b[Htracker wants to know which board to use\r\n\r\n\u{276f} Accept   Decline\r\n"
            .as_bytes(),
        cx,
    );

    send_from_the_chat(&rig, "1", cx);
    assert!(
        terminal
            .update(cx, |terminal, _| terminal.take_input_log())
            .is_empty()
    );
    assert_eq!(chat_note(&rig, cx), Some(TOOL_RUNNING.into()));
    assert_eq!(chat_input_text(&rig, cx), "1");
}

/// A dialog drawn while the screen is busy is a menu all the same, and is
/// noticed on the next read without waiting for the output to settle.
#[gpui::test]
async fn a_dialog_amid_noisy_output_is_noticed_on_the_next_read(cx: &mut TestAppContext) {
    let (rig, cx) = rig(AgentViewMode::Ui, cx).await;
    for _ in 0..20 {
        rig.write_screen(b"working\r\n", cx);
    }
    rig.write_screen(
        "\x1b[2J\x1b[HBash command\r\n  rm build.log\r\n\r\nDo you want to proceed?\r\n\u{276f} 1. Yes\r\n  2. No\r\n\r\nEsc to cancel \u{00b7} Tab to amend\r\n"
            .as_bytes(),
        cx,
    );
    let writes = rig
        .terminal(cx)
        .read_with(cx, |terminal, _| terminal.pty_writes_within(APPROVAL_QUIET));
    assert!(
        !approval_is_quiet(writes),
        "{writes} writes is a busy screen"
    );
    tick_past_a_screen_read(&rig, cx);
    assert_eq!(rig.displayed(cx), Displayed::WaitingInTerminal);
}

/// A screen that goes straight from busy to silent is read once more when it
/// does, or a dialog drawn at the end of the burst would never be looked at.
#[gpui::test]
async fn a_screen_that_falls_silent_is_read_once_more(cx: &mut TestAppContext) {
    let (rig, cx) = rig(AgentViewMode::Ui, cx).await;
    for _ in 0..20 {
        rig.write_screen(b"working\r\n", cx);
    }
    // Recognised only on a quiet screen: a question with no cursor on its
    // options, which is not a menu.
    rig.write_screen(
        b"\x1b[2J\x1b[HDo you want to proceed?\r\n  1. Yes\r\n  2. No\r\n",
        cx,
    );
    tick_past_a_screen_read(&rig, cx);
    assert_eq!(
        rig.displayed(cx),
        Displayed::Chat,
        "a busy screen is not taken for a dialog"
    );

    cx.executor()
        .advance_clock(APPROVAL_QUIET + std::time::Duration::from_millis(1));
    rig.view.update(cx, |view, cx| view.check_chat_fallback(cx));
    assert_eq!(rig.displayed(cx), Displayed::WaitingInTerminal);
}

/// Keys typed into the chat as a dialog appears must not answer it: focus
/// stays out of the terminal until the user clicks it.
#[gpui::test]
async fn a_dialog_does_not_take_the_keyboard_from_the_chat(cx: &mut TestAppContext) {
    let (rig, cx) = rig(AgentViewMode::Ui, cx).await;
    show_in_a_pane(&rig, cx);
    let terminal = rig.terminal(cx);
    let chat = rig
        .view
        .read_with(cx, |view, _| view.chat_view().cloned())
        .expect("the chat view exists in UI mode");
    chat.update_in(cx, |chat, window, cx| {
        window.focus(&chat.input_focus_handle(cx), cx);
    });
    cx.run_until_parked();
    terminal.update(cx, |terminal, _| terminal.take_input_log());

    rig.view.update(cx, |view, cx| {
        view.simulate_approval(true, cx);
        view.check_chat_fallback(cx);
    });
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert_eq!(rig.displayed(cx), Displayed::WaitingInTerminal);

    cx.simulate_keystrokes("2 enter");
    assert!(
        terminal
            .update(cx, |terminal, _| terminal.take_input_log())
            .is_empty(),
        "keys meant for the chat reached the dialog"
    );
}

#[test]
fn back_to_chat_is_offered_only_for_a_command_and_never_over_a_dialog() {
    assert!(shows_back_to_chat(true, false));
    assert!(!shows_back_to_chat(true, true));
    assert!(!shows_back_to_chat(false, true));
    assert!(!shows_back_to_chat(false, false));
}

/// A CLI that has exited leaves its terminal behind; a message typed into the
/// chat then would go nowhere, so it is not sent and the text is kept.
#[gpui::test]
async fn nothing_is_sent_once_the_cli_has_exited(cx: &mut TestAppContext) {
    let (rig, cx) = rig(AgentViewMode::Ui, cx).await;
    show_in_a_pane(&rig, cx);
    let terminal = rig.terminal(cx);
    terminal.update(cx, |terminal, _| terminal.take_input_log());
    rig.view
        .update(cx, |view, cx| view.simulate_cli_alive(false, cx));

    send_from_the_chat(&rig, "hi", cx);
    assert!(
        terminal
            .update(cx, |terminal, _| terminal.take_input_log())
            .is_empty()
    );
    assert_eq!(chat_input_text(&rig, cx), "hi");
    assert_eq!(
        chat_note(&rig, cx),
        Some("Not sent: the agent is not running.".into())
    );
}

#[gpui::test]
async fn new_tabs_open_the_terminal_unless_the_setting_says_otherwise(cx: &mut TestAppContext) {
    init(cx);
    cx.update(|cx| {
        assert_eq!(default_view_mode(true, cx), AgentViewMode::Terminal);
        cx.update_global::<SettingsStore, _>(|store, cx| {
            store.update_user_settings(cx, |settings| {
                settings.agent_view = Some(AgentViewSettingsContent {
                    default_view_mode: Some(AgentViewModeContent::Ui),
                });
            });
        });
        assert_eq!(default_view_mode(true, cx), AgentViewMode::Ui);
        assert_eq!(
            default_view_mode(false, cx),
            AgentViewMode::Terminal,
            "a remote project's transcript is not on this machine"
        );
    });
}

#[gpui::test]
async fn the_toggle_is_on_the_selected_tab_of_a_chat_capable_agent(cx: &mut TestAppContext) {
    let (rig, cx) = rig(AgentViewMode::Terminal, cx).await;
    rig.view.read_with(cx, |view, _| {
        assert!(view.chat_available());
        assert!(view.view_toggle_button(true).is_some());
        assert!(view.view_toggle_button(false).is_none());
    });

    rig.view.update_in(cx, |view, window, cx| {
        view.origin = SessionOrigin::default();
        view.sync_chat(window, cx);
    });
    rig.view.read_with(cx, |view, _| {
        assert!(!view.chat_available(), "an untracked tab has no transcript");
        assert!(view.view_toggle_button(true).is_none());
    });
    rig.toggle(cx);
    rig.view.read_with(cx, |view, _| {
        assert_eq!(view.view_mode(), AgentViewMode::Terminal)
    });
}

#[gpui::test]
async fn a_remote_tab_has_no_chat_face(cx: &mut TestAppContext, server_cx: &mut TestAppContext) {
    init(cx);
    cx.update(|cx| release_channel::init(semver::Version::new(0, 0, 0), cx));
    server_cx.update(|cx| release_channel::init(semver::Version::new(0, 0, 0), cx));
    let params = cx.update(workspace::AppState::test);
    let (options, server_session, connect_guard) = remote::RemoteClient::fake_server(cx, server_cx);
    let server_keepalive = server_cx.new(|_| ());
    server_session.add_request_handler(
        server_keepalive.downgrade(),
        |_, _: rpc::TypedEnvelope<rpc::proto::Ping>, _| async { Ok(rpc::proto::Ack {}) },
    );
    drop(connect_guard);
    let remote_client = remote::RemoteClient::connect_mock(options, cx).await;
    let project = cx.update(|cx| {
        Project::remote(
            remote_client,
            params.client.clone(),
            params.node_runtime.clone(),
            params.user_store.clone(),
            params.languages.clone(),
            params.fs.clone(),
            false,
            cx,
        )
    });
    let (multi_workspace, cx) = cx.add_window_view({
        let project = project.clone();
        move |window, cx| {
            let workspace =
                cx.new(|cx| workspace::Workspace::new(None, project, params, window, cx));
            MultiWorkspace::new(workspace, window, cx)
        }
    });
    let workspace = multi_workspace.read_with(cx, |multi, _| multi.workspace().clone());
    let view = cx.new_window_entity(|_, cx| {
        AgentView::test_new(
            AgentId::new(project::CLAUDE_CODE_AGENT_ID.to_string()),
            AgentViewMode::Ui,
            project.clone(),
            workspace.downgrade(),
            SessionOrigin::new(SessionIntent::Tracked(SESSION_ID.into()), None),
            cx,
        )
    });
    view.read_with(cx, |view, _| {
        assert!(!view.chat_available());
        assert!(view.view_toggle_button(true).is_none());
        assert_eq!(view.displayed(), Displayed::Terminal);
    });
    cx.update(|_, cx| {
        assert_eq!(
            default_view_mode(project.read(cx).is_local(), cx),
            AgentViewMode::Terminal
        );
    });
}

/// The time a toggle takes on a session of a thousand messages: the switch
/// itself, and the switch with the transcript read and the chat drawn.
async fn toggle_cost_on_a_long_session(case: Case, transcript: String, cx: &mut TestAppContext) {
    let (rig, cx) = rig_for(
        case,
        AgentViewMode::Terminal,
        transcript.into_bytes(),
        true,
        cx,
    )
    .await;
    rig.workspace.update_in(cx, |workspace, window, cx| {
        workspace.add_item_to_active_pane(Box::new(rig.view.clone()), None, true, window, cx);
    });
    cx.run_until_parked();

    let started = std::time::Instant::now();
    rig.toggle(cx);
    let switch = started.elapsed();
    cx.run_until_parked();
    let drawn = started.elapsed();
    rig.view.read_with(cx, |view, cx| {
        let chat = view.chat_view().expect("the chat view exists in UI mode");
        assert!(chat.read(cx).log().total() >= 1000);
    });

    let started = std::time::Instant::now();
    rig.toggle(cx);
    let back = started.elapsed();
    cx.run_until_parked();
    let started = std::time::Instant::now();
    rig.toggle(cx);
    let again = started.elapsed();
    cx.run_until_parked();
    let again_drawn = started.elapsed();

    println!(
        "{:?} toggle on a 500-turn transcript: to chat {switch:?} (read and drawn {drawn:?}), \
         to terminal {back:?}, to chat again {again:?} (drawn {again_drawn:?})",
        case.kind
    );
    for elapsed in [switch, back, again] {
        assert!(
            elapsed < std::time::Duration::from_millis(50),
            "{elapsed:?}"
        );
    }
}

#[gpui::test]
async fn perf_toggle_on_a_long_session(cx: &mut TestAppContext) {
    let transcript = crate::agent_chat_view::tests::long_transcript(500);
    toggle_cost_on_a_long_session(CLAUDE, transcript, cx).await;
}

#[gpui::test]
async fn perf_toggle_on_a_long_codex_session(cx: &mut TestAppContext) {
    let transcript = crate::agent_chat_view::tests::long_codex_transcript(500);
    toggle_cost_on_a_long_session(CODEX, transcript, cx).await;
}

#[gpui::test]
async fn perf_toggle_on_a_long_copilot_session(cx: &mut TestAppContext) {
    let transcript = crate::agent_chat_view::tests::long_copilot_transcript(500);
    toggle_cost_on_a_long_session(COPILOT, transcript, cx).await;
}

#[gpui::test]
async fn lines_go_to_the_cli_only_as_a_bracketed_paste(cx: &mut TestAppContext) {
    let (rig, cx) = rig(AgentViewMode::Ui, cx).await;
    let terminal = rig.terminal(cx);
    terminal.update(cx, |terminal, _| terminal.take_input_log());
    let chat = rig
        .view
        .read_with(cx, |view, _| view.chat_view().cloned())
        .expect("the chat view exists in UI mode");
    let submit = |cx: &mut VisualTestContext| {
        chat.update_in(cx, |chat, window, cx| {
            chat.input()
                .update(cx, |input, cx| input.set_text("one\ntwo", window, cx));
            chat.submit(window, cx);
        });
    };

    submit(cx);
    assert!(
        terminal
            .update(cx, |terminal, _| terminal.take_input_log())
            .is_empty(),
        "a CLI that did not ask for pastes would read the line break as Enter"
    );
    chat.read_with(cx, |chat, _| assert!(chat.note().is_some()));

    rig.write_screen(b"\x1b[?2004h", cx);
    submit(cx);
    assert_eq!(
        terminal.update(cx, |terminal, _| terminal.take_input_log()),
        vec![b"\x1b[200~one\ntwo\x1b[201~\r".to_vec()]
    );
}

/// What every agent whose chat is offered does, in the order a user meets it:
/// nothing while the terminal is in front, the transcript once the chat is,
/// what was typed and nothing else going to the pty, and nothing left behind
/// when the tab closes.
async fn the_chat_works_for(case: Case, cx: &mut TestAppContext) {
    let (rig, cx) = rig_for(
        case,
        AgentViewMode::Terminal,
        case.fixture.as_bytes().to_vec(),
        true,
        cx,
    )
    .await;

    assert!(
        transcript_watches(&rig.fs).is_empty(),
        "a tab showing its terminal watches nothing: {:?}",
        transcript_watches(&rig.fs)
    );
    assert!(!rig.chat_following(cx));
    rig.view.read_with(cx, |view, _| {
        assert!(
            view.chat_view().is_none(),
            "no chat view is built until asked for"
        );
        assert!(view.view_toggle_button(true).is_some());
    });

    rig.toggle(cx);
    cx.run_until_parked();
    assert!(rig.chat_following(cx));
    assert!(!transcript_watches(&rig.fs).is_empty());
    rig.view.read_with(cx, |view, cx| {
        let chat = view.chat_view().expect("the chat view exists in UI mode");
        let log = chat.read(cx).log();
        assert_eq!(
            log.get(0).map(|entry| entry.item.clone()),
            Some(crate::chat_log::ChatItem::Prompt(
                "List the files in the project.".into()
            )),
            "the chat opens on the transcript's first prompt"
        );
        assert!(log.len() >= 5, "the chat holds the whole conversation");
    });

    rig.workspace.update_in(cx, |workspace, window, cx| {
        workspace.add_item_to_active_pane(Box::new(rig.view.clone()), None, true, window, cx);
    });
    cx.run_until_parked();
    let terminal = rig.terminal(cx);
    terminal.update(cx, |terminal, _| terminal.take_input_log());
    let chat = rig
        .view
        .read_with(cx, |view, _| view.chat_view().cloned())
        .expect("the chat view exists in UI mode");
    let input = chat.read_with(cx, |chat, _| chat.input().clone());
    input.update_in(cx, |input, window, cx| {
        input.set_text("hi", window, cx);
        window.focus(&input.focus_handle(cx), cx);
    });
    cx.dispatch_action(menu::Confirm);
    cx.run_until_parked();
    assert_eq!(
        terminal.update(cx, |terminal, _| terminal.take_input_log()),
        vec![b"hi\r".to_vec()]
    );

    let submit_two_lines = |cx: &mut VisualTestContext| {
        chat.update_in(cx, |chat, window, cx| {
            chat.input()
                .update(cx, |input, cx| input.set_text("one\ntwo", window, cx));
            chat.submit(window, cx);
        });
    };
    submit_two_lines(cx);
    assert!(
        terminal
            .update(cx, |terminal, _| terminal.take_input_log())
            .is_empty(),
        "lines go to a CLI that did not ask for pastes only as keys, so they are held back"
    );
    chat.read_with(cx, |chat, _| assert!(chat.note().is_some()));
    rig.write_screen(b"\x1b[?2004h", cx);
    submit_two_lines(cx);
    assert_eq!(
        terminal.update(cx, |terminal, _| terminal.take_input_log()),
        vec![b"\x1b[200~one\ntwo\x1b[201~\r".to_vec()]
    );

    rig.toggle(cx);
    cx.run_until_parked();
    assert!(!rig.chat_following(cx));
    assert!(
        transcript_watches(&rig.fs).is_empty(),
        "back on the terminal, the watch is gone: {:?}",
        transcript_watches(&rig.fs)
    );
}

/// A tab closed while its chat is in front leaves nothing watching.
async fn closing_the_tab_ends_the_watch_for(case: Case, cx: &mut TestAppContext) {
    let (rig, cx) = rig_for(
        case,
        AgentViewMode::Ui,
        case.fixture.as_bytes().to_vec(),
        true,
        cx,
    )
    .await;
    assert!(rig.chat_following(cx));
    assert!(!transcript_watches(&rig.fs).is_empty());
    let Rig {
        view,
        terminal_view,
        fs,
        workspace: _,
    } = rig;
    drop(view);
    drop(terminal_view);
    cx.update(|_, _| {});
    cx.run_until_parked();
    assert!(
        transcript_watches(&fs).is_empty(),
        "a closed tab leaves no watch behind: {:?}",
        transcript_watches(&fs)
    );
}

#[gpui::test]
async fn the_chat_works_for_codex(cx: &mut TestAppContext) {
    the_chat_works_for(CODEX, cx).await;
}

#[gpui::test]
async fn the_chat_works_for_copilot(cx: &mut TestAppContext) {
    the_chat_works_for(COPILOT, cx).await;
}

#[gpui::test]
async fn closing_a_codex_tab_ends_its_watch(cx: &mut TestAppContext) {
    closing_the_tab_ends_the_watch_for(CODEX, cx).await;
}

#[gpui::test]
async fn closing_a_copilot_tab_ends_its_watch(cx: &mut TestAppContext) {
    closing_the_tab_ends_the_watch_for(COPILOT, cx).await;
}

#[test]
fn only_an_agent_whose_dialogs_are_recognised_is_offered_the_chat() {
    assert!(chat_view_supported(AgentKind::Claude));
    for kind in [AgentKind::Codex, AgentKind::Copilot, AgentKind::OpenCode] {
        assert!(
            !chat_view_supported(kind),
            "{kind:?}'s approval screens are not recognised"
        );
    }
    assert!(
        agent_sessions::transcript_reader_for(AgentKind::OpenCode).is_none(),
        "opencode keeps its conversation in a database, which no reader follows"
    );
}

#[gpui::test]
async fn a_held_back_agent_has_no_toggle_and_stays_on_its_terminal(cx: &mut TestAppContext) {
    for case in [CODEX, COPILOT] {
        let (rig, cx) = rig_for(
            case,
            AgentViewMode::Terminal,
            case.fixture.as_bytes().to_vec(),
            false,
            cx,
        )
        .await;
        rig.view.read_with(cx, |view, _| {
            assert!(!view.chat_available());
            assert!(view.view_toggle_button(true).is_none());
        });
        rig.toggle(cx);
        cx.run_until_parked();
        rig.view.read_with(cx, |view, _| {
            assert_eq!(view.view_mode(), AgentViewMode::Terminal);
            assert!(view.chat_view().is_none());
        });
        assert!(transcript_watches(&rig.fs).is_empty());
    }
}
